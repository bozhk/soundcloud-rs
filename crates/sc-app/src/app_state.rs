use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{component::WindowExt, *};
use sc_core::{
    Account, Command, Config, Core, DiscordStatus, State, Status,
    api::{Comment, Extras, Item, Listing, Playlist, Track, User},
};
use tokio::sync::watch;

use crate::route::Route;

/// Everything views share. They observe it to redraw and emit [`Route`]s on it to navigate.
pub struct AppState {
    pub core: Core,
    pub player: State,
    pub account: Account,
    pub config: Config,
    pub discord: DiscordStatus,
    /// A picture shown large over everything, like a clicked avatar.
    pub zoomed: Option<String>,
    pub queue_open: bool,
    /// Whether the feed shows reposts too.
    pub feed_reposts: bool,
    /// Id of the playlist the queue was made from.
    playlist: Option<String>,
    load_playlist: Option<Task<()>>,
    sign_in: Option<Task<()>>,
    /// When the account was last read again.
    refreshed: Option<Instant>,
    /// Peaks between 0 and 1 by track id; empty while loading.
    waveforms: HashMap<u64, Arc<[f32]>>,
    /// Full profiles; `None` while loading.
    users: HashMap<u64, Option<Arc<User>>>,
    /// Newest first, by track id; `None` while loading.
    comments: HashMap<u64, Option<Arc<[Comment]>>>,
    /// Comments liked from here; the site does not say which ones were liked before.
    pub liked_comments: std::collections::HashSet<u64>,
    /// What only the site's own page of a track tells; `None` while loading.
    extras: HashMap<u64, Option<Arc<Extras>>>,
    /// First page of lists shown in short, by listing; `None` while loading.
    previews: HashMap<String, Option<Arc<[Item]>>>,
    /// Whole playlists; `None` while loading.
    playlists: HashMap<String, Option<Arc<Playlist>>>,
    /// Dark colors of covers by URL; `None` while loading.
    tints: HashMap<String, Option<u32>>,
    /// How much a search finds; `None` while loading.
    totals: HashMap<String, Option<u64>>,
    _watch: [Task<()>; 4],
}

impl EventEmitter<Route> for AppState {}

#[derive(Clone, Copy)]
pub enum Toggle {
    Like,
    LikePlaylist,
    Repost,
    RepostPlaylist,
    Follow,
}

impl AppState {
    pub fn new(core: Core, cx: &mut Context<Self>) -> Self {
        Self {
            player: core.state().borrow().clone(),
            account: core.account().borrow().clone(),
            config: core.config().borrow().clone(),
            discord: core.discord().borrow().clone(),
            zoomed: None,
            queue_open: false,
            feed_reposts: true,
            playlist: None,
            load_playlist: None,
            sign_in: None,
            refreshed: None,
            waveforms: HashMap::new(),
            users: HashMap::new(),
            comments: HashMap::new(),
            liked_comments: Default::default(),
            extras: HashMap::new(),
            previews: HashMap::new(),
            playlists: HashMap::new(),
            tints: HashMap::new(),
            totals: HashMap::new(),
            _watch: [
                follow(core.state(), cx, |this, player| this.player = player),
                follow(core.account(), cx, |this, account| this.account = account),
                follow(core.config(), cx, |this, config| this.config = config),
                follow(core.discord(), cx, |this, discord| this.discord = discord),
            ],
            core,
        }
    }

    pub fn send(&self, command: Command) {
        self.core.send(command);
    }

    /// Shows `url` large, or closes the picture with `None`.
    pub fn zoom(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        self.zoomed = url;
        cx.notify();
    }

    pub fn is_signing_in(&self) -> bool {
        self.sign_in.is_some()
    }

