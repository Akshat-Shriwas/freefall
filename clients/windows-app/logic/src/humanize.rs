//! A command line as the person reads it in the timeline.

use freefall_client_core::lines::{self, Button, Line};

/// How a key reads: `ctrl` → `Ctrl`, `enter` → `Enter`.
fn key_name(k: &str) -> String {
    match k.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => "Ctrl".into(),
        "alt" => "Alt".into(),
        "shift" => "Shift".into(),
        "win" | "super" | "cmd" => "Win".into(),
        other if other.chars().count() == 1 => other.to_uppercase(),
        other => {
            let mut c = other.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}

/// Text shown for typed input is cut so a long paste doesn't fill the popover.
fn clip(s: &str) -> String {
    let t: String = s.chars().take(40).collect();
    if s.chars().count() > 40 { format!("{t}…") } else { t }
}

/// `None` for lines that are not worth a row (say, done, note, wait).
pub fn describe(line: &str) -> Option<String> {
    Some(match lines::parse(line).ok()? {
        Line::Click {
            button: Button::Right, ..
        } => "Right-clicked".into(),
        Line::Click { count: 2, .. } | Line::Double { .. } => "Double-clicked".into(),
        Line::Click { .. } => "Clicked".into(),
        Line::Move { .. } => "Moved the pointer".into(),
        Line::Drag { .. } => "Dragged".into(),
        Line::Scroll { dy, .. } if dy < 0 => "Scrolled down".into(),
        Line::Scroll { dy, .. } if dy > 0 => "Scrolled up".into(),
        Line::Scroll { .. } => "Scrolled sideways".into(),
        Line::Type { text } => format!("Typed “{}”", clip(&text)),
        Line::TypeElement { text, .. } => format!("Typed “{}” into a field", clip(&text)),
        Line::Press { keys } => format!(
            "Pressed {}",
            keys.iter().map(|k| key_name(k)).collect::<Vec<_>>().join("+")
        ),
        Line::PressElement { .. } => "Pressed a button".into(),
        Line::FocusElement { .. } => "Focused a field".into(),
        Line::Hold { key } => format!("Held {}", key_name(&key)),
        Line::Release { .. } => "Let go".into(),
        Line::Open { target } => format!("Opened {}", clip(&target)),
        Line::Wait { .. } | Line::NoInput { .. } => return None,
    })
}

/// The same row before it has happened: "Clicked" → "Click", "Typed “x”" → "Type “x”".
pub fn describe_pending(line: &str) -> Option<String> {
    const FORMS: [(&str, &str); 12] = [
        ("Right-clicked", "Right-click"),
        ("Double-clicked", "Double-click"),
        ("Clicked", "Click"),
        ("Moved the pointer", "Move the pointer"),
        ("Dragged", "Drag"),
        ("Scrolled", "Scroll"),
        ("Typed", "Type"),
        ("Pressed", "Press"),
        ("Focused", "Focus"),
        ("Held", "Hold"),
        ("Let go", "Let go"),
        ("Opened", "Open"),
    ];
    let done = describe(line)?;
    let (past, now) = FORMS.iter().find(|(past, _)| done.starts_with(past))?;
    Some(format!("{now}{}", &done[past.len()..]))
}

/// The row of a command that failed, in words that say what to do.
pub fn failure(error: &str) -> String {
    let e = error.trim_start_matches("bad_command: ");
    if e.contains("mode") && e.contains("drive") {
        "Skipped: Drive mode is off for this task".into()
    } else if e.contains("no_target_app") {
        "Skipped: no app is chosen for Private mode".into()
    } else if e.contains("stopped by the user") {
        "Stopped".into()
    } else if e.contains("no_frame_mapping") {
        "Skipped: the screen changed before it could act".into()
    } else {
        format!("Could not do it: {e}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_read_like_a_person() {
        assert_eq!(describe("click 640 360").unwrap(), "Clicked");
        assert_eq!(describe("type \"Jev\"").unwrap(), "Typed “Jev”");
        assert_eq!(describe("press ctrl+t").unwrap(), "Pressed Ctrl+T");
        assert_eq!(describe("open Notepad").unwrap(), "Opened Notepad");
    }

    #[test]
    fn a_pending_row_is_in_the_present() {
        assert_eq!(describe_pending("click 640 360").unwrap(), "Click");
        assert_eq!(describe_pending("type \"Jev\"").unwrap(), "Type “Jev”");
        assert_eq!(describe_pending("press ctrl+t").unwrap(), "Press Ctrl+T");
        assert_eq!(describe_pending("scroll 10 10 0 -3").unwrap(), "Scroll down");
        assert!(describe_pending("say \"hi\"").is_none());
    }

    #[test]
    fn chatter_gets_no_row() {
        assert!(describe("say \"hi\"").is_none());
        assert!(describe("wait 500").is_none());
        assert!(describe("???").is_none());
    }

    #[test]
    fn long_text_is_clipped_and_errors_are_plain() {
        let long = format!("type \"{}\"", "a".repeat(100));
        assert!(describe(&long).unwrap().ends_with("…”"));
        assert!(failure("bad_command: mode drive is not allowed").contains("Drive mode is off"));
        assert!(failure("no_target_app").contains("Private"));
    }
}
