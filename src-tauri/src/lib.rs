mod db;
mod eq;
mod mpv;
mod player;
mod scanner;
mod video;

use rusqlite::Connection;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

struct App {
    db: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    player: Mutex<Sender<player::Cmd>>,
    video: Mutex<Sender<video::VCmd>>,
    eq: Arc<eq::EqParams>,
    cache: PathBuf,
    prev_size: Mutex<Option<(f64, f64)>>,
    pending_open: Mutex<Vec<String>>,
}

/// Scanning uses its own connection so the UI never waits on the scan.
fn spawn_scan(app: AppHandle, db_path: PathBuf, cache: PathBuf, videos: bool) {
    std::thread::spawn(move || {
        let Ok(conn) = db::open(&db_path) else { return };
        if videos {
            let f = db::vfolders(&conn);
            video::scan(&app, &conn, &f);
            if let Some(key) = db::kv_get(&conn, "tmdb_key").filter(|k| !k.trim().is_empty()) {
                video::fetch_posters(&conn, key.trim(), &cache);
                let _ = app.emit("vscan-progress", serde_json::json!({"done":0,"total":0,"finished":true}));
            }
        } else {
            let f = db::folders(&conn);
            scanner::scan(&app, &conn, &f);
        }
    });
}

#[tauri::command]
fn get_library(s: State<App>) -> Vec<db::Track> { db::all_tracks(&s.db.lock().unwrap()).unwrap_or_default() }
#[tauri::command]
fn get_folders(s: State<App>) -> Vec<String> { db::folders(&s.db.lock().unwrap()) }
#[tauri::command]
fn add_folder(app: AppHandle, s: State<App>, path: String) {
    let _ = s.db.lock().unwrap().execute("INSERT OR IGNORE INTO folders(path) VALUES(?1)", [&path]);
    spawn_scan(app, s.db_path.clone(), s.cache.clone(), false);
}
#[tauri::command]
fn remove_folder(s: State<App>, path: String) {
    let c = s.db.lock().unwrap();
    let _ = c.execute("DELETE FROM folders WHERE path=?1", [&path]);
    let _ = c.execute("DELETE FROM tracks WHERE path LIKE ?1 || '%'", [&path]);
}
#[tauri::command]
fn rescan(app: AppHandle, s: State<App>) { spawn_scan(app, s.db_path.clone(), s.cache.clone(), false); }

#[tauri::command]
fn get_videos(s: State<App>) -> Vec<db::Video> { db::all_videos(&s.db.lock().unwrap()).unwrap_or_default() }
#[tauri::command]
fn get_vfolders(s: State<App>) -> Vec<String> { db::vfolders(&s.db.lock().unwrap()) }
#[tauri::command]
fn add_vfolder(app: AppHandle, s: State<App>, path: String) {
    let _ = s.db.lock().unwrap().execute("INSERT OR IGNORE INTO vfolders(path) VALUES(?1)", [&path]);
    spawn_scan(app, s.db_path.clone(), s.cache.clone(), true);
}
#[tauri::command]
fn remove_vfolder(s: State<App>, path: String) {
    let c = s.db.lock().unwrap();
    let _ = c.execute("DELETE FROM vfolders WHERE path=?1", [&path]);
    let _ = c.execute("DELETE FROM videos WHERE path LIKE ?1 || '%'", [&path]);
}
#[tauri::command]
fn rescan_videos(app: AppHandle, s: State<App>) { spawn_scan(app, s.db_path.clone(), s.cache.clone(), true); }
#[tauri::command]
fn get_progress(s: State<App>) -> Vec<db::Prog> { db::all_progress(&s.db.lock().unwrap()) }
#[tauri::command]
fn mark_watched(s: State<App>, path: String, watched: bool) {
    let c = s.db.lock().unwrap();
    let dur: i64 = c.query_row("SELECT dur_ms FROM progress WHERE path=?1", [&path], |r| r.get(0)).unwrap_or(0);
    db::save_progress(&c, &path, 0, dur, watched);
}
#[tauri::command]
fn video_play(s: State<App>, items: Vec<(String, i64, String)>) { let _ = s.video.lock().unwrap().send(video::VCmd::Play(items)); }
#[tauri::command]
fn video_ui(s: State<App>, cmd: String, value: f64) {
    let c = if cmd == "stop" { video::VCmd::Stop } else { video::VCmd::Ui(cmd, value) };
    let _ = s.video.lock().unwrap().send(c);
}
#[tauri::command]
fn video_compact() -> bool { video::COMPACT.load(Ordering::SeqCst) }
#[tauri::command]
fn probe_audio(path: String) -> Option<db::Track> { scanner::probe(std::path::Path::new(&path)) }
#[tauri::command]
fn take_pending_open(s: State<App>) -> Vec<String> { std::mem::take(&mut *s.pending_open.lock().unwrap()) }
#[tauri::command]
fn video_has_engine() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("libmpv-2.dll").exists())).unwrap_or(false)
}

