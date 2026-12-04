//! Streams, decodes and plays one track at a time.
//!
//! ```text
//! tokio task: download segments -> decode thread: AAC to PCM -> ring buffer -> audio callback
//! ```
//!
//! Loading and seeking both start a new *session* (a download task, a decode
//! thread and a ring buffer) and drop the old one, so nothing has to be flushed.

mod decode;
mod hls;
mod output;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::Duration,
};

use anyhow::Result;
use rtrb::{Producer, RingBuffer};
use tokio::{runtime::Handle, sync::mpsc as tokio_mpsc};

pub use decode::{Pcm, SegmentDecoder};
pub use hls::HlsTrack;
use output::{Output, Shared, Source};

#[derive(Clone, Debug)]
pub enum Event {
    /// The first samples of the session are ready.
    Started,
    Ended,
    Error(String),
}

/// Identifies what `Player::play` started, so late events can be told apart.
pub type SessionId = u64;

struct Session {
    id: SessionId,
    cancelled: Arc<AtomicBool>,
    start: Duration,
    rate: Arc<AtomicU32>,
    played_frames: Arc<AtomicU64>,
}

enum Message {
    Source { session: SessionId, rate: u32, source: Source },
    Stop,
    DeviceLost,
}

type Events = tokio_mpsc::UnboundedSender<(SessionId, Event)>;

pub struct Player {
    runtime: Handle,
    shared: Arc<Shared>,
    session: Arc<Mutex<Option<Session>>>,
    next_id: AtomicU64,
    output: mpsc::Sender<Message>,
    events: Events,
}

impl Player {
    pub fn new(runtime: Handle) -> (Self, tokio_mpsc::UnboundedReceiver<(SessionId, Event)>) {
        let (events, events_rx) = tokio_mpsc::unbounded_channel();
        let (output, messages) = mpsc::channel();
        let shared =
            Arc::new(Shared { playing: AtomicBool::new(true), gain: AtomicU32::new(1f32.to_bits()) });
        let session = Arc::new(Mutex::new(None));
        thread::Builder::new()
            .name("audio-output".into())
            .spawn({
                let (tx, shared, session, events) =
                    (output.clone(), shared.clone(), session.clone(), events.clone());
                move || run_output(messages, tx, shared, session, events)
            })
            .expect("spawn audio thread");
        let player = Self { runtime, shared, session, next_id: AtomicU64::new(1), output, events };
        (player, events_rx)
    }

    /// Starts `track` at `position`, replacing the current one. Also used to seek.
    pub fn play(&self, track: HlsTrack, position: Duration) -> SessionId {
        let id = self.next_id.fetch_add(1, Relaxed);
        let session = Session {
            id,
            cancelled: Arc::default(),
            start: position,
            rate: Arc::default(),
            played_frames: Arc::default(),
        };
        let worker = Worker {
            id,
            cancelled: session.cancelled.clone(),
            rate: session.rate.clone(),
            played_frames: session.played_frames.clone(),
            output: self.output.clone(),
            events: self.events.clone(),
        };
        self.replace(Some(session));
        let _ = self.output.send(Message::Stop);

        let first = track.segment_at(position);
        let (tx, segments) = tokio_mpsc::channel(2);
        let init = track.init.clone();
        let skip = position.saturating_sub(track.segments[first].start);
        self.runtime.spawn(async move {
            for segment in &track.segments[first..] {
                let data = hls::fetch(&track.http, &segment.url).await;
                let failed = data.is_err();
                // Fails once the session is over and its thread is gone.
                if tx.send(data).await.is_err() || failed {
                    break;
                }
            }
        });
        thread::Builder::new()
            .name("audio-decode".into())
            .spawn(move || {
                let event = match worker.run(init, segments, skip) {
                    Ok(()) => Event::Ended,
                    Err(e) => Event::Error(format!("{e:#}")),
                };
                if !worker.cancelled.load(Relaxed) {
                    let _ = worker.events.send((worker.id, event));
                }
            })
            .expect("spawn decode thread");
        id
    }

    pub fn stop(&self) {
        self.replace(None);
        let _ = self.output.send(Message::Stop);
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.playing.store(playing, Relaxed);
    }

