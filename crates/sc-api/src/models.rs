use std::{collections::HashMap, sync::Arc, time::Duration};

use serde::{Deserialize, Deserializer};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize)]
pub struct Page<T> {
    pub collection: Vec<T>,
    /// Full URL of the next page, without `client_id`.
    #[serde(default)]
    pub next_href: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub body: String,
    pub created_at: String,
    /// Milliseconds into the track.
    #[serde(default, deserialize_with = "count")]
    pub timestamp: Option<u64>,
    pub user: User,
}

/// What only the web page of a track tells.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    /// Whether the site marks it as HD.
    pub hd: bool,
    /// Who played it the most, and who did in its first days.
    pub top_fans: Vec<Fan>,
    pub first_fans: Vec<Fan>,
    /// Likes of comments, by comment id.
    pub comment_likes: HashMap<u64, u64>,
}

#[derive(Clone, Debug)]
pub struct Fan {
    pub user: User,
    pub plays: u64,
}

impl Extras {
    /// The page carries its data as pieces of one long text inside scripts.
    pub(crate) fn parse(html: &str) -> Self {
        let pieces = html.split("self.__next_f.push([1,").skip(1);
        let data: String = pieces
            .filter_map(|piece| serde_json::from_str::<String>(&piece[..piece.find("])</script>")?]).ok())
            .collect();
        let value_at = |at: usize| serde_json::Deserializer::from_str(&data[at..]).into_iter::<Value>().next()?.ok();
        let fans = data.find("\"topFans\":").and_then(|at| value_at(at + "\"topFans\":".len())).unwrap_or_default();
        let list = |tab: &str| {
            let fans = fans[tab]["fans"].as_array();
            fans.into_iter().flatten().filter_map(Fan::parse).collect()
        };
        let comments = data.match_indices(r#"{"__typename":"TrackCommentItem""#).filter_map(|(at, _)| {
            let comment = value_at(at)?;
            let id = comment["urn"].as_str()?.rsplit(':').next()?.parse().ok()?;
            let reactions = comment["reactions"]["reactionCounts"].as_array()?;
            Some((id, reactions.iter().filter_map(|r| r["count"].as_u64()).sum()))
        });
        Self {
            // The shape of the badge.
            hd: html.contains(r#"viewBox="0 0 26 16""#),
            top_fans: list("allTime"),
            first_fans: list("firstPeriod"),
            comment_likes: comments.collect(),
        }
    }
}

impl Fan {
    fn parse(value: &Value) -> Option<Self> {
        let fan = &value["fan"];
        let user = serde_json::json!({
            "id": fan["urn"].as_str()?.rsplit(':').next()?.parse::<u64>().ok()?,
            "username": fan["username"],
            "permalink_url": fan["permalinkUrl"],
            "avatar_url": fan["avatarUrl"],
            "verified": fan["verified"],
        });
        Some(Self { user: User::deserialize(user).ok()?, plays: value["totalPlays"].as_u64()? })
    }
}

/// Anything that can appear in a list.
#[derive(Clone, Debug)]
pub enum Item {
    Track(Arc<Track>),
    Playlist(Arc<Playlist>),
    User(Arc<User>),
}

impl Item {
    /// Likes, feed posts and history entries wrap the real item; that one is returned.
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        // What was played recently: the wrapper names the kind of what it holds.
        let kind = value["kind"].as_str().filter(|_| value["context_urn"].is_null());
        let parsed = match kind {
            Some("track") => Track::deserialize(value).map(|t| Self::Track(t.into())),
            Some("playlist" | "system-playlist") => {
                Playlist::deserialize(value).map(|p| Self::Playlist(p.into()))
            }
            // A post in a stream: who shared it and when, around the item.
            _ if value["type"].is_string()
                && value["created_at"].is_string()
                && ["track", "playlist", "system_playlist"].iter().any(|k| value[k].is_object()) =>
            {
                let post = Post::deserialize(value).ok().map(Arc::new);
                let inner = ["track", "playlist", "system_playlist"].iter().find_map(|k| value.get(k).filter(|v| v.is_object()));
                return match Self::parse(inner?)? {
                    Self::Track(t) => Some(Self::Track(Arc::new(Track { post, ..(*t).clone() }))),
                    Self::Playlist(p) => Some(Self::Playlist(Arc::new(Playlist { post, ..(*p).clone() }))),
                    user => Some(user),
                };
            }
            Some("user") => User::deserialize(value).map(|u| Self::User(u.into())),
            _ => {
                let inner = ["track", "playlist", "system_playlist", "user"];
                return inner
                    .iter()
                    .filter_map(|k| value.get(k))
                    .find(|v| v.is_object())
                    .and_then(Self::parse);
            }
        };
        parsed.inspect_err(|e| tracing::debug!("skipping an item: {e}")).ok()
    }

    /// Identifies the item across kinds.
    pub fn key(&self) -> String {
        match self {
            Self::Track(t) => format!("track:{}", t.id),
            Self::Playlist(p) => format!("playlist:{}", p.id),
            Self::User(u) => format!("user:{}", u.id),
        }
    }

    pub fn track(&self) -> Option<&Arc<Track>> {
        match self {
            Self::Track(track) => Some(track),
            _ => None,
        }
    }
}