#[tauri::command]
fn kv_get(s: State<App>, key: String) -> Option<String> { db::kv_get(&s.db.lock().unwrap(), &key) }
#[tauri::command]
fn kv_set(s: State<App>, key: String, value: String) { db::kv_set(&s.db.lock().unwrap(), &key, &value) }

#[tauri::command]
fn record_play(s: State<App>, track_id: i64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = s.db.lock().unwrap().execute("INSERT INTO plays(track_id,ts) VALUES(?1,?2)", rusqlite::params![track_id, now as i64]);
}
#[tauri::command]
fn recent_plays(s: State<App>) -> Vec<i64> {
    let c = s.db.lock().unwrap();
    let mut st = c.prepare("SELECT track_id FROM plays ORDER BY ts DESC LIMIT 300").unwrap();
    st.query_map([], |r| r.get(0)).unwrap().flatten().collect()
}

fn send(s: &State<App>, c: player::Cmd) { let _ = s.player.lock().unwrap().send(c); }
#[tauri::command]
fn play(s: State<App>, path: String, duration_ms: i64, start_ms: Option<i64>) { send(&s, player::Cmd::Play { path, duration_ms, start_ms: start_ms.unwrap_or(0) }) }
#[tauri::command]
fn set_next(s: State<App>, path: Option<String>, duration_ms: i64) { send(&s, player::Cmd::SetNext { path, duration_ms }) }
#[tauri::command]
fn pause(s: State<App>) { send(&s, player::Cmd::Pause) }
#[tauri::command]
fn resume(s: State<App>) { send(&s, player::Cmd::Resume) }
#[tauri::command]
fn seek(s: State<App>, ms: i64) { send(&s, player::Cmd::Seek(ms)) }
#[tauri::command]
fn set_volume(s: State<App>, v: f32) { send(&s, player::Cmd::Volume(v)) }
#[tauri::command]
fn stop(s: State<App>) { send(&s, player::Cmd::Stop) }
#[tauri::command]
fn set_eq(s: State<App>, gains: Vec<f32>, preamp: f32, enabled: bool) { s.eq.set(&gains, preamp, enabled) }

