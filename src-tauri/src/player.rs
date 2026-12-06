use crate::eq::{Eq, EqParams};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use serde::Serialize;
use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub enum Cmd {
    Play { path: String, duration_ms: i64, start_ms: i64 },
    SetNext { path: Option<String>, duration_ms: i64 },
    Pause,
    Resume,
    Seek(i64),
    Volume(f32),
    Stop,
}

#[derive(Serialize, Clone)]
struct State { playing: bool, pos_ms: i64, path: String }
#[derive(Serialize, Clone)]
struct Changed { path: String }

type Dec = Eq<Decoder<std::io::BufReader<File>>>;

fn open(path: &str, eq: &Arc<EqParams>) -> Option<Dec> {
    Some(Eq::new(Decoder::try_from(File::open(path).ok()?).ok()?, eq.clone()))
}

/// Identity of the current default output device ("" if none).
fn default_device_id() -> String {
    let host = rodio::cpal::default_host();
    host.default_output_device().and_then(|d| d.id().ok()).map(|i| format!("{i:?}")).unwrap_or_default()
}
fn device_exists(id: &str) -> bool {
    if id.is_empty() { return false; }
    rodio::cpal::default_host().output_devices().map(|mut it| it.any(|d| d.id().ok().map(|i| format!("{i:?}")).as_deref() == Some(id))).unwrap_or(false)
}

struct Out { _sink: MixerDeviceSink, player: Player, id: String, dead: Arc<AtomicBool> }

/// Open the current default device. `dead` flips to true if the stream reports an error (e.g. unplug).
fn open_out(vol: f32) -> Option<Out> {
    let dead = Arc::new(AtomicBool::new(false));
    let d2 = dead.clone();
    let id = default_device_id();
    let sink = DeviceSinkBuilder::from_default_device().ok()?.with_error_callback(move |_| d2.store(true, Ordering::SeqCst)).open_stream().ok()?;
    let player = Player::connect_new(sink.mixer());
    player.set_volume(vol);
    Some(Out { _sink: sink, player, id, dead })
}

pub fn spawn(app: AppHandle, eq: Arc<EqParams>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    std::thread::spawn(move || {
        let mut vol = 0.8f32;
        let mut out = open_out(vol);
        if out.is_none() { let _ = app.emit("audio-device", "No audio output device found. Plug in speakers or headphones."); }
        let mut cur_path = String::new();
        let mut cur_dur: i64 = 0;
        let mut next: Option<(String, i64)> = None;
        let mut queued_next = false;
        let mut last_len = 0usize;
        let mut was_playing = false;
        let mut paused_by_user = false;
        let mut last_check = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(Cmd::Play { path, duration_ms, start_ms }) => {
                    if out.is_none() { out = open_out(vol); }
                    match (&out, open(&path, &eq)) {
                        (Some(o), Some(d)) => {
                            o.player.clear();
                            o.player.append(d);
                            o.player.play();
                            if start_ms > 0 { let _ = o.player.try_seek(Duration::from_millis(start_ms as u64)); }
                            cur_path = path; cur_dur = duration_ms; queued_next = false; next = None;
                            last_len = 1; was_playing = true; paused_by_user = false;
                        }
                        (None, _) => { let _ = app.emit("audio-device", "No audio output device found."); }
                        _ => { let _ = app.emit("player-error", format!("Cannot play {path}")); let _ = app.emit("track-ended", ()); }
                    }
                }
                Ok(Cmd::SetNext { path, duration_ms }) => { if !queued_next { next = path.map(|p| (p, duration_ms)); } }
                Ok(Cmd::Pause) => { paused_by_user = true; if let Some(o) = &out { o.player.pause(); } }
                Ok(Cmd::Resume) => { paused_by_user = false; if let Some(o) = &out { o.player.play(); } }
                Ok(Cmd::Seek(ms)) => { if let Some(o) = &out { let _ = o.player.try_seek(Duration::from_millis(ms.max(0) as u64)); } }
                Ok(Cmd::Volume(v)) => { vol = v.clamp(0.0, 1.0); if let Some(o) = &out { o.player.set_volume(vol); } }
                Ok(Cmd::Stop) => { if let Some(o) = &out { o.player.clear(); } cur_path.clear(); was_playing = false; last_len = 0; queued_next = false; }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            // ---- audio device watchdog (about once a second) ----
            if last_check.elapsed() >= Duration::from_millis(1000) {
                last_check = Instant::now();
                let now_id = default_device_id();
                let broken = out.as_ref().map(|o| o.dead.load(Ordering::SeqCst)).unwrap_or(true);
                let changed = out.as_ref().map(|o| o.id != now_id).unwrap_or(false);
                if out.is_some() && (broken || changed) || (out.is_none() && !now_id.is_empty()) {
                    let (old_id, pos) = out.as_ref().map(|o| (o.id.clone(), o.player.get_pos())).unwrap_or_default();
                    // The device we were using is gone (unplugged / disabled) => pause like Spotify does.
                    let lost = out.is_some() && (broken || !device_exists(&old_id));
                    let was_active = !cur_path.is_empty() && !paused_by_user;
                    out = None; // drop the old stream before opening the new one
                    out = open_out(vol);
                    match &out {
                        Some(o) => {
                            if !cur_path.is_empty() {
                                if let Some(d) = open(&cur_path, &eq) {
                                    o.player.append(d);
                                    let _ = o.player.try_seek(pos);
                                    last_len = 1; queued_next = false;
                                    if lost { o.player.pause(); paused_by_user = true; } else { o.player.play(); }
                                }
                            }
                            let msg = if lost && was_active { "Audio device disconnected — paused" } else if lost { "Audio device disconnected" } else { "Switched audio output" };
                            let _ = app.emit("audio-device", msg);
                        }
                        None => { let _ = app.emit("audio-device", "No audio output device found."); }
                    }
                }
            }

            let Some(o) = &out else { continue };
            if cur_path.is_empty() { continue; }
            let player = &o.player;
            let pos = player.get_pos().as_millis() as i64;
            // Queue next track shortly before the end for gapless playback.
            if !queued_next && cur_dur > 0 && cur_dur - pos < 3000 {
                if let Some((p, d)) = next.take() {
                    if let Some(dec) = open(&p, &eq) { player.append(dec); queued_next = true; next = Some((p, d)); }
                }
            }
            let len = player.len();
            if len < last_len {
                if queued_next && len >= 1 {
                    let (p, d) = next.take().unwrap();
                    cur_path = p.clone(); cur_dur = d; queued_next = false;
                    let _ = app.emit("track-changed", Changed { path: p });
                } else if len == 0 {
                    cur_path.clear(); was_playing = false;
                    let _ = app.emit("track-ended", ());
                }
            }
            last_len = len;
            if !cur_path.is_empty() || was_playing {
                let _ = app.emit("player-state", State { playing: !player.is_paused(), pos_ms: pos, path: cur_path.clone() });
            }
        }
    });
    tx
}
