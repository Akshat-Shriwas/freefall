//! The lines `freefall speech-model` prints for an app to read
//! (src/freefall/cli.py, `cmd_speech_model`).

#[derive(Debug, PartialEq)]
pub enum SpeechLine {
    /// This Python cannot run local speech (wrong version).
    Unavailable,
    /// The `local-stt` extra is not installed.
    NeedsRuntime,
    Model {
        spec: String,
        ready: bool,
    },
    Progress(f64),
    Ready,
    Missing,
    Error(String),
}

pub fn parse_line(line: &str) -> Option<SpeechLine> {
    let line = line.trim();
    Some(match line {
        "unavailable" => SpeechLine::Unavailable,
        "needs-runtime" => SpeechLine::NeedsRuntime,
        "ready" => SpeechLine::Ready,
        "missing" => SpeechLine::Missing,
        _ => {
            if let Some(p) = line.strip_prefix("progress ") {
                SpeechLine::Progress(p.parse::<f64>().ok()?.clamp(0.0, 1.0))
            } else if let Some(why) = line.strip_prefix("error") {
                SpeechLine::Error(why.trim().to_string())
            } else {
                let (spec, state) = line.rsplit_once(' ')?;
                match state {
                    "ready" | "missing" => SpeechLine::Model {
                        spec: spec.to_string(),
                        ready: state == "ready",
                    },
                    _ => return None,
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_install_lines() {
        assert_eq!(parse_line("needs-runtime"), Some(SpeechLine::NeedsRuntime));
        assert_eq!(
            parse_line("whisper:small ready"),
            Some(SpeechLine::Model {
                spec: "whisper:small".into(),
                ready: true
            })
        );
        assert_eq!(
            parse_line("parakeet:v3 missing\n"),
            Some(SpeechLine::Model {
                spec: "parakeet:v3".into(),
                ready: false
            })
        );
        assert_eq!(parse_line("progress 0.42"), Some(SpeechLine::Progress(0.42)));
        assert_eq!(parse_line("progress 7"), Some(SpeechLine::Progress(1.0)));
        assert_eq!(
            parse_line("error disk full"),
            Some(SpeechLine::Error("disk full".into()))
        );
        assert_eq!(parse_line("ready"), Some(SpeechLine::Ready));
    }

    #[test]
    fn anything_else_is_ignored() {
        assert_eq!(parse_line(""), None);
        assert_eq!(parse_line("progress abc"), None);
        assert_eq!(parse_line("some log line here"), None);
    }
}
