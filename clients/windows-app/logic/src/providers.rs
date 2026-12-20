//! Which company a `vendor:model` string talks to, and which environment
//! variable the brain reads its key from. Keys live in Windows Credential
//! Manager and reach the brain only through its own process environment.

use crate::settings::Settings;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Vendor {
    pub id: &'static str,
    pub name: &'static str,
    /// The brain's environment variable; None when no key is needed.
    pub env: Option<&'static str>,
    /// A model that is a sensible starting point.
    pub example: &'static str,
    /// Does the screen leave this computer when this vendor plans?
    pub remote: bool,
}

pub const VENDORS: &[Vendor] = &[
    Vendor {
        id: "fake",
        name: "Demo (no key, no network)",
        env: None,
        example: "demo",
        remote: false,
    },
    Vendor {
        id: "openai",
        name: "OpenAI",
        env: Some("OPENAI_API_KEY"),
        example: "gpt-6-luna",
        remote: true,
    },
    Vendor {
        id: "anthropic",
        name: "Anthropic",
        env: Some("ANTHROPIC_API_KEY"),
        example: "claude-haiku-5-5",
        remote: true,
    },
    Vendor {
        id: "gemini",
        name: "Google Gemini",
        env: Some("GEMINI_API_KEY"),
        example: "gemini-3.1-flash-lite",
        remote: true,
    },
    Vendor {
        id: "openrouter",
        name: "OpenRouter",
        env: Some("OPENROUTER_API_KEY"),
        example: "google/gemini-3.1-flash-lite",
        remote: true,
    },
    Vendor {
        id: "ollama",
        name: "Ollama (on this PC)",
        env: None,
        example: "llama3.2-vision",
        remote: false,
    },
];

/// Speech-to-text that runs on this PC through the brain's ONNX runtime (the
/// `local-stt` extra plus a one-time model download). Whisper covers Hindi,
/// English and about a hundred more languages; Parakeet is faster but covers
/// 25 European languages only.
pub const ON_DEVICE_STT: &[(&str, &str)] = &[
    ("whisper:small", "Whisper small · on this PC"),
    ("whisper:turbo", "Whisper turbo · on this PC"),
    ("parakeet:v3", "Parakeet v3 · on this PC"),
    ("canary:180m-flash", "Canary 180M · on this PC"),
];

