use std::{fs, io::ErrorKind, path::Path};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::Repeat;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub volume: f32,
    pub repeat: Repeat,
    /// Keep going with related tracks when the queue ends.
    pub autoplay: bool,
    /// Discord Rich Presence.
    pub discord_presence: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { volume: 0.7, repeat: Repeat::Off, autoplay: true, discord_presence: true }
    }
}

const FILE: &str = "config.toml";

impl Config {
    pub(crate) fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("in {}", path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        // Rename, so a crash cannot leave half a file behind.
        let temp = dir.join("config.toml.tmp");
        fs::write(&temp, toml::to_string_pretty(self)?)?;
        Ok(fs::rename(temp, dir.join(FILE))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_use_defaults() {
        let config: Config = toml::from_str("autoplay = false").unwrap();
        assert_eq!(config, Config { autoplay: false, ..Config::default() });
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);
    }
}