/// How an item got into a stream.
#[derive(Clone, Debug, Deserialize)]
pub struct Post {
    /// `track`, `track-repost`, `playlist` or `playlist-repost`.
    #[serde(rename = "type")]
    pub kind: String,
    pub created_at: String,
    /// Who posted or reposted it.
    pub user: User,
    /// What the reposter wrote above it.
    #[serde(default)]
    pub caption: Option<String>,
}

impl Post {
    /// Whether it is in the library because the user liked it.
    pub fn is_like(&self) -> bool {
        self.kind.ends_with("-like")
    }

    pub fn is_repost(&self) -> bool {
        self.kind.ends_with("-repost")
    }
}

/// A titled row of the home page.
#[derive(Clone, Debug)]
pub struct Shelf {
    pub title: String,
    /// The line below the title, which few shelves have.
    pub description: Option<String>,
    pub items: Vec<Item>,
}

/// A typed search completion.
#[derive(Clone, Debug, Deserialize)]
pub struct Suggestion {
    pub query: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct User {
    pub id: u64,
    pub username: String,
    pub permalink_url: String,
    pub avatar_url: Option<String>,
    #[serde(default, deserialize_with = "count")]
    pub followers_count: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub followings_count: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub track_count: Option<u64>,
    pub city: Option<String>,
    full_name: Option<String>,
    pub description: Option<String>,
    #[serde(default, deserialize_with = "count")]
    pub likes_count: Option<u64>,
    #[serde(default)]
    pub verified: bool,
    visuals: Option<Value>,
}

impl User {
    /// The picture behind the profile header.
    pub fn banner(&self) -> Option<String> {
        let url = self.visuals.as_ref()?["visuals"][0]["visual_url"].as_str()?;
        Some(url.replace("-original.", "-t1240x260."))
    }

    /// The line below the name in search results: where they are from, or their full name.
    pub fn about(&self) -> Option<&str> {
        [&self.city, &self.full_name].into_iter().flatten().map(|s| s.trim()).find(|s| !s.is_empty())
    }

    pub fn avatar(&self, size: u32) -> Option<String> {
        self.avatar_url.as_ref().map(|url| sized(url, size))
    }

    /// The name in `soundcloud.com/<name>`.
    pub fn profile(&self) -> &str {
        self.permalink_url.rsplit('/').next().unwrap_or_default()
    }
}

/// Without its tracks; see [`Client::playlist_tracks`](crate::Client::playlist_tracks).
#[derive(Clone, Debug, Deserialize)]
pub struct Playlist {
    /// A number, or a URN for the generated ones (mixes, stations, charts).
    #[serde(deserialize_with = "id")]
    pub id: String,
    title: String,
    /// Mixes have one: "Related tracks: x" is just "x" in lists.
    short_title: Option<String>,
    made_for: Option<Value>,
    pub permalink_url: String,
    pub user: Option<User>,
    #[serde(default, deserialize_with = "count")]
    pub likes_count: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub reposts_count: Option<u64>,
    last_modified: Option<String>,
    artwork_url: Option<String>,
    calculated_artwork_url: Option<String>,
    short_description: Option<String>,
    #[serde(default)]
    pub track_count: u32,
    #[serde(default)]
    pub is_album: bool,
    release_date: Option<String>,
    pub genre: Option<String>,
    created_at: Option<String>,
    display_date: Option<String>,
    /// The first few tracks, if SoundCloud sent any along.
    #[serde(default, rename = "tracks", deserialize_with = "complete_tracks")]
    pub preview: Vec<Arc<Track>>,
    #[serde(skip)]
    pub post: Option<Arc<Post>>,
}

impl Playlist {
    pub fn title(&self) -> &str {
        self.short_title.as_deref().filter(|t| !t.is_empty()).unwrap_or(&self.title)
    }

    /// When it was made, for lists that show a date.
    pub fn made_at(&self) -> Option<&str> {
        self.display_date.as_deref().or(self.created_at.as_deref())
    }

