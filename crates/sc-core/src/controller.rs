use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use sc_api::{Client, Item, Listing, Track};
use sc_player::{Event, HlsTrack, Player, SessionId};
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
    task::JoinHandle,
};

use crate::{Account, Config, DiscordStatus, Queue, Repeat, integrations};

#[derive(Clone, Debug)]
pub enum Command {
    /// Replace the queue and play from `index`.
    Play {
        tracks: Vec<Arc<Track>>,
        index: usize,
    },
    /// Play a track that is already in the queue.
    Jump(usize),
    Enqueue(Arc<Track>),
    /// Keeps only what is playing.
    ClearQueue,
    /// Puts a queued track at a new place.
    MoveInQueue { from: usize, to: usize },
    SetPlaying(bool),
    Toggle,
    Next,
    Previous,
    Seek(Duration),
    /// Seconds, negative is backwards.
    SeekBy(f64),
    /// Puts back what was playing before the app was closed, paused at `position`.
    Restore {
        tracks: Vec<Arc<Track>>,
        index: usize,
        position: Duration,
    },
    SetVolume(f32),
    SetRepeat(Repeat),
    SetShuffle(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub queue: Queue,
    pub status: Status,
    pub volume: f32,
    pub repeat: Repeat,
    pub error: Option<String>,
    /// Changes whenever the position jumps: a new track, a seek, a repeat.
    pub timeline: u64,
    /// Where a restored track will continue from; set while stopped.
    pub resume: Option<Duration>,
}

impl State {
    pub fn track(&self) -> Option<&Arc<Track>> {
        self.queue.current()
    }
}

pub(crate) struct Inner {
    api: Client,
    player: Player,
    /// Where the config and the session are stored.
    pub dir: PathBuf,
    config: watch::Sender<Config>,
    pub account: watch::Sender<Account>,
    pub discord: watch::Sender<DiscordStatus>,
    commands: mpsc::UnboundedSender<Command>,
    pub(crate) state: watch::Receiver<State>,
    runtime: Handle,
}

#[derive(Clone)]
pub struct Core(pub(crate) Arc<Inner>);

impl Core {
    /// Where settings are kept by default.
    pub fn default_dir() -> Result<PathBuf> {
        Ok(dirs::config_dir().context("no config directory")?.join("soundcloud-rs"))
    }

    pub fn start(dir: PathBuf, runtime: Handle) -> Result<Self> {
        let config = Config::load(&dir)?;
        let (player, events) = Player::new(runtime.clone());
        player.set_volume(config.volume);
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let (state, state_rx) =
            watch::channel(State { volume: config.volume, repeat: config.repeat, ..State::default() });
        let api = Client::new()?;
        // Changes on the account must come from a web page, see `sc-webview`.
        if let Ok(program) = std::env::current_exe() {
            let profile = dir.join("webview");
            api.set_webview(sc_api::Launch { program, args: vec![sc_webview::FLAG.into(), profile.into()] });
        }
        let core = Self(Arc::new(Inner {
            api,
            player,
            dir,
            config: watch::Sender::new(config),
            account: watch::Sender::default(),
            discord: watch::Sender::default(),
            commands,
            state: state_rx,
            runtime: runtime.clone(),
        }));
        let (loaded_tx, loaded) = mpsc::unbounded_channel();
        let controller = Controller {
            core: core.clone(),
            state,
            session: None,
            stream: None,
            loaded_tx,
            load: None,
            load_id: 0,
            last_retry: None,
            reported: None,
        };
        runtime.spawn(controller.run(commands_rx, events, loaded));
        Ok(core)
    }

    /// Connects media keys and Discord.
    pub fn start_integrations(&self) {
        integrations::start(self);
    }

    pub fn send(&self, command: Command) {
        let _ = self.0.commands.send(command);
    }

    pub fn state(&self) -> watch::Receiver<State> {
        self.0.state.clone()
    }

    pub fn position(&self) -> Duration {
        self.0.player.position()
    }

    pub fn api(&self) -> &Client {
        &self.0.api
    }

    pub fn runtime(&self) -> &Handle {
        &self.0.runtime
    }

    pub fn config(&self) -> watch::Receiver<Config> {
        self.0.config.subscribe()
    }

    pub fn account(&self) -> watch::Receiver<Account> {
        self.0.account.subscribe()
    }

    pub fn discord(&self) -> watch::Receiver<DiscordStatus> {
        self.0.discord.subscribe()
    }

