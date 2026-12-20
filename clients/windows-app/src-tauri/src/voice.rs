//! The microphone, while the talk key is held. Windows audio (WASAPI, through
//! cpal) runs on its own thread because a stream cannot move between threads;
//! every ~100 ms of sound is converted to what the brain takes (PCM16, 24 kHz,
//! mono) and handed to the task as `Cmd::Audio`.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, Stream, StreamConfig};
use freefall_app_logic::audio::{CHUNK_BYTES, MicConverter, from_i16, from_u16};

use crate::agent::Cmd;

const NO_ACCESS: &str = "Freefall cannot use the microphone. In Windows Settings open Privacy & security, then Microphone, and turn on Microphone access and Let desktop apps access your microphone.";

pub struct Recorder {
    stop: Sender<()>,
    join: Option<JoinHandle<()>>,
}

/// Send what is buffered, whatever its size (an odd byte never occurs: the
/// converter writes whole 16-bit samples).
fn flush(pending: &Mutex<Vec<u8>>, tx: &Sender<Cmd>) {
    if let Ok(mut p) = pending.lock()
        && !p.is_empty()
    {
        let _ = tx.send(Cmd::Audio(std::mem::take(&mut *p)));
    }
}

fn open<T: SizedSample + Send + 'static>(
    dev: &cpal::Device,
    cfg: &StreamConfig,
    to_f32: fn(&[T]) -> Vec<f32>,
    pending: Arc<Mutex<Vec<u8>>>,
    tx: Sender<Cmd>,
    level: impl Fn(f32) + Send + 'static,
) -> Result<Stream, String> {
    let mut conv = MicConverter::new(cfg.sample_rate.0, cfg.channels);
    let mut out = Vec::new();
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            out.clear();
            conv.push(&to_f32(data), &mut out);
            level(conv.take_peak());
            if let Ok(mut p) = pending.lock() {
                p.extend_from_slice(&out);
                if p.len() >= CHUNK_BYTES {
                    let _ = tx.send(Cmd::Audio(std::mem::take(&mut *p)));
                }
            }
        },
        |_| {},
        None,
    )
    .map_err(|e| match e {
        cpal::BuildStreamError::DeviceNotAvailable => NO_ACCESS.to_string(),
        other => format!("could not open the microphone: {other}"),
    })
}

fn build(
    tx: Sender<Cmd>,
    pending: Arc<Mutex<Vec<u8>>>,
    level: impl Fn(f32) + Send + 'static,
) -> Result<Stream, String> {
    let dev = cpal::default_host()
        .default_input_device()
        .ok_or("No microphone found. Plug one in, or choose one in Windows Sound settings.")?;
    let supported = dev.default_input_config().map_err(|_| NO_ACCESS.to_string())?;
    let cfg: StreamConfig = supported.config();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => open::<f32>(&dev, &cfg, |d| d.to_vec(), pending, tx, level)?,
        SampleFormat::I16 => open::<i16>(&dev, &cfg, from_i16, pending, tx, level)?,
        SampleFormat::U16 => open::<u16>(&dev, &cfg, from_u16, pending, tx, level)?,
        other => {
            return Err(format!(
                "the microphone uses a sample format Freefall cannot read ({other:?})"
            ));
        }
    };
    stream.play().map_err(|_| NO_ACCESS.to_string())?;
    Ok(stream)
}

impl Recorder {
    /// Start listening. Returns once the microphone is open (or why it is not).
    pub fn start(tx: Sender<Cmd>, level: impl Fn(f32) + Send + 'static) -> Result<Recorder, String> {
        let (stop, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let join = std::thread::Builder::new()
            .name("freefall-mic".into())
            .spawn(move || {
                let pending = Arc::new(Mutex::new(Vec::new()));
                match build(tx.clone(), pending.clone(), level) {
                    Ok(stream) => {
                        let _ = ready_tx.send(Ok(()));
                        let _ = stop_rx.recv();
                        drop(stream); // no more callbacks after this
                        flush(&pending, &tx);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Recorder { stop, join: Some(join) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the microphone did not open in time".into()),
        }
    }

    /// Stop listening and send the last of the audio before returning.
    pub fn stop(mut self) {
        let _ = self.stop.send(());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
