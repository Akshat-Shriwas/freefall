//! The push-to-talk shortcut: parsed from what the person picks, normalised to
//! the spelling the global-shortcut plugin takes.

const MODS: [(&str, &str); 4] = [
    ("ctrl", "Control"),
    ("alt", "Alt"),
    ("shift", "Shift"),
    ("win", "Super"),
];

/// Keys that are safe to grab system-wide as the key part.
fn key(name: &str) -> Option<String> {
    let l = name.to_ascii_lowercase();
    let named = [
        ("space", "Space"),
        ("enter", "Enter"),
        ("tab", "Tab"),
        ("backquote", "Backquote"),
        ("`", "Backquote"),
    ];
    if let Some((_, k)) = named.iter().find(|(n, _)| *n == l) {
        return Some((*k).into());
    }
    if l.len() == 1 {
        let c = l.chars().next()?;
        if c.is_ascii_alphabetic() {
            return Some(format!("Key{}", c.to_ascii_uppercase()));
        }
        if c.is_ascii_digit() {
            return Some(format!("Digit{c}"));
        }
    }
    if let Some(n) = l.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=24).contains(&n)
    {
        return Some(format!("F{n}"));
    }
    None
}

/// `Ctrl+Alt+Space` → `Control+Alt+Space`. A bare letter would swallow typing
/// everywhere, so letters and Space need a modifier; F-keys may stand alone.
pub fn parse(text: &str) -> Result<String, String> {
    let mut mods: Vec<&str> = Vec::new();
    let mut main: Option<String> = None;
    for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        let l = part.to_ascii_lowercase();
        let l = if l == "control" {
            "ctrl".to_string()
        } else if l == "super" || l == "windows" {
            "win".into()
        } else {
            l
        };
        if let Some((_, plugin)) = MODS.iter().find(|(n, _)| *n == l) {
            if mods.contains(plugin) {
                return Err(format!("{part} appears twice"));
            }
            mods.push(plugin);
        } else if main.is_none() {
            main = Some(key(part).ok_or_else(|| format!("{part:?} cannot be a shortcut key"))?);
        } else {
            return Err("a shortcut has one key besides its modifiers".into());
        }
    }
    let main = main.ok_or("pick a key for the shortcut")?;
    if mods.is_empty() && !main.starts_with('F') {
        return Err("add Ctrl, Alt or Shift: a single letter would break typing everywhere".into());
    }
    if mods == ["Super"] && main == "Space" || mods.contains(&"Super") && main == "KeyL" {
        return Err("Windows keeps that shortcut for itself".into());
    }
    mods.sort_by_key(|m| MODS.iter().position(|(_, p)| p == m));
    mods.push(&main);
    Ok(mods.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_to_the_plugin_spelling() {
        assert_eq!(parse("Ctrl+Alt+Space").unwrap(), "Control+Alt+Space");
        assert_eq!(parse("shift + ctrl + k").unwrap(), "Control+Shift+KeyK");
        assert_eq!(parse("Win+Shift+3").unwrap(), "Shift+Super+Digit3");
        assert_eq!(parse("F9").unwrap(), "F9");
    }

    #[test]
    fn refuses_what_would_break_the_machine() {
        assert!(parse("K").unwrap_err().contains("typing"));
        assert!(parse("Space").is_err());
        assert!(parse("Win+Space").unwrap_err().contains("Windows keeps"));
        assert!(parse("Win+L").is_err());
        assert!(parse("Ctrl+Ctrl+K").is_err());
        assert!(parse("Ctrl+A+B").is_err());
        assert!(parse("Ctrl+").is_err());
    }
}
