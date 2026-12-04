//! Signing in on the real website, in a browser window of its own.
//!
//! The window gets a fresh profile that is deleted afterwards, so the user's
//! everyday browser is not involved. Google refuses to sign in inside a browser
//! that is under remote control, so the window runs as a plain browser. Only
//! once it is closed is the profile opened again, unseen, to read the session.
//! That goes through a private pipe: a debugging port would let any local
//! program read it too.

use std::{
    env, fs,
    io::{BufRead, BufReader, ErrorKind, PipeReader, PipeWriter, Write, pipe},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use command_fds::{CommandFdExt, FdMapping};
use serde_json::{Value, json};

/// Anything based on Chromium works.
const BROWSERS: [&str; 8] = [
    "chromium",
    "chromium-browser",
    "google-chrome-stable",
    "google-chrome",
    "brave",
    "brave-browser",
    "microsoft-edge-stable",
    "vivaldi-stable",
];

/// Blocks until the user has signed in or closed the window.
pub fn token_from_browser(profile: PathBuf) -> Result<String> {
    let profile = Profile::new(profile);
    let mut window = profile.browser()?.arg("--app=https://soundcloud.com/signin").spawn()?;
    while window.try_wait()?.is_none() {
        if profile.has_session() {
            // A polite request, so that the browser saves everything.
            Command::new("kill").arg(window.id().to_string()).status()?;
            window.wait()?;
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let token = Reader::open(&profile)?.token()?;
    token.context("the window was closed before signing in")
}

/// A browser profile that is deleted when dropped: it holds a live session.
struct Profile(PathBuf);

impl Profile {
    fn new(path: PathBuf) -> Self {
        remove(&path);
        Self(path)
    }

    fn browser(&self) -> Result<Command> {
        let path = env::var_os("PATH").unwrap_or_default();
        let installed = |name: &&&str| env::split_paths(&path).any(|dir| dir.join(name).is_file());
        let name = BROWSERS.iter().find(installed).context("no Chromium-based browser found")?;
        let mut command = Command::new(name);
        command
            .arg(format!("--user-data-dir={}", self.0.display()))
            .args(["--no-first-run", "--no-default-browser-check", "--password-store=basic"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(command)
    }

    /// Whether the session cookie was saved. The value is encrypted, but domain and name are
    /// stored next to each other. If that ever changes, closing the window still works.
    fn has_session(&self) -> bool {
        const COOKIE: &[u8] = b"soundcloud.comoauth_token";
        ["Default/Cookies", "Default/Network/Cookies"].iter().any(|file| {
            let data = fs::read(self.0.join(file)).unwrap_or_default();
            data.windows(COOKIE.len()).any(|w| w == COOKIE)
        })
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

/// An invisible browser that is only asked for cookies.
struct Reader {
    process: Child,
    input: PipeWriter,
    output: BufReader<PipeReader>,
    last_id: u64,
}

impl Reader {
    fn open(profile: &Profile) -> Result<Self> {
        let (commands, input) = pipe()?;
        let (output, answers) = pipe()?;
        let process = profile
            .browser()?
            // Restoring keeps cookies that would end with the browser session.
            .args(["--headless", "--remote-debugging-pipe", "--restore-last-session", "about:blank"])
            // The file descriptors Chromium expects the pipe on.
            .fd_mappings(vec![
                FdMapping { parent_fd: commands.into(), child_fd: 3 },
                FdMapping { parent_fd: answers.into(), child_fd: 4 },
            ])?
            .spawn()?;
        Ok(Self { process, input, output: BufReader::new(output), last_id: 0 })
    }

    /// The session cookie, if there is one.
    fn token(&mut self) -> Result<Option<String>> {
        let answer = self.call("Storage.getCookies", json!({}))?;
        let cookies = answer["cookies"].as_array().context("no cookies in the answer")?;
        let session = cookies.iter().find(|c| {
            let domain = c["domain"].as_str().unwrap_or_default().trim_start_matches('.');
            c["name"] == "oauth_token" && (domain == "soundcloud.com" || domain.ends_with(".soundcloud.com"))
        });
        let token = session.and_then(|c| c["value"].as_str()).filter(|t| !t.is_empty());
        Ok(token.map(str::to_owned))
    }

    /// Messages both ways are JSON that ends with a zero byte.
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        const CLOSED: &str = "the browser quit unexpectedly";
        self.last_id += 1;
        let message = json!({ "id": self.last_id, "method": method, "params": params });
        self.input.write_all(format!("{message}\0").as_bytes()).context(CLOSED)?;
        loop {
            let mut answer = Vec::new();
            self.output.read_until(0, &mut answer)?;
            if answer.pop() != Some(0) {
                bail!(CLOSED);
            }
            let mut answer: Value = serde_json::from_slice(&answer)?;
            // Anything else is an event.
            if answer["id"] == self.last_id {
                if let Some(error) = answer.get("error") {
                    bail!("{method}: {error}");
                }
                return Ok(answer["result"].take());
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Ask first: killing only the main process could leave its helpers writing to the profile.
        if self.call("Browser.close", json!({})).is_err() {
            let _ = self.process.kill();
        }
        let _ = self.process.wait();
    }
}

fn remove(profile: &Path) {
    for _ in 0..10 {
        match fs::remove_dir_all(profile) {
            Err(e) if e.kind() != ErrorKind::NotFound => thread::sleep(Duration::from_millis(200)),
            _ => return,
        }
    }
    tracing::warn!("could not delete {}", profile.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs Chromium"]
    fn session_survives_a_restart() {
        let path = env::temp_dir().join(format!("sc-login-test-{}", std::process::id()));
        let profile = Profile::new(path.clone());
        // Without an expiry date, so this is the harder case.
        let cookie = |domain: &str, value: &str| json!({ "name": "oauth_token", "value": value, "domain": domain, "path": "/" });
        let cookies = [cookie("example.com", "wrong"), cookie(".soundcloud.com", "right")];

        let mut browser = Reader::open(&profile).unwrap();
        assert_eq!(browser.token().unwrap(), None);
        browser.call("Storage.setCookies", json!({ "cookies": cookies })).unwrap();
        drop(browser);
        assert!(profile.has_session());

        let token = Reader::open(&profile).unwrap().token().unwrap();
        assert_eq!(token.as_deref(), Some("right"));
        drop(profile);
        assert!(!path.exists());
    }
}
