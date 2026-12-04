use std::sync::Arc;

use sc_core::api::{Listing, Playlist, SearchKind, Track, User};

#[derive(Clone, Debug)]
pub enum Route {
    Home,
    Feed,
    /// The signed-in user's own collection.
    Library(Tab),
    User(Arc<User>, Tab),
    Playlist(Arc<Playlist>),
    Track(Arc<Track>),
    Search(SearchKind, String),
    Settings,
}

impl Route {
    pub fn search(query: String) -> Self {
        Self::Search(SearchKind::All, query)
    }

    pub fn user(user: &User) -> Self {
        Self::User(user.clone().into(), Tab::All)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Overview,
    All,
    Popular,
    Reposts,
    Tracks,
    Likes,
    Playlists,
    Albums,
    Stations,
    Following,
    History,
}

impl Tab {
    pub const LIBRARY: [Self; 7] = [
        Self::Overview,
        Self::Likes,
        Self::Playlists,
        Self::Albums,
        Self::Stations,
        Self::Following,
        Self::History,
    ];
    pub const USER: [Self; 6] =
        [Self::All, Self::Popular, Self::Tracks, Self::Albums, Self::Playlists, Self::Reposts];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Przegląd",
            Self::All => "Wszystkie",
            Self::Popular => "Popularne utwory",
            Self::Reposts => "Udostępnienia",
            Self::Tracks => "Utwory",
            Self::Likes => "Polubienia",
            Self::Playlists => "Playlisty",
            Self::Albums => "Albumy",
            Self::Stations => "Stacje",
            Self::Following => "Obserwujesz",
            Self::History => "Historia",
        }
    }

    /// What the signed-in user's library shows, which is more than others see of it.
    pub fn library(self, me: u64) -> Listing {
        match self {
            Self::Playlists => Listing::MyPlaylists,
            Self::Albums => Listing::MyAlbums,
            _ => self.listing(me),
        }
    }

    /// The line above a list in the library.
    pub fn intro(self) -> &'static str {
        match self {
            Self::Likes => "Posłuchaj swoich polubionych utworów:",
            Self::Playlists => "Posłuchaj własnych i polubionych playlist:",
            Self::Albums => "Posłuchaj własnych i polubionych albumów:",
            Self::Stations => "Posłuchaj polubionych stacji:",
            Self::Following => "Posłuchaj zawartości zamieszczonej przez osoby obserwowane:",
            _ => "Posłuchaj odtworzonych utworów:",
        }
    }

    pub fn listing(self, user: u64) -> Listing {
        match self {
            Self::Tracks => Listing::Tracks(user),
            Self::All => Listing::Posts(user),
            Self::Popular => Listing::TopTracks(user),
            Self::Reposts => Listing::Reposts(user),
            Self::Overview | Self::Likes => Listing::Likes(user),
            Self::Playlists => Listing::Playlists(user),
            Self::Albums => Listing::Albums(user),
            Self::Stations => Listing::Stations,
            Self::Following => Listing::Followings(user),
            Self::History => Listing::History,
        }
    }
}

/// Where a soundcloud.com link leads.
#[derive(Debug)]
pub enum Link {
    Page(Route),
    /// A user, track or playlist to look up first; the tab applies to a user.
    Resolve(String, Tab),
}

impl Link {
    /// Understands the site's own paths, like `/feed`, `/you/likes` or `/name/sets`.
    pub fn parse(url: &str) -> Option<Self> {
        let rest = url.trim().trim_start_matches("https://").trim_start_matches("http://");
        let rest = rest.trim_start_matches("www.").trim_start_matches("m.");
        let rest = rest.strip_prefix("soundcloud.com")?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let library = |tab| Some(Self::Page(Route::Library(tab)));
        match parts.as_slice() {
            [] | ["discover"] | ["home"] => Some(Self::Page(Route::Home)),
            ["feed"] | ["stream"] => Some(Self::Page(Route::Feed)),
            ["you"] | ["you", "library"] => library(Tab::Overview),
            ["you", "likes"] => library(Tab::Likes),
            ["you", "sets"] => library(Tab::Playlists),
            ["you", "albums"] => library(Tab::Albums),
            ["you", "stations"] => library(Tab::Stations),
            ["you", "following"] => library(Tab::Following),
            ["you", "history"] => library(Tab::History),
            ["search", kind @ ..] => {
                let kind = match kind.first() {
                    Some(&"sounds") => SearchKind::Tracks,
                    Some(&"people") => SearchKind::People,
                    Some(&"albums") => SearchKind::Albums,
                    Some(&"sets") => SearchKind::Playlists,
                    _ => SearchKind::All,
                };
                let q = query.split('&').find_map(|kv| kv.strip_prefix("q="))?;
                Some(Self::Page(Route::Search(kind, decode(q))))
            }
            [user] => Some(Self::Resolve(format!("https://soundcloud.com/{user}"), Tab::All)),
            [user, tab @ ("popular-tracks" | "tracks" | "albums" | "sets" | "reposts" | "likes" | "following")] => {
                let tab = match *tab {
                    "popular-tracks" => Tab::Popular,
                    "tracks" => Tab::Tracks,
                    "albums" => Tab::Albums,
                    "sets" => Tab::Playlists,
                    "reposts" => Tab::Reposts,
                    "likes" => Tab::Likes,
                    _ => Tab::Following,
                };
                Some(Self::Resolve(format!("https://soundcloud.com/{user}"), tab))
            }
            _ => Some(Self::Resolve(format!("https://soundcloud.com{path}"), Tab::All)),
        }
    }
}

/// `a+b%C5%82` -> `a bł`
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match u8::from_str_radix(&text[i + 1..i + 3], 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_site_links() {
        let page = |url| match Link::parse(url) {
            Some(Link::Page(route)) => format!("{route:?}"),
            other => format!("{other:?}"),
        };
        assert_eq!(page("https://soundcloud.com/feed"), "Feed");
        assert_eq!(page("https://soundcloud.com/you/likes"), "Library(Likes)");
        assert_eq!(page("https://soundcloud.com/search?q=phonk+r%C3%B3%C5%BC"), "Search(All, \"phonk róż\")");
        assert_eq!(page("https://soundcloud.com/noize/sets"), "Some(Resolve(\"https://soundcloud.com/noize\", Playlists))");
        assert_eq!(
            page("soundcloud.com/noize/some-track?in=x"),
            "Some(Resolve(\"https://soundcloud.com/noize/some-track\", All))"
        );
        assert!(Link::parse("https://example.com/feed").is_none());
    }
}
