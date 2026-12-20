//! The brain: the bundled Python process the client talks to over loopback.
//! The app starts it when a task needs it and restarts it when the model or a
//! key changed, so a key saved in Settings applies to the next task.

use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use freefall_app_logic::providers::brain_args;
use freefall_app_logic::settings::Settings;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Default)]
pub struct Brain {
    running: Mutex<Option<(Child, String)>>,
}

fn answering(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

/// `brain\python\python.exe` next to the app (the installer lays it out so);
/// FREEFALL_PYTHON for a development checkout.
pub fn python(install_dir: &Path) -> Option<PathBuf> {
    let bundled = install_dir.join("brain").join("python").join("python.exe");
    if bundled.exists() {
        return Some(bundled);
    }
    std::env::var_os("FREEFALL_PYTHON")
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

impl Brain {
    /// Make sure a brain that matches `settings` and `env` answers on the port.
    pub fn ensure(
        &self,
        s: &Settings,
        env: Vec<(String, String)>,
        install_dir: &Path,
        log: &Path,
    ) -> Result<(), String> {
        let mut args = brain_args(s);
        // Which keys are present matters, their values never go in the label.
        let fingerprint = format!(
            "{args:?}{:?}",
            env.iter().map(|(k, v)| (k, v.len())).collect::<Vec<_>>()
        );
        let mut guard = self.running.lock().map_err(|_| "brain state poisoned")?;
        if let Some((child, label)) = guard.as_mut() {
            let alive = child.try_wait().map(|st| st.is_none()).unwrap_or(false);
            if alive && *label == fingerprint && answering(s.brain_port) {
                return Ok(());
            }
            let _ = child.kill();
            let _ = child.wait();
            *guard = None;
        }
        if answering(s.brain_port) {
            // Not ours (a brain started by hand): use it as it is.
            return Ok(());
        }
        let python = python(install_dir).ok_or(
            "the Freefall brain is not installed next to the app (brain\\python\\python.exe); reinstall Freefall",
        )?;
        if let Some(dir) = log.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let out = std::fs::File::create(log).map_err(|e| format!("brain log: {e}"))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(python);
        // -I: isolated, so user site-packages and PYTHONPATH cannot load code into the brain.
        cmd.args(["-I", "-B", "-m", "freefall.cli", "serve"])
            .args(args.drain(..));
        cmd.envs(env)
            .stdout(out)
            .stderr(err)
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let child = cmd.spawn().map_err(|e| format!("could not start the brain: {e}"))?;
        *guard = Some((child, fingerprint));
        drop(guard);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60) {
            if answering(s.brain_port) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(format!(
            "the brain did not answer within a minute; see {}",
            log.display()
        ))
    }

    pub fn stop(&self) {
        if let Ok(mut g) = self.running.lock()
            && let Some((mut child, _)) = g.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Brain {
    fn drop(&mut self) {
        self.stop();
    }
}
