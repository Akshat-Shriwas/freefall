//! How loudly to ask. The brain's summary is plain text ("press return (send)");
//! the popover shows an icon and a stronger button for what cannot be undone.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Send,
    Delete,
    Pay,
    Account,
    Other,
}

pub fn classify(summary: &str) -> Risk {
    let s = summary.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if has(&[
        "delete",
        "remove",
        "erase",
        "format",
        "empty recycle",
        "uninstall",
        "reset",
    ]) {
        Risk::Delete
    } else if has(&["pay", "purchase", "buy", "checkout", "order", "transfer", "subscribe"]) {
        Risk::Pay
    } else if has(&["password", "sign in", "log in", "login", "credential", "admin", "uac"]) {
        Risk::Account
    } else if has(&["send", "post", "publish", "submit", "reply", "share", "email"]) {
        Risk::Send
    } else {
        Risk::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_undone_is_called_out() {
        assert_eq!(classify("press return (send)"), Risk::Send);
        assert_eq!(classify("click Delete forever"), Risk::Delete);
        assert_eq!(classify("press Place order"), Risk::Pay);
        assert_eq!(classify("type the admin password"), Risk::Account);
        assert_eq!(classify("press Next"), Risk::Other);
    }

    #[test]
    fn the_destructive_word_wins_over_send() {
        assert_eq!(classify("delete and send to trash"), Risk::Delete);
    }
}
