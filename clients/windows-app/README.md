# Freefall for Windows (desktop app)

A tray app for Windows 10/11 that does what the macOS app does: you ask, Freefall
looks at the screen, plans, and shows each step before it acts. It runs the
existing Windows client (`../windows`) and the Python brain; this crate only adds
the app around them.

## What is here

| Piece | Where | Notes |
|---|---|---|
| Tray icon, popover (Mica, light/dark), Esc/Stop | `src-tauri/src/lib.rs`, `ui/` | Opens from the tray or a global shortcut (default Ctrl+Alt+Space) |
| Modes: Dry-run, Background, Guide, **Drive** | `ui/app.js`, `lib.rs` | Dry-run is the default. Drive starts only after a consent dialog, and the backend refuses it without that consent |
| **Talk to it**: hold the shortcut (or click the mic) and speak | `voice.rs`, `agent.rs`, core `send_audio` | The microphone opens on key down (WASAPI), audio goes to the brain as 24 kHz PCM16, and the brain transcribes and starts the task. A tap under a quarter of a second just opens the popover. Drive by voice works only after you confirmed Drive once by typing |
| On-device speech models | `speech.rs`, `ui/` | Whisper (Hindi, English, 90+ languages) or Parakeet run on this PC through the brain's ONNX runtime; Settings downloads them with a progress bar |
| Live step timeline, spoken replies | `agent.rs`, `ui/` | Replies use the Windows voices through the web view |
| Confirm dialog for send / delete / pay | `core` `ConfirmPolicy::Ask`, `ui/` | Deny is focused; Allow waits 0.7 s; the brain denies when its countdown ends |
| On-screen companion | `overlay.rs`, `ui/overlay.*` | One click-through window per monitor, exact on mixed-DPI setups, excluded from screen capture |
| API keys | `winutil.rs` | Windows Credential Manager (DPAPI). Never written to a file |
| Brain process | `brain.rs` | Loopback only; restarted when the model or a key changes |
| Administrator awareness | `winutil.rs` | Warns when the window in front runs elevated (Windows blocks input to it) |
| Decisions that need no window | `logic/` | Settings, shortcut rules, step wording, overlay maths, risk wording: 20 tests on any OS |

## Install (for users)

Run `Freefall-<version>-x64-setup.exe`. It installs for your account only
(`%LOCALAPPDATA%\Freefall`), needs no administrator rights, adds a Start menu
entry and an uninstaller, and brings its own Python brain, so nothing else has
to be installed. Windows 10 without the WebView2 runtime downloads it during
setup (Windows 11 has it).

The installer is not code-signed yet, so Windows SmartScreen says "Windows
protected your PC": choose **More info**, then **Run anyway**. The first spoken
task downloads the speech model you picked in Settings (Whisper small by default).

## Build the installer

No Windows toolchain needed: push the repo to GitHub, open **Actions**, choose
**windows-app**, **Run workflow**, and download `freefall-windows-installer`
from the finished run. The job builds the installer on a Windows runner, then
installs it there, checks the app and the brain, starts the app, and uninstalls
it (`packaging/check-installer.ps1`), so a download means that run passed.

On your own Windows PC (Rust, Visual Studio Build Tools, Python 3.13, `cargo
install tauri-cli --version "^2" --locked`):

```powershell
pwsh clients/windows-app/packaging/build-installer.ps1 -HostPython python
# clients\windows-app\packaging\out\Freefall-0.2.0-x64-setup.exe (+ .sha256)
pwsh clients/windows-app/packaging/check-installer.ps1 -Setup <that file>
```

It reuses the locked brain build of the MSI (`build-msi.ps1 -BrainOnly`: the
python.org Python with its SHA-256 pinned, hashed wheels, the speech engine
included), adds Microsoft's C++ runtime files for the speech engine, and links
the app with a static C runtime.

## Build (on Windows)

Needs Rust 1.85+, the Visual Studio Build Tools (C++), and the WebView2 runtime
(already on Windows 11).

```powershell
cargo install tauri-cli --version "^2" --locked
cd clients\windows-app
$env:FREEFALL_PYTHON = "C:\path\to\python.exe"   # a Python with Freefall installed: pip install -e "..\..[local-stt]"
cargo tauri dev
cargo tauri build        # NSIS + MSI in target\release\bundle
```

In an installed copy the brain is expected at `brain\python\python.exe` next to
`freefall.exe`, the layout `../windows/packaging` already produces.

## Checked from Linux

```sh
cargo test -p freefall-app-logic
cargo check --target x86_64-pc-windows-msvc -p freefall-app
cargo clippy --target x86_64-pc-windows-msvc -p freefall-app -p freefall-app-logic --all-targets -- -D warnings
```

## Status: not run on Windows yet

Everything above compiles and the decisions are tested, but **no line of the
Windows code (`win` backends, hooks, SendInput, tray, overlay) has run on a real
desktop**, exactly like the client crate it builds on (see `../windows/README.md`).
The Drive fixes listed in `core/src/runner.rs` (held keys on Esc twice, takeover
while a batch runs, Private-mode refusals) still need that first real run. Treat
Drive as experimental and try Dry-run first.

Voice: the audio path is verified end to end against the real Python brain (a
loud tone sent as PCM16 chunks becomes a task; silence is reported as "No speech
heard"), and the resampler is unit tested. What has **not** been run is the
microphone itself (cpal/WASAPI), the global-shortcut key-up detection, and the
first model download on Windows. Spoken pointer position ("click here") is not
sent yet.

Installer: its scripts parse and the Tauri config merges and resolves the `brain`
resource (checked by the Tauri build script), but the installer has **not** been
built or run on Windows yet; the workflow above is the first real run.

Not built yet: Live mode, auto-update, code signing.
