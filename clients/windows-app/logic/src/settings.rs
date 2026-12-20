//! The app's settings file (%APPDATA%\Freefall\settings.json). Never holds a key.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{hotkey, providers};

pub const MODES: [&str; 4] = ["dry-run", "background", "guide", "drive"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub provider: String,
    pub decider: String,
    pub stt: String,
    pub stt_language: String,
    pub mode: String,
    pub hotkey: String,
    pub speak_replies: bool,
    pub launch_at_login: bool,
    pub onboarded: bool,
    /// `--private NAME`: act only inside this app (its .exe name), if set.
    pub private_app: Option<String>,
    pub brain_port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: "fake:demo".into(),
            decider: "local".into(),
            stt: "whisper:small".into(),
            stt_language: String::new(),
            mode: "dry-run".into(),
            hotkey: "Ctrl+Alt+Space".into(),
            speak_replies: true,
            launch_at_login: false,
            onboarded: false,
            private_app: None,
            brain_port: 8765,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if providers::vendor(&self.provider).is_none() {
            return Err(format!(
                "{:?} is not a model Freefall knows (vendor:model)",
                self.provider
            ));
        }
        if self.decider != "local" && providers::vendor(&self.decider).is_none() {
            return Err(format!(
                "{:?} is not a safety checker (use local or vendor:model)",
                self.decider
            ));
        }
        if providers::stt_kind(&self.stt).is_none() {
            return Err(format!(
                "{:?} is not a speech model Freefall can use (Whisper or Parakeet on this PC, or OpenAI or Gemini)",
                self.stt
            ));
        }
        if !MODES.contains(&self.mode.as_str()) {
            return Err(format!("mode {:?} is not one of {}", self.mode, MODES.join(", ")));
        }
        hotkey::parse(&self.hotkey)?;
        if self.brain_port < 1024 {
            return Err("the brain port must be 1024 or higher".into());
        }
        if let Some(app) = &self.private_app
            && (app.trim().is_empty() || app.contains(['\\', '/', ':']))
        {
            return Err("the Private app is an executable name such as notepad.exe".into());
        }
        Ok(())
    }

    pub fn brain_url(&self) -> String {
        format!("ws://127.0.0.1:{}/v1/session", self.brain_port)
    }
}

/// Missing or unreadable file: defaults (the second value says it was damaged,
/// so the app can tell the person instead of silently resetting).
pub fn load(path: &Path) -> (Settings, bool) {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), false),
        Err(_) => (Settings::default(), true),
        Ok(text) => match serde_json::from_str::<Settings>(&text) {
            Ok(s) if s.validate().is_ok() => (s, false),
            _ => (Settings::default(), true),
        },
    }
}

/// Write through a temp file so a crash never leaves half a settings file.
pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    s.validate()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("freefall-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("settings.json")
    }

    #[test]
    fn defaults_are_valid_and_safe() {
        let s = Settings::default();
        assert!(s.validate().is_ok());
        assert_eq!(s.mode, "dry-run", "nothing acts until the person picks a mode");
    }

    #[test]
    fn bad_values_are_named() {
        let with = |f: fn(&mut Settings)| {
            let mut s = Settings::default();
            f(&mut s);
            s.validate()
        };
        assert!(
            with(|s| s.provider = "nonsense".into())
                .unwrap_err()
                .contains("vendor:model")
        );
        assert!(with(|s| s.mode = "turbo".into()).is_err());
        assert!(with(|s| s.private_app = Some("C:\\x\\notepad.exe".into())).is_err());
        assert!(with(|s| s.brain_port = 80).is_err());
        assert!(with(|s| s.stt = "mystery".into()).unwrap_err().contains("speech model"));
        assert!(with(|s| s.hotkey = "K".into()).is_err());
    }

    #[test]
    fn round_trip_and_damage() {
        let p = temp("rt");
        assert_eq!(load(&p), (Settings::default(), false));
        let s = Settings {
            mode: "background".into(),
            onboarded: true,
            ..Settings::default()
        };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), (s, false));
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load(&p), (Settings::default(), true));
        std::fs::write(&p, r#"{"mode":"turbo"}"#).unwrap();
        assert!(load(&p).1, "a valid-looking file with a bad value counts as damaged");
    }

    #[test]
    fn unknown_fields_from_a_newer_app_are_ignored() {
        let p = temp("new");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, r#"{"mode":"guide","future":1}"#).unwrap();
        assert_eq!(load(&p).0.mode, "guide");
    }
}
