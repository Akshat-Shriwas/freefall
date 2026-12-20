//! What the agent thread tells the popover. One tagged JSON shape, so the UI
//! has a single `switch (event.type)`.

use serde::Serialize;

use crate::confirm::Risk;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiEvent {
    /// starting | listening | transcribing | running | done | stopped | failed
    State {
        state: &'static str,
        detail: Option<String>,
    },
    Step {
        id: String,
        text: String,
        ok: Option<bool>,
        secs: Option<f64>,
    },
    Say {
        text: String,
    },
    Label {
        text: String,
    },
    Confirm {
        id: String,
        summary: String,
        countdown_s: f64,
        risk: Risk,
    },
    Notice {
        text: String,
    },
    /// The task's title once the brain has it (the words it heard, for a spoken task).
    Title {
        text: String,
    },
    /// On-device speech model: missing | downloading | ready | needs_runtime | unavailable | error.
    Speech {
        model: String,
        state: &'static str,
        progress: Option<f64>,
        detail: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_tagged_for_the_ui() {
        let e = UiEvent::State {
            state: "running",
            detail: None,
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"type":"state","state":"running","detail":null}"#
        );
        let c = UiEvent::Confirm {
            id: "k1".into(),
            summary: "send".into(),
            countdown_s: 60.0,
            risk: Risk::Send,
        };
        let v: serde_json::Value = serde_json::to_value(&c).unwrap();
        assert_eq!(
            (v["type"].as_str(), v["risk"].as_str()),
            (Some("confirm"), Some("send"))
        );
    }
}