    /// `volume` is 0..=1 as shown to the user; loudness is perceived roughly cubically.
    pub fn set_volume(&self, volume: f32) {
        let gain = volume.clamp(0.0, 1.0).powi(3);
        self.shared.gain.store(gain.to_bits(), Relaxed);
    }

    pub fn position(&self) -> Duration {
        let session = self.session.lock().unwrap();
        let Some(session) = &*session else { return Duration::ZERO };
        let rate = session.rate.load(Relaxed).max(1);
        session.start + Duration::from_secs_f64(session.played_frames.load(Relaxed) as f64 / rate as f64)
    }

    fn replace(&self, session: Option<Session>) {
        if let Some(old) = std::mem::replace(&mut *self.session.lock().unwrap(), session) {
            old.cancelled.store(true, Relaxed);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.replace(None);
    }
}

struct Worker {
    id: SessionId,
    cancelled: Arc<AtomicBool>,
    rate: Arc<AtomicU32>,
    played_frames: Arc<AtomicU64>,
    output: mpsc::Sender<Message>,
    events: Events,
}

impl Worker {
    fn run(
        &self,
        init: bytes::Bytes,
        mut segments: tokio_mpsc::Receiver<Result<bytes::Bytes>>,
        skip: Duration,
    ) -> Result<()> {
        let mut decoder = SegmentDecoder::default();
        let mut buffer: Option<Producer<f32>> = None;

        while let Some(segment) = segments.blocking_recv() {
            let pcm = decoder.decode(&init, &segment?)?;
            let mut samples = &pcm.samples[..];
            if buffer.is_none() {
                let skip = (skip.as_secs_f64() * pcm.rate as f64) as usize * 2;
                samples = &samples[skip.min(samples.len())..];
                buffer = Some(self.start(pcm.rate));
            }
            if !self.write(buffer.as_mut().unwrap(), samples) {
                return Ok(());
            }
        }
        // Let the tail play out before reporting the end.
        if let Some(buffer) = &buffer {
            while buffer.slots() < buffer.buffer().capacity() && !self.is_cancelled() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(())
    }

    fn start(&self, rate: u32) -> Producer<f32> {
        // Half a second, stereo.
        let (producer, samples) = RingBuffer::new(rate as usize);
        self.rate.store(rate, Relaxed);
        let source = Source { samples, played_frames: self.played_frames.clone() };
        let _ = self.output.send(Message::Source { session: self.id, rate, source });
        let _ = self.events.send((self.id, Event::Started));
        producer
    }

    /// Returns false if the session was replaced meanwhile.
    fn write(&self, buffer: &mut Producer<f32>, mut samples: &[f32]) -> bool {
        while !samples.is_empty() {
            if self.is_cancelled() {
                return false;
            }
            // Whole frames only, or the channels would swap.
            let n = (buffer.slots() & !1).min(samples.len());
            if n == 0 {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            let (now, later) = samples.split_at(n);
            for sample in now {
                let _ = buffer.push(*sample);
            }
            samples = later;
        }
        true
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
}

/// Owns the device. It is opened for the first track and reopened when the rate changes.
fn run_output(
    messages: mpsc::Receiver<Message>,
    tx: mpsc::Sender<Message>,
    shared: Arc<Shared>,
    session: Arc<Mutex<Option<Session>>>,
    events: Events,
) {
    let mut output: Option<Output> = None;
    let current = || session.lock().unwrap().as_ref().map(|s| s.id);

    for message in messages {
        match message {
            Message::Source { session, rate, source } => {
                if current() != Some(session) {
                    continue;
                }
                if output.as_ref().is_none_or(|o| o.rate != rate) {
                    output = None;
                    let tx = tx.clone();
                    let lost = move || drop(tx.send(Message::DeviceLost));
                    match Output::open(rate, shared.clone(), lost) {
                        Ok(opened) => output = Some(opened),
                        Err(e) => {
                            let _ = events.send((session, Event::Error(format!("{e:#}"))));
                            continue;
                        }
                    }
                }
                output.as_mut().unwrap().set_source(Some(source));
            }
            Message::Stop => {
                if let Some(output) = &mut output {
                    output.set_source(None);
                }
            }
            Message::DeviceLost => {
                output = None;
                if let Some(id) = current() {
                    let _ = events.send((id, Event::Error("the audio device is gone".into())));
                }
            }
        }
    }
}
