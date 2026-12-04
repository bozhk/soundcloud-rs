use std::sync::Arc;

use sc_api::Track;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// Tracks in play order. Ones that cannot be played are skipped.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    tracks: Vec<Arc<Track>>,
    /// Order before shuffling, while shuffle is on.
    unshuffled: Option<Vec<Arc<Track>>>,
    index: usize,
}

impl Queue {
    pub fn tracks(&self) -> &[Arc<Track>] {
        &self.tracks
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn current(&self) -> Option<&Arc<Track>> {
        self.tracks.get(self.index)
    }

    pub fn is_shuffled(&self) -> bool {
        self.unshuffled.is_some()
    }

    /// Replaces the queue. Shuffle stays on if it was.
    pub fn set(&mut self, tracks: Vec<Arc<Track>>, index: usize) {
        let shuffled = self.is_shuffled();
        *self = Self { tracks, unshuffled: None, index };
        if shuffled {
            self.set_shuffled(true);
        }
    }

    /// Adds tracks that are not queued yet; returns whether there were any.
    pub fn append(&mut self, tracks: impl IntoIterator<Item = Arc<Track>>) -> bool {
        let before = self.tracks.len();
        for track in tracks {
            if self.tracks.iter().all(|t| t.id != track.id) {
                if let Some(original) = &mut self.unshuffled {
                    original.push(track.clone());
                }
                self.tracks.push(track);
            }
        }
        self.tracks.len() > before
    }

    /// Moves a track so that it ends up at `to`; what plays keeps playing.
    pub fn move_track(&mut self, from: usize, to: usize) {
        let len = self.tracks.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let track = self.tracks.remove(from);
        self.tracks.insert(to, track);
        self.index = match self.index {
            i if i == from => to,
            i if from < i && i <= to => i - 1,
            i if to <= i && i < from => i + 1,
            i => i,
        };
    }

    /// Leaves only the current track.
    pub fn clear(&mut self) {
        let current: Vec<_> = self.current().cloned().into_iter().collect();
        self.unshuffled = self.unshuffled.take().map(|_| current.clone());
        (self.tracks, self.index) = (current, 0);
    }

    pub fn jump(&mut self, index: usize) -> bool {
        let valid = index < self.tracks.len();
        if valid {
            self.index = index;
        }
        valid
    }

    /// Moves to the next playable track, wrapping around if `wrap`.
    pub fn next(&mut self, wrap: bool) -> bool {
        let len = self.tracks.len();
        let end = if wrap { self.index + len + 1 } else { len };
        self.go_to_playable((self.index + 1..end).map(|i| i % len))
    }

    pub fn previous(&mut self) -> bool {
        self.go_to_playable((0..self.index).rev())
    }

    /// Shuffling keeps the current track playing and moves it to the top.
    pub fn set_shuffled(&mut self, shuffled: bool) {
        if shuffled == self.is_shuffled() {
            return;
        }
        let current = self.current().map(|t| t.id);
        if let Some(original) = self.unshuffled.take() {
            self.tracks = original;
            self.index = self.tracks.iter().position(|t| Some(t.id) == current).unwrap_or(0);
        } else {
            self.unshuffled = Some(self.tracks.clone());
            if current.is_some() {
                self.tracks.swap(0, self.index);
                fastrand::shuffle(&mut self.tracks[1..]);
            }
            self.index = 0;
        }
    }

    fn go_to_playable(&mut self, mut indices: impl Iterator<Item = usize>) -> bool {
        let found = indices.find(|&i| self.tracks[i].is_playable());
        self.index = found.unwrap_or(self.index);
        found.is_some()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn moving_keeps_the_current_track() {
        let mut q = Queue::default();
        q.set((1..=4).map(|id| track(id, "hls")).collect(), 1);
        q.move_track(3, 0);
        assert_eq!(q.tracks().iter().map(|t| t.id).collect::<Vec<_>>(), [4, 1, 2, 3]);
        assert_eq!(q.current().unwrap().id, 2);
        // Moving the playing track itself takes it along; moving one past it shifts the index.
        q.move_track(2, 3);
        assert_eq!((q.current().unwrap().id, q.index()), (2, 3));
        q.move_track(0, 3);
        assert_eq!((q.current().unwrap().id, q.index()), (2, 2));
    }

    use super::*;

    fn track(id: u64, protocol: &str) -> Arc<Track> {
        let track = serde_json::json!({
            "id": id, "title": "t", "permalink_url": "", "duration": 1000,
            "user": { "id": 1, "username": "u", "permalink_url": "" },
            "media": { "transcodings": [{
                "url": "", "preset": "aac_160k",
                "format": { "protocol": protocol, "mime_type": "audio/mp4" },
            }] },
        });
        Arc::new(serde_json::from_value(track).unwrap())
    }

    fn queue(protected: &[u64]) -> Queue {
        let protocol = |id| if protected.contains(&id) { "ctr-encrypted-hls" } else { "hls" };
        let mut queue = Queue::default();
        queue.set((0..5).map(|id| track(id, protocol(id))).collect(), 0);
        queue
    }

    #[test]
    fn skips_protected_tracks() {
        let mut q = queue(&[1, 2, 4]);
        assert!(q.next(false));
        assert_eq!(q.index(), 3);
        assert!(!q.next(false));
        assert_eq!(q.index(), 3);
        assert!(q.next(true));
        assert_eq!(q.index(), 0);
        assert!(!q.previous());
    }

    #[test]
    fn wraps_to_the_only_playable_track() {
        let mut q = queue(&[1, 2, 3, 4]);
        assert!(q.next(true));
        assert_eq!(q.index(), 0);
        assert!(!Queue::default().next(true));
    }

    #[test]
    fn shuffle_keeps_current_and_restores_order() {
        let mut q = queue(&[]);
        q.jump(3);
        q.set_shuffled(true);
        assert_eq!((q.index(), q.current().unwrap().id), (0, 3));
        q.append([track(9, "hls"), track(1, "hls")]);
        q.set_shuffled(false);
        assert_eq!((q.index(), q.current().unwrap().id), (3, 3));
        let ids: Vec<_> = q.tracks().iter().map(|t| t.id).collect();
        assert_eq!(ids, [0, 1, 2, 3, 4, 9]);
    }
}
