use std::{collections::HashMap, sync::RwLock, time::Duration};

use futures_util::future::{join_all, try_join_all};
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url, header::{AUTHORIZATION, COOKIE}};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::webview::{Helper, Launch};
use crate::{Comment, Extras, Item, Page, Playlist, Shelf, Suggestion, Track, User, Waveform};

const SITE: &str = "https://soundcloud.com/discover";
/// Mixes have their names translated.
const LOCALE: &str = "pl";
const API: &str = "https://api-v2.soundcloud.com";
const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("not signed in, or the session has expired")]
    Unauthorized,
    #[error("SoundCloud answered {0}")]
    Status(StatusCode),
    #[error("unexpected response: {0}")]
    Json(#[from] serde_json::Error),
    #[error("could not find a client_id on soundcloud.com")]
    NoClientId,
    #[error("this track has no stream the app can play")]
    NotPlayable,
    #[error("invalid URL")]
    Url,
}

pub type Result<T> = std::result::Result<T, Error>;

/// What a search looks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchKind {
    All,
    Tracks,
    People,
    Albums,
    Playlists,
}

/// Lists the API can page through. The ones without a user id need a token.
#[derive(Clone, Debug, PartialEq)]
pub enum Listing {
    Search(SearchKind, String),
    Related(u64),
    Likes(u64),
    Playlists(u64),
    Albums(u64),
    /// Playlists the signed-in user made or liked.
    MyPlaylists,
    /// Albums the signed-in user made or liked.
    MyAlbums,
    /// Playlists and artists the signed-in user listened to last.
    Contexts,
    /// Playlists a track is in.
    In(u64),
    /// Who liked a track.
    Likers(u64),
    /// Who liked and who reposted a playlist.
    PlaylistLikers(String),
    PlaylistReposters(String),
    Followings(u64),
    Tracks(u64),
    TopTracks(u64),
    Reposts(u64),
    /// Everything a user posted.
    Posts(u64),
    /// Posts of followed users.
    Feed,
    History,
    Stations,
    /// Followed artists with something new, as round shortcuts.
    Shortcuts,
    /// Artists the site suggests following.
    WhoToFollow,
}

impl Listing {
    fn path(&self) -> String {
        match self {
            Self::Search(kind, _) => match kind {
                SearchKind::All => "search",
                SearchKind::Tracks => "search/tracks",
                SearchKind::People => "search/users",
                SearchKind::Albums => "search/albums",
                SearchKind::Playlists => "search/playlists_without_albums",
            }
            .into(),
            Self::MyPlaylists | Self::MyAlbums => "me/library/all".into(),
            Self::Contexts => "me/play-history/contexts".into(),
            Self::In(track) => format!("tracks/{track}/playlists_without_albums"),
            Self::Likers(track) => format!("tracks/{track}/likers"),
            Self::PlaylistLikers(id) => format!("playlists/{id}/likers"),
            Self::PlaylistReposters(id) => format!("playlists/{id}/reposters"),
            Self::Related(track) => format!("tracks/{track}/related"),
            Self::Likes(user) => format!("users/{user}/likes"),
            Self::Playlists(user) => format!("users/{user}/playlists_without_albums"),
            Self::Albums(user) => format!("users/{user}/albums"),
            Self::Followings(user) => format!("users/{user}/followings"),
            Self::Tracks(user) => format!("users/{user}/tracks"),
            Self::TopTracks(user) => format!("users/{user}/toptracks"),
            Self::Reposts(user) => format!("stream/users/{user}/reposts"),
            Self::Posts(user) => format!("stream/users/{user}"),
            Self::Feed => "stream".into(),
            Self::History => "me/play-history/tracks".into(),
            Self::Stations => "me/library/stations".into(),
            Self::Shortcuts => "me/artist-shortcuts".into(),
            Self::WhoToFollow => "me/suggested/users/who_to_follow".into(),
        }
    }
}

