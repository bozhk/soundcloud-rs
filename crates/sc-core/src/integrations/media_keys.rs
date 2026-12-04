//! Media keys and the system's "now playing" panel (MPRIS on Linux).

use std::time::Duration;

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

use crate::{Command, Core, Status};

pub async fn run(core: Core) {
    if let Err(e) = follow(core).await {
        tracing::warn!("media keys are off: {e:?}");
    }
}

async fn follow(core: Core) -> Result<(), souvlaki::Error> {
    // Windows needs the window handle here.
    let config = PlatformConfig { display_name: "SoundCloud", dbus_name: "soundcloud_rs", hwnd: None };
    let mut controls = MediaControls::new(config)?;
    let sender = core.clone();
    controls.attach(move |event| {
        if let Some(command) = command(event) {
            sender.send(command);
        }
    })?;

    let mut state = core.state();
    let mut shown = None;
    loop {
        let now = state.borrow_and_update().clone();
        let track = now.track();
        if shown != track.map(|t| t.id) {
            shown = track.map(|t| t.id);
            let cover = track.and_then(|t| t.artwork(500));
            controls.set_metadata(MediaMetadata {
                title: track.map(|t| t.title.as_str()),
                artist: track.map(|t| t.artist()),
                album: None,
                cover_url: cover.as_deref(),
                duration: track.map(|t| t.duration()),
            })?;
        }
        let progress = Some(MediaPosition(core.position()));
        controls.set_playback(match now.status {
            Status::Stopped => MediaPlayback::Stopped,
            Status::Paused => MediaPlayback::Paused { progress },
            Status::Loading | Status::Playing => MediaPlayback::Playing { progress },
        })?;
        #[cfg(target_os = "linux")]
        controls.set_volume(now.volume.into())?;

        if state.changed().await.is_err() {
            return Ok(());
        }
    }
}

fn command(event: MediaControlEvent) -> Option<Command> {
    let signed = |direction, by: Duration| match direction {
        SeekDirection::Forward => by.as_secs_f64(),
        SeekDirection::Backward => -by.as_secs_f64(),
    };
    Some(match event {
        MediaControlEvent::Play => Command::SetPlaying(true),
        MediaControlEvent::Pause | MediaControlEvent::Stop => Command::SetPlaying(false),
        MediaControlEvent::Toggle => Command::Toggle,
        MediaControlEvent::Next => Command::Next,
        MediaControlEvent::Previous => Command::Previous,
        MediaControlEvent::Seek(d) => Command::SeekBy(signed(d, Duration::from_secs(10))),
        MediaControlEvent::SeekBy(d, by) => Command::SeekBy(signed(d, by)),
        MediaControlEvent::SetPosition(p) => Command::Seek(p.0),
        MediaControlEvent::SetVolume(v) => Command::SetVolume(v as f32),
        _ => return None,
    })
}
