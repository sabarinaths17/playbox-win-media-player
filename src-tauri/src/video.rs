use crate::db;
use regex::Regex;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use walkdir::WalkDir;

const VEXTS: &[&str] = &["mkv", "mp4", "avi", "mov", "webm", "m4v", "wmv", "ts", "flv", "mpg", "mpeg"];

fn hash(s: &str) -> String { let mut h = DefaultHasher::new(); s.to_lowercase().hash(&mut h); format!("{:016x}", h.finish()) }

fn clean(s: &str) -> String {
    let s = s.replace(['.', '_'], " ");
    let s = s.trim_matches(|c: char| c == '-' || c == ' ' || c == '(' || c == '[').to_string();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub struct Parsed { pub kind: &'static str, pub title: String, pub show: String, pub season: i64, pub episode: i64, pub year: i64 }

pub fn parse_name(path: &Path) -> Parsed {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let quality = Regex::new(r"(?i)[\s._\-\[(](2160p|1080p|720p|480p|4k|bluray|blu-ray|brrip|bdrip|web-?dl|webrip|hdtv|dvdrip|x264|x265|h\.?264|h\.?265|hevc|remux|10bit)\b.*$").unwrap();
    let se = Regex::new(r"(?i)(?:^|[\s._\-\[(])s(\d{1,2})[\s._-]?e(\d{1,3})(?:\b|[\s._\-\])])|(?:^|[\s._\-\[(])(\d{1,2})x(\d{2,3})\b").unwrap();
    let year_re = Regex::new(r"[\s._\-\[(]((?:19|20)\d{2})(?:[\s._\-\])]|$)").unwrap();
    if let Some(c) = se.captures(&stem) {
        let (season, episode): (i64, i64) = if let Some(s) = c.get(1) {
            (s.as_str().parse().unwrap_or(1), c.get(2).unwrap().as_str().parse().unwrap_or(0))
        } else { (c.get(3).unwrap().as_str().parse().unwrap_or(1), c.get(4).unwrap().as_str().parse().unwrap_or(0)) };
        let m = c.get(0).unwrap();
        let mut show = clean(&stem[..m.start()]);
        if show.is_empty() {
            let season_dir = Regex::new(r"(?i)^(season\s*\d+|s\d+|specials)$").unwrap();
            let parent = path.parent();
            let pn = parent.and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            show = if season_dir.is_match(&pn) {
                parent.and_then(|p| p.parent()).and_then(|p| p.file_name()).map(|s| clean(&s.to_string_lossy())).unwrap_or_default()
            } else { clean(&pn) };
        }
        if show.is_empty() { show = "Unknown show".into(); }
        let rest = quality.replace(&stem[m.end().min(stem.len())..], "").to_string();
        let mut title = clean(&rest);
        if title.is_empty() { title = format!("Episode {episode}"); }
        return Parsed { kind: "episode", title, show, season, episode, year: 0 };
    }
    let mut year = 0; let mut name = stem.clone();
    let date_after = Regex::new(r"^[\s._-]\d{2}[\s._-]\d{2}").unwrap();
    for c in year_re.captures_iter(&stem) {
        let g = c.get(1).unwrap();
        // "Screen Recording 2025-05-10 094908" is a date, not a release year
        if date_after.is_match(&stem[g.end()..]) { continue; }
        year = g.as_str().parse().unwrap_or(0); name = stem[..c.get(0).unwrap().start()].to_string(); break;
    }
    let name = quality.replace(&name, "").to_string();
    let mut title = clean(&name);
    if title.is_empty() { title = clean(&stem); }
    Parsed { kind: "movie", title, show: String::new(), season: 0, episode: 0, year }
}

#[derive(Serialize, Clone)]
struct Progress { done: usize, total: usize, finished: bool }

pub fn scan(app: &AppHandle, conn: &Connection, folders: &[String]) {
    let known = db::known_video_mtimes(conn).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![];
    for f in folders {
        for e in WalkDir::new(f).follow_links(true).into_iter().flatten() {
            if !e.file_type().is_file() { continue; }
            let ok = e.path().extension().and_then(|x| x.to_str()).map(|x| VEXTS.contains(&x.to_lowercase().as_str())).unwrap_or(false);
            if !ok { continue; }
            let key = e.path().to_string_lossy().to_string();
            let mtime = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            seen.insert(key.clone());
            if known.get(&key) != Some(&mtime) { todo.push((e.path().to_path_buf(), mtime)); }
        }
    }
    for (p, _) in known.iter() {
        if !seen.contains(p) && folders.iter().any(|f| p.starts_with(f.as_str())) { let _ = conn.execute("DELETE FROM videos WHERE path=?1", [p]); }
    }
    let total = todo.len();
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let _ = conn.execute_batch("BEGIN");
    for (i, (p, m)) in todo.iter().enumerate() {
        let pr = parse_name(p);
        let pk = if pr.kind == "episode" { format!("s{}", hash(&pr.show)) } else { format!("v{}", hash(&p.to_string_lossy())) };
        let _ = conn.execute(
            "INSERT INTO videos(path,title,show,season,episode,year,kind,pk,mtime,added) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(path) DO UPDATE SET title=?2,show=?3,season=?4,episode=?5,year=?6,kind=?7,pk=?8,mtime=?9",
            params![p.to_string_lossy(), pr.title, pr.show, pr.season, pr.episode, pr.year, pr.kind, pk, m, now],
        );
        if i % 25 == 0 { let _ = app.emit("vscan-progress", Progress { done: i, total, finished: false }); }
    }
    let _ = conn.execute_batch("COMMIT");
    let _ = app.emit("vscan-progress", Progress { done: total, total, finished: true });
}

/// Local poster: sidecar image next to the file (or in the show folder), resized to 420px.
pub fn make_poster(video_path: &str) -> Option<Vec<u8>> {
    let p = Path::new(video_path);
    let stem = p.file_stem()?.to_string_lossy().to_string();
    let mut dirs = vec![p.parent()?];
    if let Some(pp) = p.parent()?.parent() { dirs.push(pp); }
    let mut raw = None;
    'o: for d in dirs {
        for n in [format!("{stem}.jpg"), format!("{stem}-poster.jpg"), format!("{stem}.png"), "poster.jpg".into(), "folder.jpg".into(), "cover.jpg".into(), "poster.png".into(), "folder.png".into()] {
            if let Ok(b) = std::fs::read(d.join(&n)) { raw = Some(b); break 'o; }
        }
    }
    let img = image::load_from_memory(&raw?).ok()?;
    let img = img.resize(420, 630, image::imageops::FilterType::Triangle).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&img).ok()?;
    Some(out.into_inner())
}

static THUMB_LOCK: Mutex<()> = Mutex::new(());

/// Grab a frame ~10% into the video with a headless mpv. Returns (jpeg 480px wide, duration_ms).
pub fn make_thumb(video_path: &str) -> Option<(Vec<u8>, i64)> {
    let _g = THUMB_LOCK.lock().ok()?;
    let tmp = std::env::temp_dir().join(format!("playbox-thumb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).ok()?;
    let m = crate::mpv::Mpv::new_thumb(&tmp.to_string_lossy()).ok()?;
    let (mut dur_ms, mut loaded) = (0i64, false);
    m.cmd(&["loadfile", video_path, "replace", "-1", "start=10%"]);
    let t0 = std::time::Instant::now();
    loop {
        let ev = m.wait_for(0.1);
        if !loaded { if let Some(d) = m.get("duration").and_then(|d| d.parse::<f64>().ok()) { dur_ms = (d * 1000.0) as i64; loaded = true; } }
        if ev == crate::mpv::EV_END_FILE || ev == crate::mpv::EV_SHUTDOWN || t0.elapsed() > Duration::from_secs(12) { break; }
    }
    drop(m);
    let file = std::fs::read_dir(&tmp).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().map(|x| x == "jpg").unwrap_or(false));
    let bytes = file.and_then(|f| std::fs::read(f).ok());
    let _ = std::fs::remove_dir_all(&tmp);
    let img = image::load_from_memory(&bytes?).ok()?;
    let img = img.resize(480, 270, image::imageops::FilterType::Triangle).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&img).ok()?;
    Some((out.into_inner(), dur_ms))
}

/// Optional online posters via TMDB (only when the user has entered their own API key).
pub fn fetch_posters(conn: &Connection, key: &str, cache: &Path) {
    let mut st = match conn.prepare("SELECT kind, title, show, year, pk FROM videos GROUP BY pk") { Ok(s) => s, Err(_) => return };
    let rows: Vec<(String, String, String, i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map(|r| r.flatten().collect()).unwrap_or_default();
    for (kind, title, show, year, pk) in rows {
        let file = cache.join(format!("{pk}.jpg"));
        if file.exists() { continue; }
        let (endpoint, q) = if kind == "episode" { ("tv", show) } else { ("movie", title) };
        let mut req = ureq::get(format!("https://api.themoviedb.org/3/search/{endpoint}")).query("api_key", key).query("query", &q);
        if kind != "episode" && year > 0 { req = req.query("year", year.to_string()); }
        let Ok(mut resp) = req.call() else { continue };
        let Ok(j) = resp.body_mut().read_json::<serde_json::Value>() else { continue };
        let Some(pp) = j["results"][0]["poster_path"].as_str() else { continue };
        let Ok(mut img) = ureq::get(format!("https://image.tmdb.org/t/p/w342{pp}")).call() else { continue };
        if let Ok(bytes) = img.body_mut().read_to_vec() { let _ = std::fs::write(&file, bytes); }
    }
}

/* ---------------- mpv playback thread ---------------- */
pub enum VCmd {
    Play(Vec<(String, i64, String)>),
    Stop,
    /// From the compact player: toggle, seek (seconds, relative), seekto (ms), next, prev, volume, compact, expand.
    Ui(String, f64),
}

/// The video is running audio-only, controlled from the small PlayBox window.
pub static COMPACT: AtomicBool = AtomicBool::new(false);
/// The main window was opened only to host the compact player (video was launched on its own).
pub static TEMP_WINDOW: AtomicBool = AtomicBool::new(false);
/// Was the main window on screen before going compact? Decides whether to hide it again afterwards.
static WAS_VISIBLE: AtomicBool = AtomicBool::new(false);

fn skip_secs(db: &Arc<Mutex<Connection>>) -> i64 {
    db::kv_get(&db.lock().unwrap(), "skip").and_then(|s| s.parse().ok()).filter(|n| [5, 10, 15].contains(n)).unwrap_or(10)
}

fn enter_compact(app: &AppHandle, m: &crate::mpv::Mpv) {
    if COMPACT.swap(true, Ordering::SeqCst) { return; }
    let existing = app.get_webview_window("main");
    let had_window = existing.is_some();
    WAS_VISIBLE.store(existing.and_then(|w| w.is_visible().ok()).unwrap_or(false), Ordering::SeqCst);
    m.set("vid", "no"); // closes the video window, sound keeps going
    crate::show_main(app);
    if !had_window { TEMP_WINDOW.store(true, Ordering::SeqCst); }
    crate::apply_mini(app, true);
    let _ = app.emit("video-compact", true);
}

/// Leave the compact layout and put the main window back how it was.
fn leave_compact(app: &AppHandle) {
    if !COMPACT.swap(false, Ordering::SeqCst) { return; }
    crate::apply_mini(app, false);
    let _ = app.emit("video-compact", false);
    if !WAS_VISIBLE.load(Ordering::SeqCst) { if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); } }
}

