//! Freefall for Windows: a tray app. The popover is the main window, one
//! transparent window per monitor draws the companion, and each task runs on
//! its own thread through the Windows client in `freefall-windows`.

mod agent;
mod brain;
mod overlay;
mod speech;
mod voice;
mod winutil;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use freefall_app_logic::events::UiEvent;
use freefall_app_logic::hotkey;
use freefall_app_logic::providers::{self, VENDORS, Vendor, brain_env};
use freefall_app_logic::settings::{self, Settings};
use freefall_client_core::protocol::Mode;
use serde::Serialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use agent::{Cmd, Input};
use voice::Recorder;

struct AppState {
    settings: Mutex<Settings>,
    path: PathBuf,
    damaged: bool,
    brain: brain::Brain,
    task: Mutex<Option<Sender<Cmd>>>,
    confirm_open: Mutex<bool>,
    hidden_at: Mutex<Option<Instant>>,
    voice: Mutex<Option<VoiceState>>,
    voice_id: AtomicU64,
    /// Set when the person said yes to Drive in the consent dialog (this run
    /// of the app only). A spoken task may use Drive only after that.
    drive_ok: AtomicBool,
    installing: AtomicBool,
}

/// A hold-to-talk in progress: the microphone is open from the key press; the
/// task starts once the key has been down long enough not to be a tap.
struct VoiceState {
    id: u64,
    recorder: Option<Recorder>,
    tx: Sender<Cmd>,
    rx: Option<Receiver<Cmd>>,
    pressed: Instant,
    from_button: bool,
    spawned: bool,
}

/// Down for less than this is a tap (opens the popover); longer is talking.
const TAP: Duration = Duration::from_millis(250);

// ---- the popover -----------------------------------------------------------

/// Bottom-right of the work area of the monitor the pointer is on (above the
/// taskbar, next to the tray), where Windows 11 flyouts open.
fn place(app: &AppHandle, w: &WebviewWindow) {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let (Some(m), Ok(size)) = (monitor, w.outer_size()) else {
        return;
    };
    let wa = m.work_area();
    let margin = (12.0 * m.scale_factor()) as i32;
    let x = wa.position.x + wa.size.width as i32 - size.width as i32 - margin;
    let y = wa.position.y + wa.size.height as i32 - size.height as i32 - margin;
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

fn show_popover(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        place(app, &w);
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit_to("main", "focus-input", ());
    }
}

fn toggle_popover(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let state = app.state::<AppState>();
    // Clicking the tray icon blurs the popover first (hiding it); without this
    // the same click would show it again at once.
    let just_hidden = state
        .hidden_at
        .lock()
        .ok()
        .and_then(|g| *g)
        .is_some_and(|t| t.elapsed() < Duration::from_millis(350));
    if w.is_visible().unwrap_or(false) || just_hidden {
        let _ = w.hide();
    } else {
        show_popover(app);
    }
}

fn set_tooltip(app: &AppHandle, text: &str) {
    if let Some(t) = app.tray_by_id("main") {
        let _ = t.set_tooltip(Some(text));
    }
}

// ---- commands --------------------------------------------------------------

#[derive(Serialize)]
struct StateDto {
    settings: Settings,
    vendors: &'static [Vendor],
    speech_models: &'static [(&'static str, &'static str)],
    keys: HashMap<&'static str, bool>,
    disclosure: String,
    damaged: bool,
    elevated: bool,
    running: bool,
    version: &'static str,
}