    pub fn updated_at(&self) -> Option<&str> {
        self.last_modified.as_deref()
    }

    /// "Made for you", or who made it; an album adds its year, as in `kurai · 2025`.
    pub fn subtitle(&self) -> String {
        let description = self.short_description.as_deref().filter(|d| !d.is_empty());
        let made_for = self.made_for.as_ref().and_then(|u| u["username"].as_str());
        if let (None, Some(name)) = (description, made_for) {
            return format!("Przygotowano dla: {name}");
        }
        let name = description.or(self.user.as_ref().map(|u| u.username.as_str())).unwrap_or_default();
        let date = self.release_date.as_deref();
        match date.and_then(|d| d.get(..4)).filter(|_| self.is_album && description.is_none()) {
            Some(year) => format!("{name} · {year}"),
            None => name.to_owned(),
        }
    }

    pub fn artwork(&self, size: u32) -> Option<String> {
        let own = self.artwork_url.as_deref().or(self.calculated_artwork_url.as_deref());
        // Playlists without a cover show the one of their first track.
        own.map(|url| sized(url, size)).or_else(|| self.preview.first()?.artwork(size))
    }

    pub(crate) fn set_artwork(&mut self, url: Option<String>) {
        self.calculated_artwork_url = url;
    }
}

/// Most tracks of a playlist come as bare ids; those are left out.
fn complete_tracks<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Arc<Track>>, D::Error> {
    let tracks = Vec::<Value>::deserialize(deserializer)?;
    Ok(tracks.iter().filter_map(|t| Track::deserialize(t).ok()).map(Arc::new).collect())
}

/// SoundCloud sends -1 for numbers it hides or lacks.
fn count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    Ok(Option::<i64>::deserialize(deserializer)?.and_then(|n| u64::try_from(n).ok()))
}

fn id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(id) => id,
        other => other.to_string(),
    })
}

