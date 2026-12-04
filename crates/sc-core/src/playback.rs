//! What was playing, kept across restarts.

use std::{fs, io::ErrorKind, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{Command, Core, Status};

const FILE: &str = "playback.json";
/// Enough for any queue someone means to come back to.
const LIMIT: usize = 500;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    /// Track ids of the queue, in play order.
    queue: Vec<u64>,
    index: usize,
    /// Milliseconds.
    position: u64,
}

impl Core {
    /// Puts back the queue and track of the last run, paused. Needs the network.
    pub async fn restore_playback(&self) -> Result<()> {
        let text = match fs::read_to_string(self.0.dir.join(FILE)) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e).context("reading the last queue"),
        };
        let saved: Saved = serde_json::from_str(&text)?;
        let Some(&current) = saved.queue.get(saved.index) else { return Ok(()) };
        let tracks = self.api().tracks(&saved.queue).await?;
        // Tracks deleted since then are missing, so find the current one again.
        let Some(index) = tracks.iter().position(|t| t.id == current) else { return Ok(()) };
        // The user may have started something meanwhile.
        if self.0.state.borrow().track().is_some() {
            return Ok(());
        }
        let tracks = tracks.into_iter().map(Arc::new).collect();
        self.send(Command::Restore { tracks, index, position: Duration::from_millis(saved.position) });
        Ok(())
    }

    pub(crate) fn save_playback(&self) {
        let saved = {
            let state = self.0.state.borrow();
            let tracks = state.queue.tracks();
            let start = state.queue.index().saturating_sub(LIMIT / 2);
            let position = match state.status {
                Status::Stopped => state.resume.unwrap_or_default(),
                _ => self.position(),
            };
            Saved {
                queue: tracks.iter().skip(start).take(LIMIT).map(|t| t.id).collect(),
                index: state.queue.index() - start,
                position: position.as_millis() as u64,
            }
        };
        let path = self.0.dir.join(FILE);
        let result = fs::create_dir_all(&self.0.dir).and_then(|()| {
            fs::write(path.with_extension("tmp"), serde_json::to_vec(&saved)?)?;
            fs::rename(path.with_extension("tmp"), &path)
        });
        if let Err(e) = result {
            tracing::warn!("saving the queue: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Saved;

    #[test]
    fn round_trips() {
        let saved = Saved { queue: vec![3, 1, 2], index: 1, position: 61_500 };
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<Saved>(&text).unwrap(), saved);
    }
}