/* ---- playlists & likes ---- */
#[derive(Serialize)]
struct Pl { id: i64, name: String, count: i64 }
#[tauri::command]
fn pl_list(s: State<App>) -> Vec<Pl> {
    let c = s.db.lock().unwrap();
    let mut st = c.prepare("SELECT p.id, p.name, (SELECT COUNT(*) FROM playlist_tracks t WHERE t.playlist_id=p.id) FROM playlists p ORDER BY p.name COLLATE NOCASE").unwrap();
    st.query_map([], |r| Ok(Pl { id: r.get(0)?, name: r.get(1)?, count: r.get(2)? })).unwrap().flatten().collect()
}
#[tauri::command]
fn pl_create(s: State<App>, name: String) -> i64 {
    let c = s.db.lock().unwrap();
    let _ = c.execute("INSERT INTO playlists(name) VALUES(?1)", [&name]);
    c.last_insert_rowid()
}
#[tauri::command]
fn pl_delete(s: State<App>, id: i64) {
    let c = s.db.lock().unwrap();
    let _ = c.execute("DELETE FROM playlists WHERE id=?1", [id]);
    let _ = c.execute("DELETE FROM playlist_tracks WHERE playlist_id=?1", [id]);
}
#[tauri::command]
fn pl_rename(s: State<App>, id: i64, name: String) { let _ = s.db.lock().unwrap().execute("UPDATE playlists SET name=?1 WHERE id=?2", rusqlite::params![name, id]); }
#[tauri::command]
fn pl_add(s: State<App>, id: i64, ids: Vec<i64>) {
    let c = s.db.lock().unwrap();
    let mut pos: i64 = c.query_row("SELECT COALESCE(MAX(pos),0) FROM playlist_tracks WHERE playlist_id=?1", [id], |r| r.get(0)).unwrap_or(0);
    for t in ids { pos += 1; let _ = c.execute("INSERT INTO playlist_tracks(playlist_id,track_id,pos) VALUES(?1,?2,?3)", rusqlite::params![id, t, pos]); }
}
#[tauri::command]
fn pl_remove(s: State<App>, id: i64, track_id: i64) {
    let _ = s.db.lock().unwrap().execute("DELETE FROM playlist_tracks WHERE playlist_id=?1 AND track_id=?2", rusqlite::params![id, track_id]);
}
#[tauri::command]
fn pl_tracks(s: State<App>, id: i64) -> Vec<i64> {
    let c = s.db.lock().unwrap();
    let mut st = c.prepare("SELECT track_id FROM playlist_tracks WHERE playlist_id=?1 ORDER BY pos").unwrap();
    st.query_map([id], |r| r.get(0)).unwrap().flatten().collect()
}
#[tauri::command]
fn likes_list(s: State<App>) -> Vec<i64> {
    let c = s.db.lock().unwrap();
    let mut st = c.prepare("SELECT track_id FROM likes ORDER BY ts DESC").unwrap();
    st.query_map([], |r| r.get(0)).unwrap().flatten().collect()
}
#[tauri::command]
fn like_toggle(s: State<App>, track_id: i64) -> bool {
    let c = s.db.lock().unwrap();
    let had: bool = c.query_row("SELECT 1 FROM likes WHERE track_id=?1", [track_id], |_| Ok(true)).unwrap_or(false);
    if had { let _ = c.execute("DELETE FROM likes WHERE track_id=?1", [track_id]); false } else {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = c.execute("INSERT INTO likes(track_id,ts) VALUES(?1,?2)", rusqlite::params![track_id, now as i64]);
        true
    }
}

/* ---- lyrics ---- */
#[tauri::command]
fn get_lyrics(path: String) -> String {
    let p = std::path::Path::new(&path);
    for ext in ["lrc", "LRC", "txt"] {
        if let Ok(t) = std::fs::read_to_string(p.with_extension(ext)) { return t; }
    }
    use lofty::prelude::*;
    lofty::read_from_path(p).ok()
        .and_then(|tf| tf.primary_tag().or_else(|| tf.first_tag()).and_then(|t| t.get_string(lofty::tag::ItemKey::Lyrics).map(|s| s.to_string())))
        .unwrap_or_default()
}

/* ---- compact player ---- */
#[tauri::command]
fn set_mini(app: AppHandle, on: bool) { apply_mini(&app, on) }

/// Shrinks the main window to a sticky-note sized, always-on-top player, or restores it.
pub fn apply_mini(app: &AppHandle, on: bool) {
    let Some(w) = app.get_webview_window("main") else { return };
    let s = app.state::<App>();
    let mut prev = s.prev_size.lock().unwrap();
    if on {
        if w.is_maximized().unwrap_or(false) { let _ = w.unmaximize(); }
        if prev.is_none() {
            if let (Ok(sz), Ok(sf)) = (w.inner_size(), w.scale_factor()) { *prev = Some((sz.width as f64 / sf, sz.height as f64 / sf)); }
        }
        let _ = w.set_min_size(Some(LogicalSize::new(320.0, 240.0)));
        let _ = w.set_size(LogicalSize::new(320.0, 250.0));
        let _ = w.set_always_on_top(true);
    } else if let Some((a, b)) = prev.take() {
        let _ = w.set_always_on_top(false);
        let _ = w.set_min_size(Some(LogicalSize::new(900.0, 600.0)));
        // A window that was first created for the compact player has no useful earlier size.
        let (a, b) = if a < 900.0 || b < 600.0 { (1280.0, 800.0) } else { (a, b) };
        let _ = w.set_size(LogicalSize::new(a, b));
    }
}