impl Listing {
    /// Whether an item belongs here; some lists share one address.
    pub fn includes(&self, item: &Item) -> bool {
        let album = matches!(item, Item::Playlist(p) if p.is_album);
        match self {
            Self::MyPlaylists => !album,
            Self::MyAlbums => album,
            _ => true,
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    client_id: Mutex<Option<String>>,
    token: RwLock<Option<String>>,
    /// Covers of playlists that came without one, by id.
    covers: RwLock<HashMap<String, Option<String>>>,
    /// Writes go through a web page when this is set, see [`crate::webview`].
    launch: RwLock<Option<Launch>>,
    helper: std::sync::Mutex<Option<Helper>>,
}

impl Client {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { http, client_id: Mutex::new(None), token: RwLock::new(None), covers: Default::default(), launch: Default::default(), helper: Default::default() })
    }

    /// The shared HTTP client, for media downloads.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Makes likes, reposts and follows go through a helper that runs them inside a real web page.
    pub fn set_webview(&self, launch: Launch) {
        *self.launch.write().unwrap() = Some(launch);
    }

    /// The `oauth_token` of a signed-in website session.
    pub fn set_token(&self, token: Option<String>) {
        *self.token.write().unwrap() = token;
    }

    pub async fn me(&self) -> Result<User> {
        self.get(&format!("{API}/me"), &[]).await
    }

    /// Ids of everything the signed-in user liked.
    pub async fn liked_ids(&self) -> Result<Vec<u64>> {
        self.ids("me/track_likes/ids").await
    }

    /// Ids of everyone `user_id` follows. Needs a token.
    pub async fn following_ids(&self, user_id: u64) -> Result<Vec<u64>> {
        self.ids(&format!("users/{user_id}/followings/ids")).await
    }

    async fn ids(&self, path: &str) -> Result<Vec<u64>> {
        // Above 200, `me/track_reposts/ids` answers with an empty list.
        let mut page: Page<u64> = self.get(&format!("{API}/{path}"), &[("limit", "200")]).await?;
        let mut ids = page.collection;
        while let Some(next) = page.next_href {
            page = self.get(&next, &[]).await?;
            ids.append(&mut page.collection);
        }
        Ok(ids)
    }

    pub async fn set_liked(&self, user_id: u64, track_id: u64, liked: bool) -> Result<()> {
        let method = if liked { Method::PUT } else { Method::DELETE };
        let url = format!("{API}/users/{user_id}/track_likes/{track_id}");
        self.write(method, &url).await
    }

    pub async fn reposted_ids(&self) -> Result<Vec<u64>> {
        self.ids("me/track_reposts/ids").await
    }

    pub async fn liked_playlist_ids(&self) -> Result<Vec<u64>> {
        self.ids("me/playlist_likes/ids").await
    }

    pub async fn set_playlist_liked(&self, user_id: u64, playlist_id: u64, liked: bool) -> Result<()> {
        let method = if liked { Method::PUT } else { Method::DELETE };
        let url = format!("{API}/users/{user_id}/playlist_likes/{playlist_id}");
        self.write(method, &url).await
    }

    pub async fn reposted_playlist_ids(&self) -> Result<Vec<u64>> {
        self.ids("me/playlist_reposts/ids").await
    }

    pub async fn set_playlist_reposted(&self, playlist_id: u64, reposted: bool) -> Result<()> {
        let method = if reposted { Method::PUT } else { Method::DELETE };
        self.write(method, &format!("{API}/me/playlist_reposts/{playlist_id}")).await
    }

    /// Forgets everything that was played.
    pub async fn clear_history(&self) -> Result<()> {
        self.write(Method::DELETE, &format!("{API}/me/play-history")).await
    }

    pub async fn set_reposted(&self, track_id: u64, reposted: bool) -> Result<()> {
        let method = if reposted { Method::PUT } else { Method::DELETE };
        self.write(method, &format!("{API}/me/track_reposts/{track_id}")).await
    }

    pub async fn set_following(&self, user_id: u64, following: bool) -> Result<()> {
        let method = if following { Method::POST } else { Method::DELETE };
        self.write(method, &format!("{API}/me/followings/{user_id}")).await
    }