    pub fn update_config(&self, edit: impl FnOnce(&mut Config)) {
        let changed = self.0.config.send_if_modified(|config| {
            let before = config.clone();
            edit(config);
            *config != before
        });
        if changed && let Err(e) = self.0.config.borrow().save(&self.0.dir) {
            tracing::warn!("saving the config: {e:#}");
        }
    }

    /// Persists what changes too often to write every time.
    pub fn save(&self) {
        let (volume, repeat) = {
            let state = self.0.state.borrow();
            (state.volume, state.repeat)
        };
        self.update_config(|c| (c.volume, c.repeat) = (volume, repeat));
        self.save_playback();
    }

    /// Adds a track that started playing to the listening history.
    fn played(&self, track: u64) {
        if self.0.account.borrow().user.is_none() {
            return;
        }
        let core = self.clone();
        self.runtime().spawn(async move {
            if let Err(e) = core.api().add_to_history(track).await {
                tracing::warn!("adding to the history: {e}");
            }
        });
    }
}

struct Loaded {
    id: u64,
    position: Duration,
    result: Result<HlsTrack>,
}

struct Controller {
    core: Core,
    state: watch::Sender<State>,
    /// Player session we listen to; events of older ones are ignored.
    session: Option<SessionId>,
    /// Kept for seeking.
    stream: Option<HlsTrack>,
    loaded_tx: mpsc::UnboundedSender<Loaded>,
    load: Option<JoinHandle<()>>,
    load_id: u64,
    last_retry: Option<Instant>,
    /// The track last added to the listening history.
    reported: Option<u64>,
}

impl Controller {
    async fn run(
        mut self,
        mut commands: mpsc::UnboundedReceiver<Command>,
        mut events: mpsc::UnboundedReceiver<(SessionId, Event)>,
        mut loaded: mpsc::UnboundedReceiver<Loaded>,
    ) {
        loop {
            tokio::select! {
                Some(command) = commands.recv() => self.command(command).await,
                Some((id, event)) = events.recv() => {
                    if self.session == Some(id) {
                        self.event(event).await;
                    }
                }
                Some(loaded) = loaded.recv() => {
                    if loaded.id == self.load_id {
                        self.loaded(loaded);
                    }
                }
                else => break,
            }
        }
    }

    async fn command(&mut self, command: Command) {
        let status = self.state.borrow().status;
        match command {
            Command::Play { tracks, index } => {
                self.state.send_modify(|s| s.queue.set(tracks, index));
                self.start();
            }
            Command::Jump(index) => {
                if self.edit_queue(|q| q.jump(index)) {
                    self.start();
                }
            }
            Command::Enqueue(track) => {
                self.edit_queue(|q| q.append([track]));
            }
            Command::MoveInQueue { from, to } => {
                self.edit_queue(|q| q.move_track(from, to));
            }
            Command::ClearQueue => {
                self.edit_queue(|q| q.clear());
            }
            Command::Toggle if status == Status::Stopped => self.resume(),
            Command::Toggle => self.set_playing(status == Status::Paused),
            Command::SetPlaying(true) if status == Status::Stopped => self.resume(),
            Command::SetPlaying(playing) => self.set_playing(playing),
            Command::Restore { tracks, index, position } => self.state.send_modify(|s| {
                s.queue.set(tracks, index);
                s.resume = Some(position);
            }),
            Command::Next => self.next().await,
            Command::Previous => {
                let restart = self.core.position() > Duration::from_secs(3);
                if restart || !self.edit_queue(Queue::previous) {
                    self.seek(Duration::ZERO);
                } else {
                    self.start();
                }
            }
            Command::Seek(position) => self.seek(position),
            Command::SeekBy(seconds) => {
                let position = self.core.position().as_secs_f64() + seconds;
                self.seek(Duration::from_secs_f64(position.max(0.0)));
            }
            Command::SetVolume(volume) => {
                let volume = volume.clamp(0.0, 1.0);
                self.core.0.player.set_volume(volume);
                self.state.send_modify(|s| s.volume = volume);
            }
            Command::SetRepeat(repeat) => self.state.send_modify(|s| s.repeat = repeat),
            Command::SetShuffle(on) => self.state.send_modify(|s| s.queue.set_shuffled(on)),
        }
    }

    async fn event(&mut self, event: Event) {
        match event {
            Event::Started => self.started(),
            Event::Ended if self.state.borrow().repeat == Repeat::One => self.seek(Duration::ZERO),
            Event::Ended => self.next().await,
            Event::Error(error) => {
                // Stream URLs expire after a while, for example during a long pause.
                let retried = self.last_retry.is_some_and(|t| t.elapsed().as_secs() < 30);
                if retried {
                    self.fail(error);
                } else {
                    tracing::info!("reloading the stream: {error}");
                    self.last_retry = Some(Instant::now());
                    self.load(self.core.position());
                }
            }
        }
    }

