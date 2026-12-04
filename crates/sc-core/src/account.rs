use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
};

use anyhow::{Context, Result};
use sc_api::{Error, User};

use crate::{Core, login};

/// The signed-in user. Empty when signed out.
#[derive(Clone, Debug, Default)]
pub struct Account {
    pub user: Option<User>,
    /// Track ids.
    pub likes: HashSet<u64>,
    /// Track ids.
    pub reposts: HashSet<u64>,
    /// Playlist ids.
    pub playlist_likes: HashSet<u64>,
    /// Playlist ids.
    pub playlist_reposts: HashSet<u64>,
    /// User ids.
    pub followings: HashSet<u64>,
}

const FILE: &str = "session";

impl Core {
    /// Opens the website's sign-in page and waits until the user is done there.
    pub async fn sign_in_with_browser(&self) -> Result<()> {
        let profile = self.0.dir.join("login");
        let token = tokio::task::spawn_blocking(|| login::token_from_browser(profile)).await??;
        self.sign_in(&token).await
    }

    /// `token` is the `oauth_token` cookie of soundcloud.com.
    pub async fn sign_in(&self, token: &str) -> Result<()> {
        let token = token.trim().trim_matches('"').trim_start_matches("OAuth ");
        self.api().set_token(Some(token.to_owned()));
        if let Err(e) = self.load_account().await {
            self.api().set_token(None);
            return Err(e.into());
        }
        fs::create_dir_all(&self.0.dir)?;
        let path = self.0.dir.join(FILE);
        // Recreated, because the mode only applies to new files.
        let _ = fs::remove_file(&path);
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
        file.write_all(token.as_bytes()).context("saving the session")
    }

    /// Signs in with the saved session, if there is one.
    pub async fn restore_session(&self) -> Result<()> {
        let token = match fs::read_to_string(self.0.dir.join(FILE)) {
            Ok(token) => token,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e).context("reading the session"),
        };
        self.api().set_token(Some(token));
        let result = self.load_account().await;
        // An expired token breaks even public requests. Offline it stays for later.
        if matches!(result, Err(Error::Unauthorized)) {
            self.sign_out();
        }
        Ok(result?)
    }

    pub fn sign_out(&self) {
        self.api().set_token(None);
        self.0.account.send_replace(Account::default());
        let _ = fs::remove_file(self.0.dir.join(FILE));
    }

    /// Reads likes, reposts and follows again, after they were changed elsewhere.
    pub async fn refresh_account(&self) -> Result<()> {
        Ok(self.load_account().await?)
    }

    async fn load_account(&self) -> sc_api::Result<()> {
        let user = self.api().me().await?;
        let api = self.api();
        let (likes, reposts, playlists, playlist_reposts, followings) = tokio::join!(
            api.liked_ids(),
            api.reposted_ids(),
            api.liked_playlist_ids(),
            api.reposted_playlist_ids(),
            api.following_ids(user.id)
        );
        let set = |ids: sc_api::Result<Vec<u64>>| {
            let ids = ids.inspect_err(|e| tracing::warn!("loading the account: {e}"));
            ids.unwrap_or_default().into_iter().collect()
        };
        let account = Account {
            user: Some(user),
            likes: set(likes),
            reposts: set(reposts),
            playlist_likes: set(playlists),
            playlist_reposts: set(playlist_reposts),
            followings: set(followings),
        };
        self.0.account.send_replace(account);
        Ok(())
    }

    pub async fn set_liked(&self, track_id: u64, liked: bool) -> Result<()> {
        let user = self.0.account.borrow().user.as_ref().map(|u| u.id);
        let user = user.ok_or(Error::Unauthorized)?;
        // Shown right away and taken back if SoundCloud refuses.
        self.0.account.send_modify(|a| toggle(&mut a.likes, track_id, liked));
        let result = self.api().set_liked(user, track_id, liked).await;
        if result.is_err() {
            self.0.account.send_modify(|a| toggle(&mut a.likes, track_id, !liked));
        }
        Ok(result?)
    }

    pub async fn set_playlist_liked(&self, playlist_id: u64, liked: bool) -> Result<()> {
        let user = self.0.account.borrow().user.as_ref().map(|u| u.id);
        let user = user.ok_or(Error::Unauthorized)?;
        self.0.account.send_modify(|a| toggle(&mut a.playlist_likes, playlist_id, liked));
        let result = self.api().set_playlist_liked(user, playlist_id, liked).await;
        if result.is_err() {
            self.0.account.send_modify(|a| toggle(&mut a.playlist_likes, playlist_id, !liked));
        }
        Ok(result?)
    }

    pub async fn set_playlist_reposted(&self, playlist_id: u64, reposted: bool) -> Result<()> {
        self.0.account.send_modify(|a| toggle(&mut a.playlist_reposts, playlist_id, reposted));
        let result = self.api().set_playlist_reposted(playlist_id, reposted).await;
        if result.is_err() {
            self.0.account.send_modify(|a| toggle(&mut a.playlist_reposts, playlist_id, !reposted));
        }
        Ok(result?)
    }

    pub async fn set_reposted(&self, track_id: u64, reposted: bool) -> Result<()> {
        self.0.account.send_modify(|a| toggle(&mut a.reposts, track_id, reposted));
        let result = self.api().set_reposted(track_id, reposted).await;
        if result.is_err() {
            self.0.account.send_modify(|a| toggle(&mut a.reposts, track_id, !reposted));
        }
        Ok(result?)
    }

    pub async fn set_following(&self, user_id: u64, following: bool) -> Result<()> {
        self.0.account.send_modify(|a| toggle(&mut a.followings, user_id, following));
        let result = self.api().set_following(user_id, following).await;
        if result.is_err() {
            self.0.account.send_modify(|a| toggle(&mut a.followings, user_id, !following));
        }
        Ok(result?)
    }
}

fn toggle(set: &mut HashSet<u64>, id: u64, on: bool) {
    if on {
        set.insert(id);
    } else {
        set.remove(&id);
    }
}