    pub async fn list(&self, listing: &Listing) -> Result<Page<Item>> {
        let query = match listing {
            Listing::Search(_, query) => query.as_str(),
            _ => "",
        };
        let url = format!("{API}/{}", listing.path());
        let mut page = items(self.get(&url, &[("limit", "50"), ("q", query), ("app_locale", LOCALE)]).await?);
        self.fill_covers(&mut page.collection).await;
        Ok(page)
    }

    /// How many items a search finds.
    pub async fn total(&self, listing: &Listing) -> Result<u64> {
        #[derive(Deserialize)]
        struct Total {
            total_results: u64,
        }
        let Listing::Search(_, query) = listing else { return Ok(0) };
        let url = format!("{API}/{}", listing.path());
        Ok(self.get::<Total>(&url, &[("limit", "1"), ("q", query)]).await?.total_results)
    }

    /// The page behind [`Page::next_href`].
    pub async fn more(&self, next_href: &str) -> Result<Page<Item>> {
        let mut page = items(self.get(next_href, &[("app_locale", LOCALE)]).await?);
        self.fill_covers(&mut page.collection).await;
        Ok(page)
    }

    /// Some lists leave out the tracks, and with them the cover of a playlist without its own.
    async fn fill_covers(&self, items: &mut [Item]) {
        let bare = items.iter_mut().filter_map(|item| match item {
            Item::Playlist(p) if p.track_count > 0 && p.artwork(100).is_none() => Some(p),
            _ => None,
        });
        join_all(bare.map(|playlist| async move {
            let known = self.covers.read().unwrap().get(&playlist.id).cloned();
            let cover = match known {
                Some(cover) => cover,
                None => {
                    let Ok(full) = self.playlist(&playlist.id).await else { return };
                    let cover = full.artwork(100);
                    self.covers.write().unwrap().insert(playlist.id.clone(), cover.clone());
                    cover
                }
            };
            std::sync::Arc::make_mut(playlist).set_artwork(cover);
        }))
        .await;
    }

    /// The home page, personal if there is a token.
    pub async fn home(&self, locale: &str) -> Result<Vec<Shelf>> {
        #[derive(Deserialize)]
        struct Selection {
            #[serde(default)]
            title: String,
            description: Option<String>,
            items: Option<Page<Value>>,
        }
        let url = format!("{API}/mixed-selections");
        let page: Page<Selection> = self.get(&url, &[("limit", "10"), ("app_locale", locale)]).await?;
        let shelves = page.collection.into_iter().filter_map(|s| {
            let mut items = items(s.items?).collection;
            // Recently played repeats whatever was played several times.
            let mut seen = std::collections::HashSet::new();
            items.retain(|item| seen.insert(item.key()));
            let description = s.description.filter(|d| !d.is_empty());
            Some(Shelf { title: s.title, description, items })
        });
        let mut shelves: Vec<_> = shelves.filter(|s| !s.items.is_empty()).collect();
        join_all(shelves.iter_mut().map(|s| self.fill_covers(&mut s.items))).await;
        Ok(shelves)
    }

    pub async fn suggestions(&self, query: &str) -> Result<Vec<Suggestion>> {
        let url = format!("{API}/search/queries");
        Ok(self.get::<Page<_>>(&url, &[("q", query), ("limit", "8")]).await?.collection)
    }

    /// With its first tracks, which lists leave out.
    pub async fn playlist(&self, playlist_id: &str) -> Result<Playlist> {
        let kind = if playlist_id.contains(':') { "system-playlists" } else { "playlists" };
        let query = [("representation", "full"), ("app_locale", LOCALE)];
        self.get(&format!("{API}/{kind}/{playlist_id}"), &query).await
    }

    pub async fn playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>> {
        #[derive(Deserialize)]
        struct Full {
            tracks: Vec<Stub>,
        }
        // Only the first few tracks come complete, so fetch them all by id.
        #[derive(Deserialize)]
        struct Stub {
            id: u64,
        }
        let kind = if playlist_id.contains(':') { "system-playlists" } else { "playlists" };
        let url = format!("{API}/{kind}/{playlist_id}");
        let full: Full = self.get(&url, &[("representation", "full")]).await?;
        self.tracks(&full.tracks.iter().map(|s| s.id).collect::<Vec<_>>()).await
    }