#[derive(Debug, PartialEq, Eq)]
pub enum Stt {
    /// A whisper.cpp server the person runs on 127.0.0.1:8178.
    WhisperServer,
    OnDevice(&'static str),
    Remote(&'static Vendor),
}

/// What a speech-to-text spec means, or None when the brain would refuse it.
pub fn stt_kind(spec: &str) -> Option<Stt> {
    if spec == "whisper-local" {
        return Some(Stt::WhisperServer);
    }
    if let Some((s, _)) = ON_DEVICE_STT.iter().find(|(s, _)| *s == spec) {
        return Some(Stt::OnDevice(s));
    }
    vendor(spec)
        .filter(|v| matches!(v.id, "openai" | "gemini"))
        .map(Stt::Remote)
}

/// The part before the first `:` of `vendor:model`.
pub fn vendor_id(spec: &str) -> Option<&str> {
    let (vendor, model) = spec.split_once(':')?;
    (!vendor.is_empty() && !model.is_empty()).then_some(vendor)
}

pub fn vendor(spec: &str) -> Option<&'static Vendor> {
    let id = vendor_id(spec)?;
    VENDORS.iter().find(|v| v.id == id)
}

/// The Credential Manager target a vendor's key is saved under.
pub fn credential_target(vendor_id: &str) -> String {
    format!("Freefall/{vendor_id}")
}

/// The environment the brain starts with: the key of every vendor the planner,
/// the decision model and speech-to-text name, when one is saved. A vendor
/// with no saved key adds nothing (the brain then says it has no key).
pub fn brain_env(s: &Settings, key_of: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for spec in [s.provider.as_str(), s.decider.as_str(), s.stt.as_str()] {
        let Some(v) = vendor(spec) else { continue };
        let Some(env) = v.env else { continue };
        if out.iter().any(|(name, _)| name == env) {
            continue;
        }
        if let Some(key) = key_of(v.id).filter(|k| !k.trim().is_empty()) {
            out.push((env.to_string(), key.trim().to_string()));
        }
    }
    out
}

/// What the brain's `serve` takes after `-m freefall.cli serve`.
pub fn brain_args(s: &Settings) -> Vec<String> {
    let mut a = vec![
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        s.brain_port.to_string(),
        "--provider".into(),
        s.provider.clone(),
        "--decider".into(),
        s.decider.clone(),
    ];
    if !s.stt.is_empty() {
        a.extend(["--stt".into(), s.stt.clone()]);
    }
    if !s.stt_language.is_empty() {
        a.extend(["--stt-language".into(), s.stt_language.clone()]);
    }
    a
}

/// Says in plain words what leaves this PC for these settings.
pub fn disclosure(s: &Settings) -> String {
    let screen = match vendor(&s.provider) {
        Some(v) if v.remote => format!("Screenshots and your requests go to {} while a task runs.", v.name),
        Some(_) => "The planner runs on this PC (or is the offline demo): your screen is not sent to a company.".into(),
        None => return "Pick a model to see what would be sent.".into(),
    };
    let voice = match stt_kind(&s.stt) {
        Some(Stt::Remote(v)) => format!(" Your voice goes to {} to be transcribed.", v.name),
        _ => " Your voice is transcribed on this PC.".into(),
    };
    format!("{screen}{voice} Keys stay in Windows Credential Manager.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_needs_both_halves() {
        assert_eq!(vendor_id("openai:gpt-6-luna"), Some("openai"));
        assert_eq!(vendor_id("openrouter:google/gemini"), Some("openrouter"));
        assert_eq!(vendor_id("openai"), None);
        assert_eq!(vendor_id(":model"), None);
        assert_eq!(vendor_id("openai:"), None);
    }

    #[test]
    fn env_carries_only_saved_keys_once() {
        let s = Settings {
            provider: "openai:gpt-6-luna".into(),
            decider: "openai:gpt-6-luna".into(),
            stt: "anthropic:x".into(),
            ..Settings::default()
        };
        let env = brain_env(&s, |v| (v == "openai").then(|| " sk-test ".to_string()));
        assert_eq!(env, vec![("OPENAI_API_KEY".to_string(), "sk-test".to_string())]);
        assert!(brain_env(&s, |_| Some("   ".into())).is_empty());
        let demo = Settings::default();
        assert!(
            brain_env(&demo, |_| Some("sk".into())).is_empty(),
            "the demo needs no key"
        );
    }

    #[test]
    fn speech_specs_are_the_ones_the_brain_accepts() {
        assert_eq!(stt_kind("whisper-local"), Some(Stt::WhisperServer));
        assert_eq!(stt_kind("whisper:small"), Some(Stt::OnDevice("whisper:small")));
        assert!(matches!(stt_kind("openai:gpt-4o-mini-transcribe"), Some(Stt::Remote(v)) if v.id == "openai"));
        assert!(matches!(stt_kind("gemini:gemini-3.1-flash-lite"), Some(Stt::Remote(_))));
        // The brain has no speech-to-text for these.
        assert_eq!(stt_kind("anthropic:claude-haiku-5-5"), None);
        assert_eq!(stt_kind("whisper:huge"), None);
        assert_eq!(stt_kind(""), None);
    }

    #[test]
    fn brain_args_stay_on_loopback() {
        let s = Settings::default();
        let a = brain_args(&s);
        assert_eq!(&a[..2], ["--host", "127.0.0.1"]);
        assert!(a.windows(2).any(|w| w == ["--provider", "fake:demo"]));
    }

    #[test]
    fn disclosure_names_the_company_that_sees_the_screen() {
        let mut s = Settings::default();
        assert!(disclosure(&s).contains("not sent"));
        assert!(disclosure(&s).contains("transcribed on this PC"));
        s.provider = "anthropic:claude-haiku-5-5".into();
        assert!(disclosure(&s).contains("Anthropic"));
        s.stt = "openai:gpt-4o-mini-transcribe".into();
        assert!(disclosure(&s).contains("voice goes to OpenAI"));
        s.stt = "whisper:small".into();
        assert!(disclosure(&s).contains("transcribed on this PC"));
    }
}