/// Shows the main window, creating it on first use (it is not created at startup, to save RAM
/// when PlayBox is only used to play a single file).
pub fn show_main(app: &AppHandle) {
    video::TEMP_WINDOW.store(false, Ordering::SeqCst); // the user (or a file) wants the real window
    if let Some(w) = app.get_webview_window("main") { let _ = w.show(); let _ = w.unminimize(); let _ = w.set_focus(); return; }
    let mut b = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title("PlayBox").inner_size(1280.0, 800.0).min_inner_size(900.0, 600.0).center()
        .background_color(tauri::window::Color(11, 11, 15, 255));
    if let Some(i) = app.default_window_icon() { b = b.icon(i.clone()).expect("window icon"); }
    if let Err(e) = b.build() { eprintln!("could not create main window: {e}"); }
}

const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "avi", "mov", "webm", "m4v", "wmv", "ts", "flv", "mpg", "mpeg"];
fn is_video(p: &str) -> bool {
    std::path::Path::new(p).extension().and_then(|e| e.to_str()).map(|e| VIDEO_EXTS.contains(&e.to_lowercase().as_str())).unwrap_or(false)
}

/// Plays video files straight in mpv, resuming where they were left; no main window involved.
fn play_videos_direct(app: &AppHandle, files: Vec<String>) {
    let st = app.state::<App>();
    let prog = db::all_progress(&st.db.lock().unwrap());
    let items: Vec<(String, i64, String)> = files.iter().enumerate().map(|(i, p)| {
        let resume = if i == 0 { prog.iter().find(|x| &x.path == p).filter(|x| x.watched == 0 && x.pos_ms > 5000).map(|x| x.pos_ms).unwrap_or(0) } else { 0 };
        (p.clone(), resume, String::new())
    }).collect();
    let _ = st.video.lock().unwrap().send(video::VCmd::Play(items));
}