    /// Tracks by id, in the order asked for. Ones that are gone are left out.
    pub async fn tracks(&self, ids: &[u64]) -> Result<Vec<Track>> {
        let batches = ids.chunks(50).map(|ids| async move {
            let ids: Vec<_> = ids.iter().map(u64::to_string).collect();
            let url = format!("{API}/tracks");
            self.get::<Vec<Track>>(&url, &[("ids", &ids.join(","))]).await
        });
        let batches = try_join_all(batches).await?;
        // The answers are in no particular order.
        let mut found: HashMap<_, _> = batches.into_iter().flatten().map(|t| (t.id, t)).collect();
        Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
    }

    /// Adds a track to the signed-in user's listening history.
    pub async fn add_to_history(&self, track_id: u64) -> Result<()> {
        let json = serde_json::json!({ "track_urn": format!("soundcloud:tracks:{track_id}") });
        self.send_with(Method::POST, &format!("{API}/me/play-history"), &[], Some(&json)).await.map(drop)
    }

    /// Lists only carry part of a user; this has everything.
    pub async fn user_details(&self, user_id: u64) -> Result<User> {
        self.get(&format!("{API}/users/{user_id}"), &[]).await
    }

    /// Newest first.
    pub async fn comments(&self, track_id: u64) -> Result<Vec<Comment>> {
        let url = format!("{API}/tracks/{track_id}/comments");
        let query = [("threaded", "1"), ("sort", "newest"), ("limit", "200")];
        Ok(self.get::<Page<Comment>>(&url, &query).await?.collection)
    }

    /// What the API leaves out, read from the page the site shows for a track.
    pub async fn extras(&self, track: &Track) -> Result<Extras> {
        let path = track.permalink_url.strip_prefix("https://soundcloud.com/").ok_or(Error::Url)?;
        let mut request = self.http.get(format!("https://soundcloud.com/n/{path}?v2_layout=true"));
        if let Some(token) = &*self.token.read().unwrap() {
            request = request.header(COOKIE, format!("oauth_token={token}"));
        }
        let html = request.send().await?.error_for_status()?.text().await?;
        Ok(Extras::parse(&html))
    }

    /// `timestamp` is where in the track the comment is pinned, in milliseconds.
    pub async fn post_comment(&self, track_id: u64, body: &str, timestamp: u64) -> Result<Comment> {
        // The API wants these in the URL, not in a JSON body.
        let url = Url::parse_with_params(
            &format!("{API}/tracks/{track_id}/comments"),
            [("body", body), ("timestamp", &timestamp.to_string())],
        )
        .map_err(|_| Error::Url)?;
        Ok(serde_json::from_slice(&self.write_with(Method::POST, url.as_str(), None).await?)?)
    }

    /// Only the author's own comments can be deleted.
    pub async fn delete_comment(&self, comment_id: u64) -> Result<()> {
        self.write(Method::DELETE, &format!("{API}/comments/{comment_id}")).await
    }

