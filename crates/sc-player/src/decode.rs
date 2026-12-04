use std::io::Cursor;

use anyhow::{Context, Result};
use bytes::Bytes;
use symphonia::core::{
    codecs::audio::AudioDecoder,
    errors::Error,
    formats::{TrackType, probe::Hint},
    io::MediaSourceStream,
};

/// Decodes fMP4 segments to interleaved stereo.
///
/// Every segment is demuxed on its own (init + segment is a complete file), but
/// they share one decoder, so there is no gap between segments.
#[derive(Default)]
pub struct SegmentDecoder {
    decoder: Option<Box<dyn AudioDecoder>>,
    interleaved: Vec<f32>,
}

pub struct Pcm {
    pub rate: u32,
    /// Interleaved stereo.
    pub samples: Vec<f32>,
}

impl SegmentDecoder {
    pub fn decode(&mut self, init: &Bytes, segment: &Bytes) -> Result<Pcm> {
        let file = Cursor::new([&init[..], &segment[..]].concat());
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("mp4");
        let mut format =
            symphonia::default::get_probe().probe(&hint, source, Default::default(), Default::default())?;
        let track = format.default_track(TrackType::Audio).context("no audio track")?;
        let track_id = track.id;

        if self.decoder.is_none() {
            let params = track.codec_params.as_ref().and_then(|p| p.audio());
            self.decoder = Some(
                symphonia::default::get_codecs()
                    .make_audio_decoder(params.context("no codec parameters")?, &Default::default())?,
            );
        }
        let decoder = self.decoder.as_mut().unwrap();

        let mut pcm = Pcm { rate: 0, samples: Vec::new() };
        while let Some(packet) = format.next_packet()? {
            if packet.track_id != track_id {
                continue;
            }
            let audio = match decoder.decode(&packet) {
                Ok(audio) => audio,
                // One broken packet is a click, not a reason to stop.
                Err(Error::DecodeError(e)) => {
                    tracing::debug!("skipping a packet: {e}");
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            pcm.rate = audio.spec().rate();
            audio.copy_to_vec_interleaved(&mut self.interleaved);
            match audio.num_planes() {
                1 => pcm.samples.extend(self.interleaved.iter().flat_map(|s| [*s, *s])),
                2 => pcm.samples.extend_from_slice(&self.interleaved),
                n => pcm.samples.extend(self.interleaved.chunks_exact(n).flat_map(|f| [f[0], f[1]])),
            }
        }
        anyhow::ensure!(pcm.rate > 0, "the segment has no audio");
        Ok(pcm)
    }
}
