//! The user's settings file. Command line options win over it.
use anyhow::{Context, Result, ensure};
use folio_assistant::Model;
use folio_wayland::Keyboard;
use serde::Deserialize;
use std::{fs, io::ErrorKind, path::Path, path::PathBuf};

#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Config {
    /// The folder that Files opens.
    pub root: Option<PathBuf>,
    pub assistant: AssistantConfig,
    /// Programs to start with Folio, by the name of their `.desktop` file.
    pub startup: Vec<String>,
    /// The command that runs another one in a terminal window.
    pub terminal: Option<Vec<String>>,
    /// Blur what is behind the glass of windows and the dock. On by default.
    pub blur: Option<bool>,
    keyboard: KeyboardConfig,
}

/// The model that writes panels.
#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct AssistantConfig {
    model: Option<String>,
    /// A server with `/chat/completions`. Ollama on this computer otherwise.
    url: Option<String>,
    /// Holds the key for that server.
    key_file: Option<PathBuf>,
}
impl AssistantConfig {
    /// A name from the command line wins over the one here.
    pub fn model(&self, name: Option<&str>) -> Result<Option<Model>> {
        let Some(name) = name.or(self.model.as_deref()) else {
            return Ok(None);
        };
        Model::new(name, self.url.as_deref(), self.key_file.as_deref()).map(Some)
    }
}

/// A path that can start with `~/`.
fn expand(path: &mut PathBuf) -> Result<()> {
    if let Ok(rest) = path.strip_prefix("~") {
        *path = std::env::home_dir().context("No home folder")?.join(rest);
    }
    Ok(())
}

/// XKB names, as in `setxkbmap` or `/etc/default/keyboard`.
#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
struct KeyboardConfig {
    layout: String,
    variant: String,
    model: String,
    options: String,
    repeat_delay: Option<u16>,
    repeat_rate: Option<u16>,
}

impl Config {
    pub fn default_path() -> Option<PathBuf> {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(std::env::home_dir()?.join(".config")))?;
        Some(dir.join("folio/config.toml"))
    }

    /// Returns nothing if there is no such file.
    pub fn read(path: &Path) -> Result<Option<Self>> {
        let text = match fs::read_to_string(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            text => text.with_context(|| format!("Reading {}", path.display()))?,
        };
        Self::parse(&text)
            .map(Some)
            .with_context(|| format!("Invalid settings in {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let mut config: Self = toml::from_str(text)?;
        if let Some(root) = &mut config.root {
            expand(root)?;
            ensure!(root.is_absolute(), "root must start with / or ~/");
        }
        if let Some(key) = &mut config.assistant.key_file {
            expand(key)?;
            ensure!(key.is_absolute(), "key-file must start with / or ~/");
        }
        ensure!(
            config.terminal.as_ref().is_none_or(|t| !t.is_empty()),
            "terminal needs a command"
        );
        config.keyboard().check()?;
        Ok(config)
    }

    pub fn keyboard(&self) -> Keyboard {
        let default = Keyboard::default();
        let k = &self.keyboard;
        Keyboard {
            layout: k.layout.clone(),
            variant: k.variant.clone(),
            model: k.model.clone(),
            options: k.options.clone(),
            repeat_delay: k.repeat_delay.map_or(default.repeat_delay, i32::from),
            repeat_rate: k.repeat_rate.map_or(default.repeat_rate, i32::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_is_valid_and_sets_everything() {
        let config = Config::parse(include_str!("../../../examples/config.toml")).unwrap();
        assert_eq!(
            config.root,
            Some(std::env::home_dir().unwrap().join("Documents"))
        );
        assert!(config.assistant.model(None).unwrap().is_some() && config.terminal.is_some());
        assert!(!config.startup.is_empty() && config.blur.is_some());
        let keyboard = config.keyboard();
        assert_eq!((&*keyboard.layout, keyboard.repeat_rate), ("us,de", 30));
    }

    #[test]
    fn mistakes_are_reported_and_an_empty_file_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(Config::read(&path).unwrap(), None);
        fs::write(&path, "").unwrap();
        assert_eq!(Config::read(&path).unwrap(), Some(Config::default()));
        for (text, reason) in [
            ("rot = '/'", "rot"),
            ("root = 'docs'", "root must start"),
            ("terminal = []", "terminal"),
            ("[keyboard]\nlayout = 'nowhere'", "keyboard layout"),
            ("[keyboard]\nrepeat-rate = -1", "repeat-rate"),
            ("[assistant]\nmodel =", "model"),
            ("[assistant]\nkey-file = 'key'", "key-file must start"),
        ] {
            fs::write(&path, text).unwrap();
            let error = format!("{:#}", Config::read(&path).unwrap_err());
            assert!(
                error.contains("config.toml") && error.contains(reason),
                "{error}"
            );
        }
    }
}
