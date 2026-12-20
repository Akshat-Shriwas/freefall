//! What the Windows app decides, without a window or the Windows API, so every
//! rule here is tested on any OS (`cargo test -p freefall-app-logic`).

pub mod audio;
pub mod confirm;
pub mod events;
pub mod hotkey;
pub mod humanize;
pub mod overlay;
pub mod providers;
pub mod settings;
pub mod speech;
