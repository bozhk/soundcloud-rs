//! The sound card side. The callback never locks, allocates or frees.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
};

use anyhow::{Context, Result};
use cpal::{
    BufferSize, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};

/// Settings and progress shared with the callback.
pub struct Shared {
    pub playing: AtomicBool,
    /// Bits of an `f32` gain.
    pub gain: AtomicU32,
}

/// Decoded audio of one playback session.
pub struct Source {
    pub samples: Consumer<f32>,
    pub played_frames: Arc<AtomicU64>,
}

pub struct Output {
    _stream: cpal::Stream,
    pub rate: u32,
    sources: Producer<Option<Source>>,
    /// Replaced sources come back here to be freed outside the callback.
    trash: Consumer<Source>,
}

impl Output {
    pub fn open(rate: u32, shared: Arc<Shared>, on_error: impl Fn() + Send + 'static) -> Result<Self> {
        let device = cpal::default_host().default_output_device().context("no audio device")?;
        let config = StreamConfig { channels: 2, sample_rate: rate, buffer_size: BufferSize::Default };
        let (sources, mut incoming) = RingBuffer::<Option<Source>>::new(16);
        let (mut discard, trash) = RingBuffer::<Source>::new(32);

        let mut current: Option<Source> = None;
        let mut gain = 0.0f32;
        // Fades over ~5 ms, so pausing and volume changes do not click.
        let step = 1.0 / (rate as f32 * 0.005);

        let stream = device.build_output_stream(
            config,
            move |out: &mut [f32], _| {
                while discard.slots() > 0
                    && let Ok(next) = incoming.pop()
                {
                    if let Some(old) = std::mem::replace(&mut current, next) {
                        let _ = discard.push(old);
                    }
                }
                let target = match shared.playing.load(Relaxed) {
                    true => f32::from_bits(shared.gain.load(Relaxed)),
                    false => 0.0,
                };
                let paused = !shared.playing.load(Relaxed);
                let mut played = 0;
                for frame in out.as_chunks_mut::<2>().0 {
                    gain += (target - gain).clamp(-step, step);
                    frame.fill(0.0);
                    if paused && gain == 0.0 {
                        continue;
                    }
                    if let Some(source) = &mut current
                        && source.samples.slots() >= 2
                    {
                        for out in frame {
                            *out = source.samples.pop().unwrap_or(0.0) * gain;
                        }
                        played += 1;
                    }
                }
                if let Some(source) = &current {
                    source.played_frames.fetch_add(played, Relaxed);
                }
            },
            move |e| {
                tracing::warn!("audio output: {e}");
                if matches!(
                    e.kind(),
                    cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated
                ) {
                    on_error();
                }
            },
            None,
        )?;
        stream.play()?;
        Ok(Self { _stream: stream, rate, sources, trash })
    }

    /// Replaces whatever is playing; `None` is silence.
    pub fn set_source(&mut self, source: Option<Source>) {
        while self.trash.pop().is_ok() {}
        if self.sources.push(source).is_err() {
            tracing::warn!("the audio callback is stuck");
        }
    }
}
