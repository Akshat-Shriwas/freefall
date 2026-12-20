//! On-device speech models: ask the brain's CLI what is downloaded and fetch a
//! model, reporting progress to the popover (the lines are the ones the macOS
//! app reads, see `freefall_app_logic::speech`).

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use freefall_app_logic::events::UiEvent;
use freefall_app_logic::speech::{SpeechLine, parse_line};
use tauri::{AppHandle, Emitter};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn emit(app: &AppHandle, model: &str, state: &'static str, progress: Option<f64>, detail: Option<String>) {
    let _ = app.emit_to(
        "main",
        "agent",
        &UiEvent::Speech {
            model: model.into(),
            state,
            progress,
            detail,
        },
    );
}

/// Run `speech-model <action> [model]` and report each line it prints.
pub fn run(app: &AppHandle, python: &Path, action: &str, model: Option<&str>) {
    let mut cmd = Command::new(python);
    cmd.args(["-I", "-B", "-m", "freefall.cli", "speech-model", action]);
    if let Some(m) = model {
        cmd.arg(m);
    }
    let name = model.unwrap_or("*");
    let child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return emit(app, name, "error", None, Some(format!("could not run the brain: {e}"))),
    };
    let mut finished = false;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            match parse_line(&line) {
                Some(SpeechLine::Progress(p)) => emit(app, name, "downloading", Some(p), None),
                Some(SpeechLine::Ready) => {
                    finished = true;
                    emit(app, name, "ready", None, None);
                }
                Some(SpeechLine::Missing) => emit(app, name, "missing", None, None),
                Some(SpeechLine::Error(why)) => {
                    finished = true;
                    emit(app, name, "error", None, Some(why));
                }
                Some(SpeechLine::Model { spec, ready }) => {
                    emit(app, &spec, if ready { "ready" } else { "missing" }, None, None)
                }
                Some(SpeechLine::NeedsRuntime) => emit(app, "*", "needs_runtime", None, None),
                Some(SpeechLine::Unavailable) => emit(app, "*", "unavailable", None, None),
                None => {}
            }
        }
    }
    let status = child.wait();
    if action == "install" && !finished {
        let why = match status {
            Ok(s) if s.success() => "the download ended without a result".to_string(),
            _ => "the download stopped".to_string(),
        };
        emit(app, name, "error", None, Some(why));
    }
}
