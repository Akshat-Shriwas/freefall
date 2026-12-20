//! One task, start to end, on its own thread: connect to the brain, capture,
//! carry out its commands through the Windows backends, and tell the popover
//! what happens. COM objects and the input hooks live on this thread only.

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use freefall_app_logic::{confirm, events::UiEvent, humanize};
use freefall_client_core::privacy::{CaptureScope, TargetBinding, private_display};
use freefall_client_core::protocol::{BrainEvent, Mode};
use freefall_client_core::safety::{ConfirmPolicy, UserEvent, UserEventKind};
use freefall_client_core::transport::WsTransport;
use freefall_client_core::{Client, ClientConfig};

/// What the popover can ask of a running task.
pub enum Cmd {
    /// The Stop button: the same path as pressing Esc twice.
    Stop,
    Confirm {
        id: String,
        approved: bool,
    },
    /// PCM16 24 kHz mono from the microphone, while the talk key is held.
    Audio(Vec<u8>),
    /// The talk key was released: the brain transcribes and starts the task.
    AudioEnd,
}

pub enum Input {
    Text(String),
    /// The words come from `Cmd::Audio` and `Cmd::AudioEnd`.
    Voice,
}

pub struct Task {
    pub input: Input,
    pub mode: Mode,
    pub private_app: Option<String>,
    pub brain_url: String,
    pub seconds: u64,
}

const CLIENT: &str = "freefall-windows/0.2";

fn esc(t: f64) -> UserEvent {
    UserEvent {
        kind: UserEventKind::KeyDown { escape: true },
        tag: 0,
        t,
    }
}