/// Opens files from a launch / second launch: video-only → straight to mpv; anything else → main window.
fn handle_open(app: &AppHandle, files: Vec<String>) {
    if files.is_empty() { show_main(app); return; }
    if files.iter().all(|f| is_video(f)) && video_has_engine() { play_videos_direct(app, files); return; }
    if app.get_webview_window("main").is_some() { let _ = app.emit("open-files", files); show_main(app); }
    else { app.state::<App>().pending_open.lock().unwrap().extend(files); show_main(app); }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let files: Vec<String> = argv.into_iter().skip(1).filter(|a| std::path::Path::new(a).is_file()).collect();
            handle_open(app, files);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("cover", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            let ck = req.uri().path().trim_matches('/').to_string();
            std::thread::spawn(move || {
                let st = app.state::<App>();
                let file = st.cache.join(format!("{ck}.jpg"));
                let bytes = std::fs::read(&file).ok().or_else(|| {
                    let conn = st.db.lock().unwrap();
                    if ck.starts_with('v') || ck.starts_with('s') {
                        let path = db::video_path_for_pk(&conn, &ck)?;
                        drop(conn);
                        // 1) sidecar poster  2) a real frame from the video
                        let b = video::make_poster(&path).or_else(|| {
                            let (b, dur) = video::make_thumb(&path)?;
                            db::set_duration(&st.db.lock().unwrap(), &path, dur);
                            Some(b)
                        })?;
                        let _ = std::fs::write(&file, &b);
                        Some(b)
                    } else {
                        let path = db::path_for_cover(&conn, &ck)?;
                        drop(conn);
                        let b = scanner::make_cover(&path)?;
                        let _ = std::fs::write(&file, &b);
                        Some(b)
                    }
                });
                let resp = match bytes {
                    Some(b) => tauri::http::Response::builder().header("Content-Type", "image/jpeg").header("Cache-Control", "max-age=31536000").body(b).unwrap(),
                    None => tauri::http::Response::builder().status(404).body(Vec::new()).unwrap(),
                };
                responder.respond(resp);
            });
        })
        .on_window_event(|w, ev| {
            // Close to tray so music keeps playing; Quit lives in the tray menu.
            if let WindowEvent::CloseRequested { api, .. } = ev {
                if w.label() == "main" {
                    api.prevent_close();
                    // Closing the compact video player stops the video: nothing may keep playing unseen.
                    if video::COMPACT.load(Ordering::SeqCst) {
                        let _ = w.app_handle().state::<App>().video.lock().unwrap().send(video::VCmd::Stop);
                    }
                    let _ = w.hide();
                }
            }
        })
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let cache = dir.join("covers");
            std::fs::create_dir_all(&cache)?;
            let db_path = dir.join("library.db");
            let conn = db::open(&db_path)?;
            if db::folders(&conn).is_empty() && db::kv_get(&conn, "init").is_none() {
                if let Ok(home) = std::env::var("USERPROFILE") {
                    let music = format!("{home}\\Music");
                    if std::path::Path::new(&music).exists() { let _ = conn.execute("INSERT OR IGNORE INTO folders(path) VALUES(?1)", [&music]); }
                    let vids = format!("{home}\\Videos");
                    if std::path::Path::new(&vids).exists() { let _ = conn.execute("INSERT OR IGNORE INTO vfolders(path) VALUES(?1)", [&vids]); }
                }
                db::kv_set(&conn, "init", "1");
            }
            let db = Arc::new(Mutex::new(conn));
            let eq = Arc::new(eq::EqParams::default());
            let ptx = player::spawn(app.handle().clone(), eq.clone());
            let vtx = video::spawn(app.handle().clone(), db.clone());
            app.manage(App { db: db.clone(), db_path: db_path.clone(), player: Mutex::new(ptx), video: Mutex::new(vtx), eq, cache: cache.clone(), prev_size: Mutex::new(None),
                pending_open: Mutex::new(Vec::new()) });
            spawn_scan(app.handle().clone(), db_path.clone(), cache.clone(), false);
            spawn_scan(app.handle().clone(), db_path, cache, true);

            // startup: files given → handle them (video plays without a window); nothing given → main window
            let files: Vec<String> = std::env::args().skip(1).filter(|a| std::path::Path::new(a).is_file()).collect();
            handle_open(app.handle(), files);

            // media keys
            let h = app.handle().clone();
            let _ = app.global_shortcut().on_shortcuts(["MediaPlayPause", "MediaTrackNext", "MediaTrackPrevious", "MediaStop"], move |_a, sc, ev| {
                if ev.state == ShortcutState::Pressed {
                    let name = match sc.key {
                        tauri_plugin_global_shortcut::Code::MediaPlayPause => "toggle",
                        tauri_plugin_global_shortcut::Code::MediaTrackNext => "next",
                        tauri_plugin_global_shortcut::Code::MediaTrackPrevious => "prev",
                        _ => "stop",
                    };
                    let _ = h.emit("media-key", name);
                }
            });

            // tray
            let show = MenuItem::with_id(app, "show", "Show PlayBox", true, None::<&str>)?;
            let toggle = MenuItem::with_id(app, "toggle", "Play / Pause", true, None::<&str>)?;
            let next = MenuItem::with_id(app, "next", "Next", true, None::<&str>)?;
            let prev = MenuItem::with_id(app, "prev", "Previous", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit PlayBox", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &toggle, &next, &prev, &quit])?;
            let mut tb = TrayIconBuilder::new().tooltip("PlayBox").menu(&menu).show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => app.exit(0),
                    id => { let _ = app.emit("media-key", id.to_string()); }
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev { show_main(tray.app_handle()); }
                });
            if let Some(i) = app.default_window_icon() { tb = tb.icon(i.clone()); }
            tb.build(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_library, get_folders, add_folder, remove_folder, rescan,
            get_videos, get_vfolders, add_vfolder, remove_vfolder, rescan_videos, get_progress, video_play, video_has_engine, mark_watched,
            kv_get, kv_set, record_play, recent_plays, play, set_next, pause, resume, seek, set_volume, stop, set_eq,
            pl_list, pl_create, pl_delete, pl_rename, pl_add, pl_remove, pl_tracks, likes_list, like_toggle,
            get_lyrics, set_mini, probe_audio, take_pending_open, video_ui, video_compact
        ])
        .run(tauri::generate_context!())
        .expect("error while running PlayBox");
}