fn dto(state: &AppState) -> StateDto {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    StateDto {
        disclosure: providers::disclosure(&settings),
        keys: VENDORS
            .iter()
            .filter(|v| v.env.is_some())
            .map(|v| (v.id, winutil::get_key(v.id).is_some()))
            .collect(),
        vendors: VENDORS,
        speech_models: providers::ON_DEVICE_STT,
        settings,
        damaged: state.damaged,
        elevated: winutil::self_elevated(),
        running: state.task.lock().map(|t| t.is_some()).unwrap_or(false),
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[tauri::command]
fn get_state(state: State<AppState>) -> StateDto {
    dto(&state)
}

fn register_hotkey(app: &AppHandle, display: &str) -> Result<(), String> {
    let accelerator = hotkey::parse(display)?;
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    gs.register(accelerator.as_str())
        .map_err(|e| format!("{display} is taken by Windows or another app ({e}); pick another shortcut"))
}

#[tauri::command]
fn save_settings(app: AppHandle, state: State<AppState>, new: Settings) -> Result<StateDto, String> {
    new.validate()?;
    let old = state.settings.lock().map_err(|_| "settings are locked")?.clone();
    if new.hotkey != old.hotkey {
        if let Err(e) = register_hotkey(&app, &new.hotkey) {
            let _ = register_hotkey(&app, &old.hotkey);
            return Err(e);
        }
    }
    settings::save(&state.path, &new)?;
    if new.launch_at_login != old.launch_at_login {
        let auto = app.autolaunch();
        let r = if new.launch_at_login {
            auto.enable()
        } else {
            auto.disable()
        };
        r.map_err(|e| format!("could not change start with Windows: {e}"))?;
    }
    *state.settings.lock().map_err(|_| "settings are locked")? = new;
    Ok(dto(&state))
}

#[tauri::command]
fn set_key(state: State<AppState>, vendor: String, key: String) -> Result<StateDto, String> {
    if !VENDORS.iter().any(|v| v.id == vendor && v.env.is_some()) {
        return Err(format!("{vendor} does not use a key"));
    }
    winutil::set_key(&vendor, &key)?;
    Ok(dto(&state))
}

#[tauri::command]
fn clear_key(state: State<AppState>, vendor: String) -> Result<StateDto, String> {
    if winutil::get_key(&vendor).is_some() {
        winutil::delete_key(&vendor)?;
    }
    Ok(dto(&state))
}

/// Clears the task slot, the microphone and the companion however the task
/// thread ends, a panic included, so a crashed task never leaves the app
/// "running" or the microphone open.
struct Slot(AppHandle);

impl Drop for Slot {
    fn drop(&mut self) {
        let state = self.0.state::<AppState>();
        if let Ok(mut t) = state.task.lock() {
            *t = None;
        }
        let open = state.voice.lock().ok().and_then(|mut v| v.take());
        if let Some(r) = open.and_then(|v| v.recorder) {
            r.stop();
        }
        overlay::show(&self.0, false);
        set_tooltip(&self.0, "Freefall");
    }
}

/// Run one task on its own thread, for typed words or for the microphone.
fn spawn_task(app: &AppHandle, input: Input, mode: Mode, rx: Receiver<Cmd>) -> Result<(), String> {
    let s = app
        .state::<AppState>()
        .settings
        .lock()
        .map_err(|_| "settings are locked")?
        .clone();
    let voice = matches!(input, Input::Voice);
    let acting = !matches!(mode, Mode::DryRun);
    if acting {
        // Keys and clicks go to the window in front: it must not be this one.
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.hide();
        }
    }
    let app2 = app.clone();
    std::thread::Builder::new()
        .name("freefall-task".into())
        .spawn(move || {
            let _slot = Slot(app2.clone());
            let ui = |e: UiEvent| {
                match &e {
                    UiEvent::Confirm { .. } => {
                        if let Ok(mut c) = app2.state::<AppState>().confirm_open.lock() {
                            *c = true;
                        }
                        show_popover(&app2);
                    }
                    UiEvent::Step { text, ok: None, .. } => overlay::note(&app2, text),
                    UiEvent::Say { text } | UiEvent::Label { text } => overlay::note(&app2, text),
                    UiEvent::State { state: "listening", .. } => overlay::note(&app2, "Listening…"),
                    UiEvent::State { state: "transcribing", .. } => overlay::note(&app2, "Transcribing…"),
                    _ => {}
                }
                let _ = app2.emit_to("main", "agent", &e);
            };
            if !voice {
                ui(UiEvent::State { state: "starting", detail: None });
            }
            set_tooltip(&app2, "Freefall is working. Press Esc twice to stop.");
            let st = app2.state::<AppState>();
            let env = brain_env(&s, winutil::get_key);
            let install_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
            let log = app2.path().app_local_data_dir().unwrap_or_default().join("brain.log");
            if let Err(e) = st.brain.ensure(&s, env, &install_dir, &log) {
                ui(UiEvent::State { state: "failed", detail: Some(e) });
                return;
            }
            if acting || voice {
                overlay::show(&app2, true);
            }
            if acting {
                std::thread::sleep(Duration::from_millis(350)); // focus leaves the popover
                if winutil::foreground_elevated() && !winutil::self_elevated() {
                    ui(UiEvent::Notice {
                        text: "The window in front runs as administrator. Windows blocks clicks and keys sent to it, and Esc twice may not reach Freefall there. Close it or run Freefall as administrator.".into(),
                    });
                }
            }
            let task = agent::Task {
                input,
                mode,
                private_app: s.private_app.clone(),
                brain_url: s.brain_url(),
                seconds: 600,
            };
            let point = |x: f64, y: f64| overlay::point(&app2, x, y);
            let outcome = agent::run(&task, &rx, &ui, &point);
            if let Ok(mut c) = st.confirm_open.lock() {
                *c = false;
            }
            match outcome {
                Ok(state) => ui(UiEvent::State { state: if state == "done" { "done" } else { "stopped" }, detail: None }),
                Err(e) => ui(UiEvent::State { state: "failed", detail: Some(e) }),
            }
            if acting || voice {
                show_popover(&app2);
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn run_task(app: AppHandle, state: State<AppState>, text: String, mode: String, consent: bool) -> Result<(), String> {
    let text = text.trim().to_string();
    if text.is_empty() || text.chars().count() > 2000 {
        return Err("Describe the task in a sentence or two.".into());
    }
    let mode = Mode::parse(&mode).ok_or("unknown mode")?;
    // The one place Drive starts from typed words: only after the consent dialog said yes.
    if mode == Mode::Drive && !consent {
        return Err("Drive mode needs your confirmation first.".into());
    }
    let (tx, rx) = mpsc::channel::<Cmd>();
    {
        let mut slot = state.task.lock().map_err(|_| "task state is locked")?;
        if slot.is_some() {
            return Err("A task is already running. Stop it first.".into());
        }
        *slot = Some(tx);
    }
    if mode == Mode::Drive {
        state.drive_ok.store(true, Ordering::SeqCst);
    }
    spawn_task(&app, Input::Text(text), mode, rx).inspect_err(|_| {
        if let Ok(mut slot) = state.task.lock() {
            *slot = None;
        }
    })
}

// ---- talking ---------------------------------------------------------------

fn tell(app: &AppHandle, text: &str, bad: bool) {
    let _ = app.emit_to("main", "agent", &UiEvent::Notice { text: text.into() });
    if bad {
        show_popover(app);
    }
}

/// The talk key went down (or the mic button was clicked): open the
/// microphone now, so the first word is not lost, and start the task once it
/// is clear this is not just a tap.
fn voice_press(app: &AppHandle, from_button: bool) {
    let state = app.state::<AppState>();
    if state.voice.lock().map(|v| v.is_some()).unwrap_or(true) {
        return; // the key repeats while held
    }
    let s = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let mode = Mode::parse(&s.mode).unwrap_or(Mode::DryRun);
    if mode == Mode::Drive && !state.drive_ok.load(Ordering::SeqCst) {
        return tell(
            app,
            "To talk in Drive mode, start one Drive task by typing first and confirm it. Freefall then takes spoken tasks in Drive until you quit it.",
            true,
        );
    }
    let (tx, rx) = mpsc::channel::<Cmd>();
    {
        let Ok(mut slot) = state.task.lock() else { return };
        if slot.is_some() {
            return tell(app, "A task is already running. Stop it first.", false);
        }
        *slot = Some(tx.clone());
    }
    let ticks = std::sync::atomic::AtomicU32::new(0);
    let meter = app.clone();
    let level = move |peak: f32| {
        // ~100 callbacks a second; the meter needs about 20.
        if ticks.fetch_add(1, Ordering::Relaxed) % 5 == 0 {
            let _ = meter.emit("mic-level", peak);
        }
    };
    let recorder = match Recorder::start(tx.clone(), level) {
        Ok(r) => r,
        Err(e) => {
            if let Ok(mut slot) = state.task.lock() {
                *slot = None;
            }
            return tell(app, &e, true);
        }
    };
    let id = state.voice_id.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut v) = state.voice.lock() {
        *v = Some(VoiceState {
            id,
            recorder: Some(recorder),
            tx,
            rx: Some(rx),
            pressed: Instant::now(),
            from_button,
            spawned: false,
        });
    }
    let app2 = app.clone();
    std::thread::spawn(move || {
        if !from_button {
            std::thread::sleep(TAP);
        }
        begin_listening(&app2, id);
    });
}

/// The key stayed down: this is a spoken task. Show that Freefall listens and
/// start the task thread, which connects while the person keeps talking (the
/// audio waits in its queue).
fn begin_listening(app: &AppHandle, id: u64) {
    let state = app.state::<AppState>();
    let rx = {
        let Ok(mut v) = state.voice.lock() else { return };
        let Some(vs) = v.as_mut().filter(|vs| vs.id == id && !vs.spawned) else {
            return;
        };
        vs.spawned = true;
        vs.rx.take()
    };
    let Some(rx) = rx else { return };
    let mode = state
        .settings
        .lock()
        .ok()
        .and_then(|s| Mode::parse(&s.mode))
        .unwrap_or(Mode::DryRun);
    overlay::show(app, true);
    overlay::note(app, "Listening…");
    let _ = app.emit_to(
        "main",
        "agent",
        &UiEvent::State {
            state: "listening",
            detail: None,
        },
    );
    if let Err(e) = spawn_task(app, Input::Voice, mode, rx) {
        cancel_voice(app);
        return tell(app, &e, true);
    }
    // Stay inside what the brain transcribes in one go.
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(freefall_app_logic::audio::MAX_TALK_SECS));
        voice_release(&app2, Some(id));
    });
}

/// The talk key came up: stop the microphone, then either it was a tap (open
/// the popover) or the brain gets the end of the recording.
fn voice_release(app: &AppHandle, only: Option<u64>) {
    let state = app.state::<AppState>();
    let vs = {
        let Ok(mut v) = state.voice.lock() else { return };
        match v.take() {
            Some(vs) if only.is_none_or(|id| id == vs.id) => vs,
            other => {
                *v = other;
                return;
            }
        }
    };
    if let Some(r) = vs.recorder {
        r.stop(); // sends the last of the audio first
    }
    if vs.spawned {
        let _ = vs.tx.send(Cmd::AudioEnd);
        return;
    }
    // Released before it was a spoken task: nothing was started.
    if let Ok(mut slot) = state.task.lock() {
        *slot = None;
    }
    if !vs.from_button && vs.pressed.elapsed() < TAP * 2 {
        toggle_popover(app);
    }
}

/// Stop listening and throw the recording away. True if a talk was in progress.
fn cancel_voice(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let Some(vs) = state.voice.lock().ok().and_then(|mut v| v.take()) else {
        return false;
    };
    if let Some(r) = vs.recorder {
        r.stop();
    }
    if vs.spawned {
        let _ = vs.tx.send(Cmd::Stop);
    } else if let Ok(mut slot) = state.task.lock() {
        *slot = None;
    }
    true
}

#[tauri::command]
fn voice_toggle(app: AppHandle) {
    let listening = app
        .state::<AppState>()
        .voice
        .lock()
        .map(|v| v.is_some())
        .unwrap_or(false);
    if listening {
        voice_release(&app, None);
    } else {
        voice_press(&app, true);
    }
}

fn send(state: &AppState, cmd: Cmd) {
    if let Ok(t) = state.task.lock()
        && let Some(tx) = t.as_ref()
    {
        let _ = tx.send(cmd);
    }
}

fn stop_everything(app: &AppHandle) {
    if !cancel_voice(app) {
        send(&app.state::<AppState>(), Cmd::Stop);
    }
}

#[tauri::command]
fn stop_task(app: AppHandle) {
    stop_everything(&app);
}

#[tauri::command]
fn answer_confirm(state: State<AppState>, id: String, approved: bool) {
    if let Ok(mut c) = state.confirm_open.lock() {
        *c = false;
    }
    send(&state, Cmd::Confirm { id, approved });
}

// ---- on-device speech models ------------------------------------------------

fn brain_python() -> Result<PathBuf, String> {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default();
    brain::python(&dir).ok_or_else(|| "the Freefall brain is not installed next to the app".to_string())
}

#[tauri::command]
fn speech_status(app: AppHandle) -> Result<(), String> {
    let python = brain_python()?;
    std::thread::spawn(move || speech::run(&app, &python, "status", None));
    Ok(())
}

#[tauri::command]
fn speech_install(app: AppHandle, state: State<AppState>, model: String) -> Result<(), String> {
    if !providers::ON_DEVICE_STT.iter().any(|(m, _)| *m == model) {
        return Err(format!("{model} is not a speech model Freefall can download"));
    }
    let python = brain_python()?;
    if state.installing.swap(true, Ordering::SeqCst) {
        return Err("A speech model is already downloading.".into());
    }
    std::thread::spawn(move || {
        speech::run(&app, &python, "install", Some(&model));
        app.state::<AppState>().installing.store(false, Ordering::SeqCst);
    });
    Ok(())
}

#[tauri::command]
fn hide_popover(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

#[tauri::command]
fn quit(app: AppHandle) {
    cancel_voice(&app);
    app.state::<AppState>().brain.stop();
    app.exit(0);
}

// ---- the app ---------------------------------------------------------------

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_popover(app)))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--background"]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| match event.state() {
                    ShortcutState::Pressed => voice_press(app, false),
                    ShortcutState::Released => voice_release(app, None),
                })
                .build(),
        )
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            let state = window.app_handle().state::<AppState>();
            match event {
                WindowEvent::Focused(false) => {
                    // A question waiting for the person keeps the popover open.
                    if !state.confirm_open.lock().map(|c| *c).unwrap_or(false) {
                        if let Ok(mut h) = state.hidden_at.lock() {
                            *h = Some(Instant::now());
                        }
                        let _ = window.hide();
                    }
                }
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_settings,
            set_key,
            clear_key,
            run_task,
            stop_task,
            answer_confirm,
            hide_popover,
            quit,
            voice_toggle,
            speech_status,
            speech_install
        ])
        .setup(|app| {
            let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
            let path = dir.join("settings.json");
            let (s, damaged) = settings::load(&path);
            let first_run = !s.onboarded;
            let hotkey_text = s.hotkey.clone();
            app.manage(AppState {
                settings: Mutex::new(s),
                path,
                damaged,
                brain: brain::Brain::default(),
                task: Mutex::new(None),
                confirm_open: Mutex::new(false),
                hidden_at: Mutex::new(None),
                voice: Mutex::new(None),
                voice_id: AtomicU64::new(0),
                drive_ok: AtomicBool::new(false),
                installing: AtomicBool::new(false),
            });
            let handle = app.handle().clone();
            if let Some(w) = app.get_webview_window("main") {
                overlay::exclude_from_capture(&w);
            }
            if let Err(e) = register_hotkey(&handle, &hotkey_text) {
                let _ = app.emit_to("main", "agent", &UiEvent::Notice { text: e });
            }
            overlay::build(&handle)?;

            let open = MenuItem::with_id(app, "open", "Open Freefall", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "Stop the task", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit Freefall", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &stop, &PredefinedMenuItem::separator(app)?, &quit_item])?;
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().ok_or("no app icon")?.clone())
                .tooltip("Freefall")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_popover(app),
                    "stop" => stop_everything(app),
                    "quit" => {
                        cancel_voice(app);
                        app.state::<AppState>().brain.stop();
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_popover(tray.app_handle());
                    }
                })
                .build(app)?;

            // Started with Windows: stay in the tray. First run: say hello.
            if first_run || !std::env::args().any(|a| a == "--background") {
                show_popover(&handle);
            }
            Ok(())
        });
    builder
        .run(tauri::generate_context!())
        .expect("error while running Freefall");
}