    /// Plays the current track of the queue from the beginning.
    /// Continues a restored track where it was, or starts the current one.
    fn resume(&mut self) {
        let at = self.state.borrow().resume.unwrap_or_default();
        self.start_at(at);
    }

    fn started(&mut self) {
        let track = self.state.borrow().track().map(|t| t.id);
        self.state.send_modify(|s| {
            s.timeline += 1;
            if s.status == Status::Loading {
                s.status = Status::Playing;
            }
        });
        // Once per track, not again after every seek.
        if let Some(id) = track
            && self.reported.replace(id) != Some(id)
        {
            self.core.played(id);
            // So a crash or a kill does not lose it.
            self.core.save_playback();
        }
    }

    fn start(&mut self) {
        self.start_at(Duration::ZERO);
    }

    fn start_at(&mut self, position: Duration) {
        self.reported = None;
        let Some(track) = self.state.borrow().track().cloned() else { return };
        self.core.0.player.stop();
        self.session = None;
        self.stream = None;
        self.last_retry = None;
        if !track.is_playable() {
            return self.fail(format!("“{}” can only be played on soundcloud.com", track.title));
        }
        self.core.0.player.set_playing(true);
        self.state.send_modify(|s| {
            s.status = Status::Loading;
            s.error = None;
            s.resume = None;
            s.timeline += 1;
        });
        self.load(position);
    }

    fn load(&mut self, position: Duration) {
        let Some(track) = self.state.borrow().track().cloned() else { return };
        self.cancel_load();
        let (id, core, tx) = (self.load_id, self.core.clone(), self.loaded_tx.clone());
        self.load = Some(tokio::spawn(async move {
            let result = async {
                let url = core.api().playlist_url(&track).await?;
                HlsTrack::open(core.api().http().clone(), &url).await
            };
            let _ = tx.send(Loaded { id, position, result: result.await });
        }));
    }

    fn cancel_load(&mut self) {
        self.load_id += 1;
        if let Some(load) = self.load.take() {
            load.abort();
        }
    }

    fn loaded(&mut self, loaded: Loaded) {
        match loaded.result {
            Ok(stream) => {
                self.session = Some(self.core.0.player.play(stream.clone(), loaded.position));
                self.stream = Some(stream);
            }
            Err(e) => self.fail(format!("{e:#}")),
        }
    }

    fn set_playing(&mut self, playing: bool) {
        let status = self.state.borrow().status;
        if status == Status::Stopped {
            return;
        }
        self.core.0.player.set_playing(playing);
        self.state.send_modify(|s| {
            s.status = match playing {
                true if self.session.is_none() => Status::Loading,
                true => Status::Playing,
                false => Status::Paused,
            }
        });
    }

    fn seek(&mut self, position: Duration) {
        let Some(stream) = &self.stream else { return };
        let end = stream.duration().saturating_sub(Duration::from_millis(500));
        self.session = Some(self.core.0.player.play(stream.clone(), position.min(end)));
        self.state.send_modify(|s| s.timeline += 1);
    }

    async fn next(&mut self) {
        let wrap = self.state.borrow().repeat == Repeat::All;
        if self.edit_queue(|q| q.next(wrap)) || self.queue_related().await {
            self.start();
        } else {
            self.stop();
        }
    }

    /// Extends a finished queue with tracks similar to the last one.
    async fn queue_related(&mut self) -> bool {
        let Some(track) = self.state.borrow().track().cloned() else { return false };
        if !self.core.0.config.borrow().autoplay {
            return false;
        }
        match self.core.api().list(&Listing::Related(track.id)).await {
            Ok(page) => self.edit_queue(|q| {
                q.append(page.collection.iter().filter_map(Item::track).cloned()) && q.next(false)
            }),
            Err(e) => {
                tracing::warn!("related tracks: {e}");
                false
            }
        }
    }

    fn fail(&mut self, error: String) {
        tracing::warn!("playback: {error}");
        self.stop();
        self.state.send_modify(|s| s.error = Some(error));
    }

    fn stop(&mut self) {
        self.cancel_load();
        self.core.0.player.stop();
        self.session = None;
        self.stream = None;
        self.state.send_modify(|s| s.status = Status::Stopped);
    }

    fn edit_queue<R>(&self, edit: impl FnOnce(&mut Queue) -> R) -> R {
        let mut result = None;
        self.state.send_modify(|s| result = Some(edit(&mut s.queue)));
        result.unwrap()
    }
}