    /// Likes or unlikes a comment. Only the site's GraphQL endpoint knows how.
    pub async fn set_comment_liked(&self, track_id: u64, comment_id: u64, liked: bool) -> Result<()> {
        let (name, hash, query) = if liked {
            (
                "LikeTrackComment",
                "3856fdefcb34f1993243c5f44fdcff45cd5d8c8e33ddcf99aa54a7621de5994d",
                "mutation LikeTrackComment($commentUrn: String!, $trackUrn: String!, $secretToken: String) { __typename upsertInteraction(input: {targetUrn: $commentUrn, parentUrn: $trackUrn, interactionTypeUrn: \"sc:interactiontype:reaction\", interactionTypeValueUrn: \"sc:interactiontypevalue:like\", secretToken: $secretToken}) { __typename } }",
            )
        } else {
            (
                "UnlikeTrackComment",
                "a33a2c214acdb32f130e4104c387ea42882bdf1774c3c50364e29c01d1c42f6b",
                "mutation UnlikeTrackComment($commentUrn: String!, $trackUrn: String!, $secretToken: String) { __typename removeInteraction(input: {targetUrn: $commentUrn, parentUrn: $trackUrn, interactionTypeUrn: \"sc:interactiontype:reaction\", interactionTypeValueUrn: \"sc:interactiontypevalue:like\", secretToken: $secretToken}) }",
            )
        };
        let body = serde_json::json!({
            "operationName": name,
            "query": query,
            "variables": {
                "commentUrn": format!("soundcloud:comments:{comment_id}"),
                "trackUrn": format!("soundcloud:tracks:{track_id}"),
                "secretToken": null,
            },
            "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}},
        });
        let answer = self.write_with(Method::POST, "https://graph.soundcloud.com/graphql", Some(&body)).await?;
        let answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
        if answer.get("errors").is_some_and(|e| !e.is_null()) {
            tracing::warn!("liking a comment: {answer}");
            return Err(Error::Status(StatusCode::BAD_REQUEST));
        }
        Ok(())
    }

    /// The user, track or playlist behind a soundcloud.com link.
    pub async fn resolve(&self, url: &str) -> Result<Item> {
        let value: Value = self.get(&format!("{API}/resolve"), &[("url", url)]).await?;
        Item::parse(&value).ok_or(Error::Url)
    }

    /// Looks a user up by profile name, as in `soundcloud.com/<name>`.
    pub async fn user(&self, name: &str) -> Result<User> {
        let mut url = Url::parse("https://soundcloud.com").map_err(|_| Error::Url)?;
        url.path_segments_mut().map_err(|()| Error::Url)?.push(name);
        self.get(&format!("{API}/resolve"), &[("url", url.as_str())]).await
    }

    /// Signed playlist URL. It expires, so ask for it right before playing.
    pub async fn playlist_url(&self, track: &Track) -> Result<String> {
        #[derive(Deserialize)]
        struct Stream {
            url: String,
        }
        let stream = track.stream().ok_or(Error::NotPlayable)?;
        let auth = track.track_authorization.as_deref().unwrap_or_default();
        let stream: Stream = self.get(&stream.url, &[("track_authorization", auth)]).await?;
        Ok(stream.url)
    }

    pub async fn waveform(&self, url: &str) -> Result<Waveform> {
        let res = self.http.get(url).send().await?.error_for_status()?;
        Ok(serde_json::from_slice(&res.bytes().await?)?)
    }

    async fn get<T: DeserializeOwned>(&self, url: &str, query: &[(&str, &str)]) -> Result<T> {
        let res = self.send(Method::GET, url, query).await?;
        Ok(serde_json::from_slice(&res.bytes().await?)?)
    }

    /// A change on the account. The bot protection only lets these through from a browser, so
    /// they run in the helper if there is one.
    async fn write(&self, method: Method, url: &str) -> Result<()> {
        self.write_with(method, url, None).await.map(drop)
    }

