//! The helper process that makes writes from inside a web page, see `sc-webview`.

use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Result, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use serde_json::{Value, json};

/// How to start the helper.
#[derive(Clone, Debug)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

pub(crate) struct Helper {
    token: String,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Helper {
    pub fn start(launch: &Launch, token: &str) -> Result<Self> {
        let mut child = Command::new(&launch.program)
            .args(&launch.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().expect("piped");
        let output = BufReader::new(child.stdout.take().expect("piped"));
        writeln!(input, "{token}")?;
        Ok(Self { token: token.to_owned(), child, input, output, next: 0 })
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// Blocks until the page has answered. That can take minutes if a person has to solve a puzzle.
    pub fn call(&mut self, method: &str, url: &str, body: Option<&str>) -> Result<(u16, String)> {
        self.next += 1;
        let id = self.next;
        writeln!(self.input, "{}", json!({ "id": id, "method": method, "url": url, "body": body }))?;
        self.input.flush()?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.output.read_line(&mut line)? == 0 {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            let Ok(answer) = serde_json::from_str::<Value>(&line) else { continue };
            if answer["id"].as_u64() == Some(id) {
                let status = answer["status"].as_u64().unwrap_or_default() as u16;
                return Ok((status, answer["body"].as_str().unwrap_or_default().to_owned()));
            }
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