#[derive(Clone, Debug, Deserialize)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub permalink_url: String,
    pub user: User,
    /// Milliseconds that can be played; `full_duration` is longer for previews.
    pub duration: u64,
    pub artwork_url: Option<String>,
    pub waveform_url: Option<String>,
    #[serde(default, deserialize_with = "count")]
    pub playback_count: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub likes_count: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub reposts_count: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub comment_count: Option<u64>,
    pub created_at: Option<String>,
    pub genre: Option<String>,
    pub policy: Option<String>,
    pub track_authorization: Option<String>,
    #[serde(default)]
    pub media: Media,
    pub purchase_url: Option<String>,
    pub purchase_title: Option<String>,
    publisher_metadata: Option<Value>,
    /// Set when the track came from a stream.
    #[serde(skip)]
    pub post: Option<Arc<Post>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Media {
    #[serde(default)]
    pub transcodings: Vec<Transcoding>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Transcoding {
    pub url: String,
    pub preset: String,
    #[serde(default)]
    pub snipped: bool,
    pub format: Format,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Format {
    pub protocol: String,
    pub mime_type: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playability {
    Full,
    /// Only a 30 second snippet is available.
    Preview,
    /// Every stream is DRM-protected; only the website can play it.
    Protected,
    Blocked,
}

impl Track {
    /// The name the site shows: the one set by the label, else the uploader's.
    pub fn artist(&self) -> &str {
        let label = self.publisher_metadata.as_ref().and_then(|m| m["artist"].as_str());
        label.map(str::trim).filter(|a| !a.is_empty()).unwrap_or(&self.user.username)
    }

    /// When it was posted, or reposted if it came from a stream.
    pub fn posted_at(&self) -> Option<&str> {
        self.post.as_ref().map(|p| p.created_at.as_str()).or(self.created_at.as_deref())
    }

    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.duration)
    }

    pub fn playability(&self) -> Playability {
        match self.stream() {
            _ if self.policy.as_deref() == Some("BLOCK") => Playability::Blocked,
            Some(stream) if stream.snipped => Playability::Preview,
            Some(_) => Playability::Full,
            None if self.media.transcodings.is_empty() => Playability::Blocked,
            None => Playability::Protected,
        }
    }

    pub fn is_playable(&self) -> bool {
        matches!(self.playability(), Playability::Full | Playability::Preview)
    }

    /// The best unencrypted AAC stream.
    pub fn stream(&self) -> Option<&Transcoding> {
        self.media
            .transcodings
            .iter()
            .filter(|t| t.format.protocol == "hls" && t.format.mime_type.starts_with("audio/mp4"))
            .max_by_key(|t| bitrate(&t.preset))
    }

    /// Artwork (or the artist's avatar) as a square of roughly `size` pixels.
    pub fn artwork(&self, size: u32) -> Option<String> {
        self.artwork_url.as_ref().or(self.user.avatar_url.as_ref()).map(|url| sized(url, size))
    }
}

fn sized(url: &str, size: u32) -> String {
    let variant = match size {
        0..=100 => "large",
        101..=300 => "t300x300",
        _ => "t500x500",
    };
    url.replace("-large.", &format!("-{variant}."))
}

/// `aac_160k` -> 160
fn bitrate(preset: &str) -> u32 {
    preset.rsplit('_').next().and_then(|s| s.trim_end_matches('k').parse().ok()).unwrap_or(0)
}

#[derive(Clone, Debug, Deserialize)]
pub struct Waveform {
    pub height: u32,
    pub samples: Vec<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(transcodings: &[(&str, &str)], policy: &str) -> Track {
        let transcodings: Vec<_> = transcodings
            .iter()
            .map(|(preset, protocol)| {
                serde_json::json!({
                    "url": preset, "preset": preset,
                    "format": { "protocol": protocol, "mime_type": "audio/mp4; codecs=\"mp4a.40.2\"" },
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": 1, "title": "t", "permalink_url": "", "duration": 1000, "policy": policy,
            "user": { "id": 1, "username": "u", "permalink_url": "" },
            "media": { "transcodings": transcodings },
        }))
        .unwrap()
    }

    #[test]
    fn picks_best_unencrypted_stream() {
        let t = track(&[("aac_96k", "hls"), ("aac_160k", "hls"), ("aac_256k", "ctr-encrypted-hls")], "ALLOW");
        assert_eq!(t.stream().unwrap().preset, "aac_160k");
        assert_eq!(t.playability(), Playability::Full);
    }

    #[test]
    fn encrypted_only_is_protected() {
        let t = track(&[("aac_160k", "cbc-encrypted-hls")], "ALLOW");
        assert_eq!(t.playability(), Playability::Protected);
        assert!(!t.is_playable());
    }

    #[test]
    fn unwraps_items() {
        let user = serde_json::json!({ "kind": "user", "id": 1, "username": "u", "permalink_url": "" });
        let mix = serde_json::json!({
            "kind": "system-playlist", "id": "soundcloud:mix:1", "title": "m", "permalink_url": "",
        });
        let follow = serde_json::json!({ "type": "follow", "track": null, "user": user });
        assert!(matches!(Item::parse(&follow), Some(Item::User(_))));
        let saved = serde_json::json!({ "system_playlist": mix });
        assert!(matches!(Item::parse(&saved), Some(Item::Playlist(p)) if p.id == "soundcloud:mix:1"));
        assert!(Item::parse(&serde_json::json!({ "kind": "advert" })).is_none());
        let track = serde_json::json!({
            "kind": "track", "id": 7, "title": "t", "permalink_url": "", "duration": 1,
            "user": { "id": 2, "username": "uploader", "permalink_url": "" },
            "publisher_metadata": { "artist": "label artist" },
        });
        let repost = serde_json::json!({
            "type": "track-repost", "created_at": "2026-12-01T18:53:36Z", "user": user, "track": track,
        });
        let Some(Item::Track(t)) = Item::parse(&repost) else { panic!("not a track") };
        assert!(t.post.as_ref().is_some_and(|p| p.is_repost() && p.user.id == 1));
        assert_eq!(t.posted_at(), Some("2026-12-01T18:53:36Z"));
        assert_eq!(t.artist(), "label artist");
    }

    #[test]
    fn reads_the_page_of_a_track() {
        let fan = r#"{"fan":{"username":"f","avatarUrl":null,"verified":false,"permalinkUrl":"","urn":"soundcloud:users:5"},"totalPlays":9}"#;
        let comment = r#"{"__typename":"TrackCommentItem","urn":"soundcloud:comments:7","reactions":{"reactionCounts":[{"count":2}]}}"#;
        let data = format!(r#"12:{{"topFans":{{"allTime":{{"fans":[{fan}]}}}}}} 13:[{comment}]"#);
        let (one, two) = data.split_at(60);
        let script = |text| format!("<script>self.__next_f.push([1,{}])</script>", serde_json::json!(text));
        let extras = Extras::parse(&(script(one) + &script(two)));
        assert_eq!((extras.top_fans[0].user.id, extras.top_fans[0].plays), (5, 9));
        assert_eq!(extras.comment_likes[&7], 2);
        assert!(!extras.hd && extras.first_fans.is_empty());
    }

    #[test]
    fn blocked_by_policy() {
        assert_eq!(track(&[("aac_160k", "hls")], "BLOCK").playability(), Playability::Blocked);
    }
}