    /// Signs in with a token, or in a browser window without one.
    pub fn sign_in(&mut self, token: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_signing_in() {
            return;
        }
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move {
            match token {
                Some(token) => core.sign_in(&token).await,
                None => core.sign_in_with_browser().await,
            }
        });
        self.sign_in = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sign_in = None;
                if let Ok(Err(e)) = result {
                    window.push_notification(format!("{e:#}"), cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Likes, reposts or follows; `id` is the track or the user.
    pub fn toggle(&mut self, what: Toggle, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let on = !match what {
            Toggle::Like => &self.account.likes,
            Toggle::LikePlaylist => &self.account.playlist_likes,
            Toggle::Repost => &self.account.reposts,
            Toggle::RepostPlaylist => &self.account.playlist_reposts,
            Toggle::Follow => &self.account.followings,
        }
        .contains(&id);
        if self.account.user.is_none() {
            return self.sign_in(None, window, cx);
        }
        let request = core.runtime().clone().spawn(async move {
            match what {
                Toggle::Like => core.set_liked(id, on).await,
                Toggle::LikePlaylist => core.set_playlist_liked(id, on).await,
                Toggle::Repost => core.set_reposted(id, on).await,
                Toggle::RepostPlaylist => core.set_playlist_reposted(id, on).await,
                Toggle::Follow => core.set_following(id, on).await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Err(e)) = request.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match on && needs_browser(e.as_ref()) {
                true => this.refused(window, cx),
                false => window.push_notification(e.to_string(), cx),
            });
        })
        .detach();
    }

    /// SoundCloud only accepts some actions from its own website and apps.
    fn refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = "SoundCloud nie pozwala na to poza swoją stroną i aplikacjami. \
            Zrób to tam, a tutaj pojawi się samo.";
        window.push_notification(message, cx);
    }

