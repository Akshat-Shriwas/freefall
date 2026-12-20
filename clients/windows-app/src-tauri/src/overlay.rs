//! The on-screen companion: one transparent, click-through window per monitor.
//! Windows draws nothing into them that the agent could mistake for the
//! screen, because they are excluded from capture.

use freefall_app_logic::overlay::{Monitor, locate};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};

pub fn label(i: usize) -> String {
    format!("overlay-{i}")
}

/// Keep a window out of screen capture (Windows 10 2004 and later), so the
/// agent never reads its own companion, and the popover never leaves the PC.
pub fn exclude_from_capture(w: &tauri::WebviewWindow) {
    if let Ok(hwnd) = w.hwnd() {
        // SAFETY: the handle belongs to a live window of this process.
        let _ = unsafe { SetWindowDisplayAffinity(HWND(hwnd.0), WDA_EXCLUDEFROMCAPTURE) };
    }
}

pub fn monitors(app: &AppHandle) -> Vec<Monitor> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| Monitor {
            x: m.position().x,
            y: m.position().y,
            w: m.size().width,
            h: m.size().height,
            scale: m.scale_factor(),
        })
        .collect()
}

/// (Re)build one overlay per monitor, hidden until a task starts.
pub fn build(app: &AppHandle) -> Result<(), String> {
    for (i, m) in monitors(app).iter().enumerate() {
        let l = label(i);
        if let Some(old) = app.get_webview_window(&l) {
            let _ = old.close();
        }
        let w = WebviewWindowBuilder::new(app, &l, WebviewUrl::App("overlay.html".into()))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
        let _ = w.set_position(PhysicalPosition::new(m.x, m.y));
        let _ = w.set_size(PhysicalSize::new(m.w, m.h));
        let _ = w.set_ignore_cursor_events(true);
        exclude_from_capture(&w);
    }
    Ok(())
}

pub fn show(app: &AppHandle, on: bool) {
    for i in 0..monitors(app).len() {
        if let Some(w) = app.get_webview_window(&label(i)) {
            let _ = if on { w.show() } else { w.hide() };
            // A window shown on top can take focus; the companion never may.
            let _ = w.set_ignore_cursor_events(true);
        }
    }
}

/// Fly the companion to a global physical point.
pub fn point(app: &AppHandle, x: f64, y: f64) {
    if let Some(l) = locate(x, y, &monitors(app)) {
        let _ = app.emit_to(label(l.monitor), "companion-point", l);
    }
}

/// What the agent is doing, in words, near the companion. Shown on the
/// monitor that holds the taskbar.
pub fn note(app: &AppHandle, text: &str) {
    let primary = app.primary_monitor().ok().flatten();
    let ms = monitors(app);
    let i = primary
        .and_then(|p| ms.iter().position(|m| m.x == p.position().x && m.y == p.position().y))
        .unwrap_or(0);
    let _ = app.emit_to(label(i), "companion-note", text);
}
