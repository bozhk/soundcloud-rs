use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::{Core, State, Status};

/// The Discord application of github.com/richardhbtz/soundcloud-rpc.
const APP_ID: &str = "1090770350251458592";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum DiscordStatus {
    #[default]
    Off,
    /// Discord is not running.
    Waiting,
    Connected,
    Error(String),
}

pub fn run(core: Core) {
    let mut state = core.state();
    let mut config = core.config();
    let mut client: Option<DiscordIpcClient> = None;
    let mut shown = None;
    loop {
        let active = config.borrow_and_update().discord_presence;
        let now = state.borrow_and_update().clone();

        if !active && let Some(mut client) = client.take() {
            // Discord drops the activity along with the connection.
            let _ = client.close();
        }
        let mut status = if active { DiscordStatus::Connected } else { DiscordStatus::Off };
        if active && client.is_none() {
            shown = None;
            match connect() {
                Ok(Some(connected)) => client = Some(connected),
                Ok(None) => status = DiscordStatus::Waiting,
                Err(e) => status = DiscordStatus::Error(e.to_string()),
            }
        }
        // Volume and queue edits must not eat into Discord's rate limit, and
        // a loading track should not blank the status for a moment.
        let key = (now.track().map(|t| t.id), now.status, now.timeline);
        if let Some(connected) = &mut client
            && shown != Some(key)
            && now.status != Status::Loading
        {
            match show(connected, &core, &now) {
                Ok(()) => shown = Some(key),
                Err(e) => {
                    tracing::warn!("discord: {e:#}");
                    status = DiscordStatus::Error(e.to_string());
                    client = None;
                }
            }
        }
        core.0.discord.send_if_modified(|s| std::mem::replace(s, status.clone()) != status);

        let reconnect = active && client.is_none();
        core.runtime().block_on(async {
            tokio::select! {
                _ = state.changed() => {}
                _ = config.changed() => {}
                _ = sleep(Duration::from_secs(15)), if reconnect => {}
            }
            // Several quick changes become one update.
            sleep(Duration::from_millis(500)).await;
        });
    }
}

/// `None` if Discord is not running.
fn connect() -> Result<Option<DiscordIpcClient>> {
    let mut client = DiscordIpcClient::new(APP_ID);
    if client.connect_ipc().is_err() {
        return Ok(None);
    }
    // `connect()` would ignore a refusal.
    client.send(json!({ "v": 1, "client_id": APP_ID }), 0)?;
    check(&mut client)?;
    Ok(Some(client))
}

fn show(client: &mut DiscordIpcClient, core: &Core, state: &State) -> Result<()> {
    match state.track().filter(|_| state.status == Status::Playing) {
        None => client.clear_activity()?,
        Some(track) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
            let start = now.saturating_sub(core.position());
            let end = start + track.duration();
            let mut assets = Assets::new();
            if let Some(artwork) = track.artwork(500) {
                assets = assets.large_image(artwork);
            }
            let times = Timestamps::new().start(start.as_millis() as i64).end(end.as_millis() as i64);
            client.set_activity(
                Activity::new()
                    .activity_type(ActivityType::Listening)
                    .status_display_type(StatusDisplayType::State)
                    .name(text(track.artist()))
                    .details(text(&track.title))
                    .details_url(track.permalink_url.as_str())
                    .state(text(track.artist()))
                    .assets(assets)
                    .timestamps(times)
                    .buttons(vec![Button::new("SoundCloud", track.permalink_url.as_str())]),
            )?;
        }
    }
    check(client)
}

/// Reads the answer to the last message; unread ones would fill up the socket.
fn check(client: &mut DiscordIpcClient) -> Result<()> {
    const CLOSE: u32 = 2;
    let (op, answer) = client.recv()?;
    if op == CLOSE || answer["evt"] == "ERROR" {
        let message = [&answer["message"], &answer["data"]["message"]];
        bail!("{}", message.into_iter().find_map(Value::as_str).unwrap_or("refused by Discord"));
    }
    Ok(())
}

/// Discord rejects text outside of 2..=128 characters.
fn text(text: &str) -> String {
    let mut text: String = text.chars().take(128).collect();
    while text.chars().count() < 2 {
        text.push('\u{2800}');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn fits_discord_limits() {
        assert_eq!(text("x").chars().count(), 2);
        assert_eq!(text(&"я".repeat(300)).chars().count(), 128);
    }
}