/// Ok("done") or Ok("stopped") when the task ended the way the person could
/// expect; Err with the reason otherwise.
pub fn run(
    task: &Task,
    rx: &Receiver<Cmd>,
    ui: &dyn Fn(UiEvent),
    point: &dyn Fn(f64, f64),
) -> Result<&'static str, String> {
    freefall_windows::win::init()?;
    let target: Option<TargetBinding> = task
        .private_app
        .as_deref()
        .map(freefall_windows::win::find_target)
        .transpose()?;
    let backends = freefall_windows::win::backends(target, task.mode == Mode::Background)?;

    let mut cfg = ClientConfig::new(CLIENT);
    cfg.mode = task.mode;
    // Drive mode is only ever started by the app after the person said yes
    // in the consent dialog (the command refuses without it).
    cfg.drive_consent = task.mode == Mode::Drive;
    cfg.confirm = ConfirmPolicy::Ask;
    if let (Some(name), Some(binding)) = (&task.private_app, target) {
        let displays = backends.capture.displays();
        let display = match displays.as_slice() {
            [] => return Err("no display".into()),
            [only] => only.id,
            many => private_display(binding, many, &backends.capture.windows())
                .ok_or_else(|| format!("no visible window of {name:?} on any display"))?,
        };
        cfg.scope = CaptureScope::Private {
            display,
            binding,
            name: name.clone(),
        };
    }

    let transport = WsTransport::connect(&task.brain_url, Duration::from_secs(5))?;
    let mut c = Client::new(cfg, transport, backends);
    let monitor = freefall_windows::win::monitor::Monitor::start()?;
    c.set_user_monitor(Box::new(move || monitor.drain()));
    c.start(Duration::from_secs(5))?;
    c.capture_once()?;
    let voice = matches!(task.input, Input::Voice);
    match &task.input {
        Input::Text(text) => {
            c.send_text(text)?;
            ui(UiEvent::State {
                state: "running",
                detail: None,
            });
        }
        Input::Voice => ui(UiEvent::State {
            state: "listening",
            detail: None,
        }),
    }
    // A spoken task: until the brain starts one, silence or a missing key ends
    // the attempt at once, and so does waiting too long for it.
    let mut task_started = !voice;
    let mut transcribing_until: Option<Instant> = None;

    let start = Instant::now();
    let budget = Duration::from_secs(task.seconds);
    let mut lines: HashMap<String, String> = HashMap::new();
    let (mut seen_results, mut seen_log, mut seen_said) = (0usize, 0usize, 0usize);
    let mut last_at = 0.0f64;
    let mut last_frame = Duration::ZERO;
    let mut ended: Option<&'static str> = None;

    while ended.is_none() {
        if start.elapsed() >= budget {
            let _ = c.release_input();
            return Err("the task took too long and was stopped".into());
        }
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Cmd::Stop => {
                    let t = c.now();
                    let _ = c.on_user_event(esc(t));
                    let _ = c.on_user_event(esc(t + 0.1));
                }
                Cmd::Confirm { id, approved } => c.answer_confirm(&id, approved)?,
                Cmd::Audio(pcm) => c.send_audio(&pcm)?,
                Cmd::AudioEnd => {
                    c.end_audio()?;
                    transcribing_until = Some(Instant::now() + Duration::from_secs(90));
                    ui(UiEvent::State {
                        state: "transcribing",
                        detail: None,
                    });
                }
            }
        }
        c.poll_user()?;
        if c.stopped() {
            ended = Some("stopped");
            break;
        }
        match c.pump(Duration::from_millis(100))? {
            Some(BrainEvent::Commands(batch)) => {
                for cmd in &batch.cmds {
                    lines.insert(cmd.cmd_id.clone(), cmd.line.clone());
                    if let Some(text) = humanize::describe_pending(&cmd.line) {
                        ui(UiEvent::Step {
                            id: cmd.cmd_id.clone(),
                            text,
                            ok: None,
                            secs: None,
                        });
                    }
                }
            }
            Some(BrainEvent::Label(l)) => ui(UiEvent::Label { text: l.label }),
            Some(BrainEvent::ConfirmRequest(r)) => ui(UiEvent::Confirm {
                risk: confirm::classify(&r.summary),
                id: r.confirm_id,
                summary: r.summary,
                countdown_s: r.countdown_s,
            }),
            Some(BrainEvent::TaskUpdated(t)) => {
                if !task_started {
                    task_started = true;
                    ui(UiEvent::State {
                        state: "running",
                        detail: None,
                    });
                }
                if !t.title.is_empty() {
                    ui(UiEvent::Title { text: t.title.clone() });
                }
                match t.state.as_str() {
                    "done" => ended = Some("done"),
                    "stopped" => return Err("the brain stopped the task".into()),
                    _ => {}
                }
            }
            _ => {}
        }
        // New results become finished rows; new points move the companion.
        for r in &c.results[seen_results..] {
            if let Some(text) = lines.get(&r.cmd_id).and_then(|l| humanize::describe(l)) {
                let (text, ok) = if r.ok {
                    (text, true)
                } else {
                    (humanize::failure(r.error.as_deref().unwrap_or("")), false)
                };
                ui(UiEvent::Step {
                    id: r.cmd_id.clone(),
                    text,
                    ok: Some(ok),
                    secs: Some((r.at - last_at).max(0.0)),
                });
            }
            last_at = r.at;
        }
        seen_results = c.results.len();
        for (x, y) in c.pointed.drain(..) {
            point(x, y);
        }
        for s in &c.said[seen_said..] {
            ui(UiEvent::Say { text: s.clone() });
        }
        seen_said = c.said.len();
        let mut fatal: Option<String> = None;
        for line in &c.log[seen_log..] {
            if let Some(rest) = line.strip_prefix("brain error") {
                if !task_started && rest.trim_start().starts_with("audio") {
                    // "audio: No speech heard", "audio_busy: ...", a missing key:
                    // the words after the code are written for the person.
                    fatal = Some(
                        rest.split_once(':')
                            .map(|(_, m)| m.trim())
                            .unwrap_or("the speech could not be read")
                            .to_string(),
                    );
                    break;
                }
                ui(UiEvent::Notice {
                    text: format!("The brain reported an error{rest}"),
                });
            }
        }
        if let Some(why) = fatal {
            let _ = c.release_input();
            return Err(why);
        }
        seen_log = c.log.len();
        if !task_started && transcribing_until.is_some_and(|t| Instant::now() >= t) {
            let _ = c.release_input();
            return Err("Freefall did not get a task from that recording. Try again, or type it.".into());
        }
        if start.elapsed().saturating_sub(last_frame) >= Duration::from_secs(1) {
            c.capture_once()?;
            last_frame = start.elapsed();
        }
    }
    let released = c.release_input();
    if !released.is_empty() {
        ui(UiEvent::Notice {
            text: format!("Let go of {}", released.join(", ")),
        });
    }
    Ok(ended.unwrap_or("done"))
}