/// The player is gone: restore the main window, or quit if PlayBox was only there for this video.
fn player_gone(app: &AppHandle) {
    let _ = app.emit("video-closed", ());
    if TEMP_WINDOW.load(Ordering::SeqCst) || app.get_webview_window("main").is_none() { app.exit(0); return; }
    leave_compact(app);
}

#[derive(Serialize, Clone)]
struct VState { path: String, pos_ms: i64, dur_ms: i64, paused: bool, title: String, volume: f64 }

pub fn spawn(app: AppHandle, db: Arc<Mutex<Connection>>) -> Sender<VCmd> {
    let (tx, rx) = channel::<VCmd>();
    std::thread::spawn(move || {
        let mut mpv: Option<crate::mpv::Mpv> = None;
        let (mut last_path, mut last_pos, mut last_dur) = (String::new(), 0i64, 0i64);
        let mut tick = std::time::Instant::now();
        let mut saved = std::time::Instant::now();
        // Watchdog state: catches a player window that vanished (or playback that ended) without mpv sending SHUTDOWN.
        let (mut seen_active, mut had_vo, mut bad_ticks) = (false, false, 0u8);
        let finish = |db: &Arc<Mutex<Connection>>, path: &str, pos: i64, dur: i64| {
            if path.is_empty() { return; }
            let watched = dur > 0 && pos as f64 / dur as f64 > 0.92;
            db::save_progress(&db.lock().unwrap(), path, if watched { 0 } else { pos }, dur, watched);
        };
        loop {
            match rx.recv_timeout(Duration::from_millis(120)) {
                Ok(VCmd::Play(items)) => {
                    if mpv.is_none() {
                        match crate::mpv::Mpv::new() { Ok(m) => mpv = Some(m), Err(e) => { let _ = app.emit("video-error", e); continue; } }
                    }
                    let m = mpv.as_ref().unwrap();
                    finish(&db, &last_path, last_pos, last_dur);
                    last_path.clear();
                    for (i, (p, start, title)) in items.iter().enumerate() {
                        let mut opt = if *start > 1000 { format!("start={:.1}", *start as f64 / 1000.0) } else { "start=0".to_string() };
                        if !title.is_empty() { opt.push_str(&format!(",force-media-title=%{}%{}", title.len(), title)); }
                        m.cmd(&["loadfile", p, if i == 0 { "replace" } else { "append" }, "-1", &opt]);
                    }
                    leave_compact(&app);
                    m.set("vid", "auto");
                    m.set("pause", "no");
                    seen_active = false; had_vo = false; bad_ticks = 0;
                    let _ = app.emit("video-started", ());
                }
                Ok(VCmd::Stop) => {
                    if let Some(m) = mpv.take() {
                        finish(&db, &last_path, last_pos, last_dur);
                        last_path.clear();
                        m.cmd(&["quit"]);
                        drop(m);
                        player_gone(&app);
                    }
                }
                Ok(VCmd::Ui(cmd, val)) => {
                    if let Some(m) = mpv.as_ref() {
                        match cmd.as_str() {
                            "toggle" => { m.cmd(&["cycle", "pause"]); }
                            "seek" => { m.cmd(&["seek", &val.to_string(), "relative+exact"]); }
                            "seekto" => { m.cmd(&["seek", &(val / 1000.0).to_string(), "absolute+exact"]); }
                            "next" => { m.cmd(&["playlist-next"]); }
                            "prev" => { m.cmd(&["playlist-prev"]); }
                            "volume" => { m.set("volume", &val.to_string()); }
                            "compact" => enter_compact(&app, m),
                            "expand" => {
                                m.set("vid", "auto");
                                had_vo = false; bad_ticks = 0;
                                leave_compact(&app);
                            }
                            _ => {}
                        }
                        tick = std::time::Instant::now() - Duration::from_secs(1); // report the change at once
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let Some(m) = mpv.as_ref() else { continue };
            loop {
                let (ev, msg) = m.poll_msg();
                match ev {
                    crate::mpv::EV_NONE => break,
                    crate::mpv::EV_CLIENT_MSG => match msg.as_deref() {
                        Some("playbox-home") => crate::show_main(&app),
                        Some("playbox-compact") => enter_compact(&app, m),
                        Some(s @ ("playbox-back" | "playbox-fwd")) => {
                            let n = skip_secs(&db) * if s == "playbox-back" { -1 } else { 1 };
                            m.cmd(&["seek", &n.to_string(), "relative+exact"]);
                        }
                        Some("playbox-skip-menu") => {
                            let cur = skip_secs(&db);
                            let items: Vec<_> = [5, 10, 15].iter().map(|n| serde_json::json!({
                                "title": format!("{n} seconds"), "active": *n == cur,
                                "value": format!("script-message playbox-skip-{n}") })).collect();
                            let menu = serde_json::json!({ "type": "playbox-skip", "title": "Skip length", "items": items }).to_string();
                            m.cmd(&["script-message-to", "uosc", "open-menu", &menu]);
                        }
                        Some(s) if s.starts_with("playbox-skip-") => {
                            let n = &s["playbox-skip-".len()..];
                            db::kv_set(&db.lock().unwrap(), "skip", n);
                            m.cmd(&["show-text", &format!("Skip: {n} seconds")]);
                            let _ = app.emit("skip-changed", n.to_string());
                        }
                        _ => {}
                    },
                    crate::mpv::EV_END_FILE => { finish(&db, &last_path, last_pos, last_dur); last_path.clear(); last_pos = 0; }
                    crate::mpv::EV_SHUTDOWN => {
                        finish(&db, &last_path, last_pos, last_dur);
                        mpv = None; last_path.clear();
                        // Launched straight into the player with no main window: quit so nothing lingers in RAM.
                        player_gone(&app);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(m) = mpv.as_ref() else { continue };
            if tick.elapsed() >= Duration::from_millis(700) {
                tick = std::time::Instant::now();
                let idle = m.get("idle-active").map(|v| v == "yes").unwrap_or(false);
                let vo = m.get("vo-configured").map(|v| v == "yes").unwrap_or(false);
                if !idle { seen_active = true; }
                if vo { had_vo = true; }
                // Dead = playback finished (idle again) or its window is gone while a file is still "playing".
                let dead = (seen_active && idle) || (had_vo && !vo && !idle && !COMPACT.load(Ordering::SeqCst));
                bad_ticks = if dead { bad_ticks.saturating_add(1) } else { 0 };
                if bad_ticks >= 3 {
                    finish(&db, &last_path, last_pos, last_dur);
                    m.cmd(&["quit"]);
                    mpv = None; last_path.clear(); bad_ticks = 0;
                    player_gone(&app);
                    continue;
                }
                if let (Some(path), Some(pos), Some(dur)) = (m.get("path"), m.get("time-pos"), m.get("duration")) {
                    let pos = (pos.parse::<f64>().unwrap_or(0.0) * 1000.0) as i64;
                    let dur = (dur.parse::<f64>().unwrap_or(0.0) * 1000.0) as i64;
                    if path != last_path { last_path = path.clone(); let _ = app.emit("video-changed", path.clone()); }
                    last_pos = pos; last_dur = dur;
                    let paused = m.get("pause").map(|p| p == "yes").unwrap_or(false);
                    let title = m.get("media-title").unwrap_or_default();
                    let volume = m.get("volume").and_then(|v| v.parse().ok()).unwrap_or(100.0);
                    let _ = app.emit("video-state", VState { path, pos_ms: pos, dur_ms: dur, paused, title, volume });
                    if saved.elapsed() >= Duration::from_secs(4) { saved = std::time::Instant::now(); finish(&db, &last_path, last_pos, last_dur); }
                }
            }
        }
    });
    tx
}