    /// Picks up likes and follows made elsewhere; called when the window comes to the front.
    pub fn refresh_account(&mut self) {
        let fresh = self.refreshed.is_some_and(|at| at.elapsed() < Duration::from_secs(30));
        if fresh || self.account.user.is_none() {
            return;
        }
        self.refreshed = Some(Instant::now());
        let core = self.core.clone();
        core.runtime().clone().spawn(async move {
            if let Err(e) = core.refresh_account().await {
                tracing::warn!("refreshing the account: {e:#}");
            }
        });
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.player.status, Status::Playing | Status::Loading)
    }

    pub fn is_current(&self, item: &Item) -> bool {
        match item {
            Item::Track(track) => self.player.track().is_some_and(|t| t.id == track.id),
            Item::Playlist(playlist) => self.playlist.as_ref() == Some(&playlist.id),
            Item::User(_) => false,
        }
    }

    /// Plays from `track`, or from the start. Without a `track`, a second call pauses.
    pub fn play_playlist(
        &mut self,
        playlist: &Playlist,
        track: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.play_list(playlist.id.clone(), track, window, cx);
    }

    /// Plays tracks related to a user.
    pub fn play_station(&mut self, user: u64, window: &mut Window, cx: &mut Context<Self>) {
        let id = format!("soundcloud:system-playlists:artist-stations:{user}");
        self.play_list(id, None, window, cx);
    }

    /// Adds all tracks of a playlist to the end of the queue.
    pub fn enqueue_playlist(&mut self, id: String) {
        let core = self.core.clone();
        core.runtime().clone().spawn(async move {
            match core.api().playlist_tracks(&id).await {
                Ok(tracks) => tracks.into_iter().for_each(|t| core.send(Command::Enqueue(Arc::new(t)))),
                Err(e) => tracing::warn!("queueing a playlist: {e}"),
            }
        });
    }

    fn play_list(&mut self, id: String, track: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        if track.is_none() && self.playlist.as_ref() == Some(&id) {
            return self.send(Command::Toggle);
        }
        let core = self.core.clone();
        let request = core.runtime().clone().spawn({
            let id = id.clone();
            async move { core.api().playlist_tracks(&id).await }
        });
        self.load_playlist = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(tracks) = request.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match tracks {
                Ok(tracks) => {
                    let start = |t: &Track| track.map_or(t.is_playable(), |id| t.id == id);
                    let index = tracks.iter().position(start).unwrap_or(0);
                    let tracks = tracks.into_iter().map(Arc::new).collect();
                    this.send(Command::Play { tracks, index });
                    this.playlist = Some(id);
                }
                Err(e) => window.push_notification(e.to_string(), cx),
            });
        }));
    }

    /// The whole profile of a user, fetched on first use.
    pub fn user_details(&mut self, id: u64, cx: &mut Context<Self>) -> Option<Arc<User>> {
        if let Some(user) = self.users.get(&id) {
            return user.clone();
        }
        self.users.insert(id, None);
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move { core.api().user_details(id).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(user)) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.users.insert(id, Some(Arc::new(user)));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// Lists change on every visit; profiles mostly do not.
    pub fn forget_previews(&mut self) {
        self.previews.clear();
    }

    /// A playlist with its first tracks, fetched on first use.
    pub fn playlist_details(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<Playlist>> {
        if let Some(playlist) = self.playlists.get(id) {
            return playlist.clone();
        }
        let id = id.to_owned();
        self.playlists.insert(id.clone(), None);
        let (core, key) = (self.core.clone(), id.clone());
        let request = core.runtime().clone().spawn(async move { core.api().playlist(&id).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(playlist)) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.playlists.insert(key, Some(Arc::new(playlist)));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// A dark color that goes with a picture, worked out on first use.
    pub fn tint(&mut self, url: String, cx: &mut Context<Self>) -> Option<u32> {
        if let Some(tint) = self.tints.get(&url) {
            return *tint;
        }
        self.tints.insert(url.clone(), None);
        let (core, from) = (self.core.clone(), url.clone());
        let request = core.runtime().clone().spawn(async move {
            let bytes = core.api().http().get(from).send().await.ok()?.bytes().await.ok()?;
            let picture = image::load_from_memory(&bytes).ok()?.thumbnail(48, 48).to_rgb8();
            Some(dark_color(picture.pixels().map(|p| p.0)))
        });
        cx.spawn(async move |this, cx| {
            let Ok(Some(tint)) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.tints.insert(url, Some(tint));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// How many items a search finds, asked on first use.
    pub fn total(&mut self, listing: Listing, cx: &mut Context<Self>) -> Option<u64> {
        let key = format!("{listing:?}");
        if let Some(total) = self.totals.get(&key) {
            return *total;
        }
        self.totals.insert(key.clone(), None);
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move { core.api().total(&listing).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(total)) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.totals.insert(key, Some(total));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// Fetches a list again the next time it is shown.
    pub fn forget_preview(&mut self, listing: &Listing, cx: &mut Context<Self>) {
        self.previews.remove(&format!("{listing:?}"));
        cx.notify();
    }

    /// The first few items of a list, fetched on first use.
    pub fn preview(&mut self, listing: Listing, cx: &mut Context<Self>) -> Option<Arc<[Item]>> {
        let key = format!("{listing:?}");
        if let Some(items) = self.previews.get(&key) {
            return items.clone();
        }
        self.previews.insert(key.clone(), None);
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move { core.api().list(&listing).await });
        cx.spawn(async move |this, cx| {
            let items = match request.await {
                Ok(Ok(page)) => page.collection,
                _ => Vec::new(),
            };
            let _ = this.update(cx, |this, cx| {
                this.previews.insert(key, Some(items.into()));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// The comments of a track, fetched on first use.
    pub fn comments(&mut self, track: u64, cx: &mut Context<Self>) -> Option<Arc<[Comment]>> {
        if let Some(comments) = self.comments.get(&track) {
            return comments.clone();
        }
        self.comments.insert(track, None);
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move { core.api().comments(track).await });
        cx.spawn(async move |this, cx| {
            let comments = match request.await {
                Ok(Ok(comments)) => comments,
                _ => Vec::new(),
            };
            let _ = this.update(cx, |this, cx| {
                this.comments.insert(track, Some(comments.into()));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// Fans and the like, fetched on first use.
    pub fn extras(&mut self, track: &Arc<Track>, cx: &mut Context<Self>) -> Option<Arc<Extras>> {
        let id = track.id;
        if let Some(extras) = self.extras.get(&id) {
            return extras.clone();
        }
        self.extras.insert(id, None);
        let (core, track) = (self.core.clone(), track.clone());
        let request = core.runtime().clone().spawn(async move { core.api().extras(&track).await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(extras)) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.extras.insert(id, Some(Arc::new(extras)));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// Posts a comment where the track is now, or at its start if it is not playing.
    pub fn post_comment(&mut self, track: &Track, body: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.account.user.is_none() {
            return self.sign_in(None, window, cx);
        }
        let playing = self.player.track().is_some_and(|t| t.id == track.id);
        let at = if playing { self.core.position().as_millis() as u64 } else { 0 };
        let (id, core) = (track.id, self.core.clone());
        let request =
            core.runtime().clone().spawn(async move { core.api().post_comment(id, &body, at).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(comment)) => {
                    let old = this.comments.get(&id).cloned().flatten().unwrap_or_default();
                    let comments: Vec<_> = std::iter::once(comment).chain(old.iter().cloned()).collect();
                    this.comments.insert(id, Some(comments.into()));
                    cx.notify();
                }
                Ok(Err(e)) if needs_browser(&e) => this.refused(window, cx),
                Ok(Err(e)) => window.push_notification(e.to_string(), cx),
                Err(e) => window.push_notification(e.to_string(), cx),
            });
        })
        .detach();
    }

    pub fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move { core.api().clear_history().await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Err(e)) = request.await else { return };
            let _ = this.update_in(cx, |_, window, cx| window.push_notification(e.to_string(), cx));
        })
        .detach();
    }

    /// Deletes one of the signed-in user's comments.
    pub fn like_comment(&mut self, track_id: u64, comment_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.account.user.is_none() {
            return self.sign_in(None, window, cx);
        }
        let liked = !self.liked_comments.contains(&comment_id);
        let flip = move |this: &mut Self, on: bool| {
            if on { this.liked_comments.insert(comment_id) } else { this.liked_comments.remove(&comment_id) };
        };
        flip(self, liked);
        cx.notify();
        let core = self.core.clone();
        let request = core
            .runtime()
            .clone()
            .spawn(async move { core.api().set_comment_liked(track_id, comment_id, liked).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(())) => {}
                other => {
                    flip(this, !liked);
                    cx.notify();
                    match other {
                        Ok(Err(e)) => window.push_notification(e.to_string(), cx),
                        Err(e) => window.push_notification(e.to_string(), cx),
                        Ok(Ok(())) => {}
                    }
                }
            });
        })
        .detach();
    }

    pub fn delete_comment(&mut self, track_id: u64, comment_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let request = core.runtime().clone().spawn(async move { core.api().delete_comment(comment_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(())) => {
                    let old = this.comments.get(&track_id).cloned().flatten().unwrap_or_default();
                    let comments: Vec<_> = old.iter().filter(|c| c.id != comment_id).cloned().collect();
                    this.comments.insert(track_id, Some(comments.into()));
                    cx.notify();
                }
                Ok(Err(e)) if needs_browser(&e) => this.refused(window, cx),
                Ok(Err(e)) => window.push_notification(e.to_string(), cx),
                Err(e) => window.push_notification(e.to_string(), cx),
            });
        })
        .detach();
    }

    /// The waveform of a track, fetched on first use.
    pub fn waveform(&mut self, track: &Track, cx: &mut Context<Self>) -> Arc<[f32]> {
        if let Some(samples) = self.waveforms.get(&track.id) {
            return samples.clone();
        }
        self.waveforms.insert(track.id, Arc::default());
        if let Some(url) = track.waveform_url.clone() {
            let (id, core) = (track.id, self.core.clone());
            let request = core.runtime().clone().spawn(async move { core.api().waveform(&url).await });
            cx.spawn(async move |this, cx| {
                let Ok(Ok(wave)) = request.await else { return };
                let height = wave.height.max(1) as f32;
                let _ = this.update(cx, |this, cx| {
                    let samples = wave.samples.iter().map(|s| *s as f32 / height).collect();
                    this.waveforms.insert(id, samples);
                    cx.notify();
                });
            })
            .detach();
        }
        Arc::default()
    }
}

/// The most common shade among the darker, colorful pixels, dimmed for white text on top.
fn dark_color(pixels: impl Iterator<Item = [u8; 3]>) -> u32 {
    let mut shades: HashMap<[u8; 3], ([u32; 3], u32)> = HashMap::new();
    for p in pixels {
        let light = p.iter().map(|c| *c as u32).sum::<u32>() / 3;
        if (20..130).contains(&light) {
            let (sum, n) = shades.entry(p.map(|c| c / 40)).or_default();
            for (sum, c) in sum.iter_mut().zip(p) {
                *sum += c as u32;
            }
            *n += 1;
        }
    }
    let Some((sum, n)) = shades.into_values().max_by_key(|(_, n)| *n) else { return 0x1b1b1b };
    let [r, g, b] = sum.map(|c| c / n);
    // As dark as the site makes it, whatever the shade was.
    let scale = |c: u32| c * 26 / ((r + g + b) / 3).max(26);
    scale(r) << 16 | scale(g) << 8 | scale(b)
}

/// Plays a track along with the other tracks around it, or opens anything else.
pub fn activate(app: &Entity<AppState>, items: &[Item], index: usize, cx: &mut App) {
    match &items[index] {
        Item::Track(track) if !track.is_playable() => cx.open_url(&track.permalink_url),
        Item::Track(_) => {
            if app.read(cx).is_current(&items[index]) {
                return app.read(cx).send(Command::Toggle);
            }
            app.update(cx, |app, _| {
                (app.playlist, app.load_playlist) = (None, None);
                app.send(Command::Play {
                    tracks: items.iter().filter_map(Item::track).cloned().collect(),
                    index: items[..index].iter().filter_map(Item::track).count(),
                });
            });
        }
        Item::Playlist(playlist) => go(app, Route::Playlist(playlist.clone()), cx),
        Item::User(user) => go(app, Route::user(user), cx),
    }
}

pub fn go(app: &Entity<AppState>, route: Route, cx: &mut App) {
    app.update(cx, |_, cx| cx.emit(route));
}

/// Whether SoundCloud's bot protection turned the request down.
fn needs_browser(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut source = Some(error);
    while let Some(error) = source {
        if let Some(sc_core::api::Error::Status(status)) = error.downcast_ref() {
            return *status == 403;
        }
        source = error.source();
    }
    false
}

fn follow<T: Clone + Send + Sync + 'static>(
    mut changes: watch::Receiver<T>,
    cx: &mut Context<AppState>,
    set: fn(&mut AppState, T),
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        while changes.changed().await.is_ok() {
            let value = changes.borrow_and_update().clone();
            let updated = this.update(cx, |this, cx| {
                set(this, value);
                cx.notify();
            });
            if updated.is_err() {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use sc_core::api::Error;

    use super::needs_browser;

    #[test]
    fn recognizes_bot_protection() {
        let forbidden = anyhow::Error::from(Error::Status(reqwest::StatusCode::FORBIDDEN));
        assert!(needs_browser(forbidden.as_ref()));
        let missing = anyhow::Error::from(Error::Status(reqwest::StatusCode::NOT_FOUND));
        assert!(!needs_browser(missing.as_ref()));
        assert!(!needs_browser(anyhow::anyhow!("offline").as_ref()));
    }
}
