//! SoundCloud serves every track as a VOD playlist of fragmented MP4 segments.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use reqwest::Url;

/// A parsed playlist plus the init segment every media segment needs.
#[derive(Clone, Debug)]
pub struct HlsTrack {
    pub(crate) http: reqwest::Client,
    pub(crate) init: Bytes,
    pub(crate) segments: Arc<[Segment]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Segment {
    pub url: Url,
    pub start: Duration,
    pub duration: Duration,
}

impl HlsTrack {
    pub async fn open(http: reqwest::Client, playlist_url: &str) -> Result<Self> {
        let base = Url::parse(playlist_url)?;
        let text = http.get(base.clone()).send().await?.error_for_status()?.text().await?;
        let (init, segments) = parse(&base, &text)?;
        let init = fetch(&http, &init).await.context("init segment")?;
        Ok(Self { http, init, segments: segments.into() })
    }

    pub fn duration(&self) -> Duration {
        self.segments.last().map_or(Duration::ZERO, |s| s.start + s.duration)
    }

    /// Index of the segment playing at `position`.
    pub(crate) fn segment_at(&self, position: Duration) -> usize {
        self.segments.partition_point(|s| s.start <= position).saturating_sub(1)
    }
}

pub(crate) async fn fetch(http: &reqwest::Client, url: &Url) -> Result<Bytes> {
    Ok(http.get(url.clone()).send().await?.error_for_status()?.bytes().await?)
}

fn parse(base: &Url, text: &str) -> Result<(Url, Vec<Segment>)> {
    let mut init = None;
    let mut segments = Vec::new();
    let mut start = Duration::ZERO;
    let mut duration = Duration::ZERO;

    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            let uri = attrs.split("URI=\"").nth(1).and_then(|s| s.split('"').next());
            init = Some(base.join(uri.context("EXT-X-MAP without URI")?)?);
        } else if let Some(info) = line.strip_prefix("#EXTINF:") {
            let secs = info.split(',').next().unwrap_or_default().parse()?;
            duration = Duration::try_from_secs_f64(secs)?;
        } else if line.starts_with("#EXT-X-KEY:") && !line.contains("METHOD=NONE") {
            anyhow::bail!("the stream is encrypted");
        } else if !line.starts_with('#') {
            segments.push(Segment { url: base.join(line)?, start, duration });
            start += duration;
        }
    }
    ensure!(!segments.is_empty(), "the playlist has no segments");
    Ok((init.context("the playlist has no init segment")?, segments))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYLIST: &str = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4?a=1\"\n\
        #EXTINF:10.0,\ndata0.m4s\n#EXTINF:10.0,\nhttps://cdn.test/data1.m4s\n#EXTINF:2.5,\ndata2.m4s\n";

    #[test]
    fn parses_and_seeks() {
        let base = Url::parse("https://host.test/x/playlist.m3u8").unwrap();
        let (init, segments) = parse(&base, PLAYLIST).unwrap();
        assert_eq!(init.as_str(), "https://host.test/x/init.mp4?a=1");
        assert_eq!(segments[1].url.as_str(), "https://cdn.test/data1.m4s");

        let track = HlsTrack { http: reqwest::Client::new(), init: Bytes::new(), segments: segments.into() };
        assert_eq!(track.duration(), Duration::from_millis(22_500));
        assert_eq!(track.segment_at(Duration::ZERO), 0);
        assert_eq!(track.segment_at(Duration::from_secs(10)), 1);
        assert_eq!(track.segment_at(Duration::from_secs(99)), 2);
    }

    #[test]
    fn rejects_encrypted() {
        let base = Url::parse("https://host.test/").unwrap();
        assert!(parse(&base, "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n").is_err());
    }
}