    /// Like [`Self::write`], with a JSON body, and gives back what the API answered.
    async fn write_with(&self, method: Method, url: &str, json: Option<&Value>) -> Result<Vec<u8>> {
        let Some(launch) = self.launch.read().unwrap().clone() else {
            let res = self.send_with(method, url, &[], json).await?;
            return Ok(res.bytes().await?.to_vec());
        };
        let json = json.map(Value::to_string);
        let token = self.token.read().unwrap().clone().ok_or(Error::Unauthorized)?;
        let client_id = self.client_id(None).await?;
        let mut url = Url::parse(url).map_err(|_| Error::Url)?;
        if url.host_str() == Some("api-v2.soundcloud.com") {
            url.query_pairs_mut().append_pair("client_id", &client_id);
        }
        let url = url.to_string();
        let (status, answer) = tokio::task::block_in_place(|| -> std::io::Result<(u16, String)> {
            let mut slot = self.helper.lock().unwrap();
            if slot.as_ref().is_none_or(|h| h.token() != token) {
                *slot = Some(Helper::start(&launch, &token)?);
            }
            let result = slot.as_mut().expect("just started").call(method.as_str(), &url, json.as_deref());
            if result.is_err() {
                *slot = None;
            }
            if let Ok((status, body)) = &result {
                tracing::debug!("{method} {url}: {status} {}", body.chars().take(200).collect::<String>());
            }
            result
        })
        .map_err(|e| {
            tracing::warn!("the web view helper: {e}");
            Error::Status(StatusCode::SERVICE_UNAVAILABLE)
        })?;
        match StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY) {
            s if s.is_success() => Ok(answer.into_bytes()),
            StatusCode::UNAUTHORIZED => Err(Error::Unauthorized),
            s => Err(Error::Status(s)),
        }
    }

    async fn send(&self, method: Method, url: &str, query: &[(&str, &str)]) -> Result<Response> {
        self.send_with(method, url, query, None).await
    }

    async fn send_with(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, &str)],
        json: Option<&Value>,
    ) -> Result<Response> {
        let mut client_id = self.client_id(None).await?;
        let mut retried = false;
        loop {
            let request = self.http.request(method.clone(), url).query(query);
            let mut request = request.query(&[("client_id", client_id.as_str())]);
            if let Some(json) = json {
                request = request.json(json);
            }
            let res = self.authorize(request, url).send().await?;
            match res.status() {
                s if s.is_success() => return Ok(res),
                // The site rotates its client_id from time to time.
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if !retried => {
                    retried = true;
                    client_id = self.client_id(Some(&client_id)).await?;
                }
                StatusCode::UNAUTHORIZED => return Err(Error::Unauthorized),
                s => return Err(Error::Status(s)),
            }
        }
    }

    /// URLs also come from responses, so make sure the token only goes to the API.
    fn authorize(&self, request: RequestBuilder, url: &str) -> RequestBuilder {
        match &*self.token.read().unwrap() {
            Some(token) if url.starts_with(&format!("{API}/")) => request.header(AUTHORIZATION, format!("OAuth {token}")),
            _ => request,
        }
    }

    /// Returns the known client_id, fetching a new one if there is none or it is `stale`.
    async fn client_id(&self, stale: Option<&str>) -> Result<String> {
        let mut slot = self.client_id.lock().await;
        if let Some(id) = slot.as_deref()
            && Some(id) != stale
        {
            return Ok(id.to_owned());
        }
        let id = self.discover_client_id().await?;
        tracing::debug!("discovered a client_id");
        *slot = Some(id.clone());
        Ok(id)
    }

    async fn discover_client_id(&self) -> Result<String> {
        let html = self.http.get(SITE).send().await?.error_for_status()?.text().await?;
        if let Some(id) = id_after(&html, r#""hydratable":"apiClient","data":{"id":""#) {
            return Ok(id);
        }
        // Older pages only carry it in one of the last script bundles.
        let scripts: Vec<&str> = html
            .split('"')
            .filter(|s| s.starts_with("https://a-v2.sndcdn.com/assets/") && s.ends_with(".js"))
            .collect();
        for script in scripts.into_iter().rev() {
            let js = self.http.get(script).send().await?.text().await?;
            for marker in ["client_id:\"", "client_id="] {
                if let Some(id) = id_after(&js, marker) {
                    return Ok(id);
                }
            }
        }
        Err(Error::NoClientId)
    }
}

fn items(page: Page<Value>) -> Page<Item> {
    Page { collection: page.collection.iter().filter_map(Item::parse).collect(), next_href: page.next_href }
}

/// The 32 character id that follows `marker`.
fn id_after(text: &str, marker: &str) -> Option<String> {
    text.match_indices(marker).find_map(|(at, _)| {
        let rest = &text[at + marker.len()..];
        let id: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
        (id.len() == 32).then_some(id)
    })
}

#[cfg(test)]
mod tests {
    use super::id_after;

    #[test]
    fn finds_client_id() {
        let id = "a1".repeat(16);
        let js = format!("client_id:\"short\",x,client_id:\"{id}\"");
        assert_eq!(id_after(&js, "client_id:\""), Some(id));
        assert_eq!(id_after("nothing", "client_id:\""), None);
    }
}
