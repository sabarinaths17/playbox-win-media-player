use crate::db;
use lofty::prelude::*;
use lofty::probe::Probe;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::mpsc;
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Emitter};
use walkdir::WalkDir;

const EXTS: &[&str] = &["mp3", "flac", "m4a", "aac", "ogg", "wav", "aiff", "aif", "caf"];

pub fn cover_key(album_artist: &str, album: &str) -> String {
    let mut h = DefaultHasher::new();
    album_artist.to_lowercase().hash(&mut h);
    album.to_lowercase().hash(&mut h);
    format!("{:016x}", h.finish())
}

fn read(path: &Path, art: bool) -> Result<lofty::file::TaggedFile, Box<dyn std::error::Error>> {
    let opts = lofty::config::ParseOptions::new().read_cover_art(art);
    Ok(Probe::open(path)?.options(opts).guess_file_type()?.read()?)
}

struct Parsed {
    path: String,
    mtime: i64,
    title: String,
    artist: String,
    album_artist: String,
    album: String,
    track_no: i64,
    disc_no: i64,
    year: i64,
    duration_ms: i64,
}

fn parse(path: &Path, mtime: i64) -> Parsed {
    let fallback_title = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut p = Parsed {
        path: path.to_string_lossy().to_string(),
        mtime,
        title: fallback_title,
        artist: String::new(),
        album_artist: String::new(),
        album: String::new(),
        track_no: 0,
        disc_no: 0,
        year: 0,
        duration_ms: 0,
    };
    let probed = read(path, false);
    if let Ok(tf) = probed {
        p.duration_ms = tf.properties().duration().as_millis() as i64;
        if let Some(tag) = tf.primary_tag().or_else(|| tf.first_tag()) {
            if let Some(t) = tag.title() { if !t.trim().is_empty() { p.title = t.to_string(); } }
            p.artist = tag.artist().map(|s| s.to_string()).unwrap_or_default();
            p.album = tag.album().map(|s| s.to_string()).unwrap_or_default();
            p.album_artist = tag.get_string(ItemKey::AlbumArtist).map(|s| s.to_string()).unwrap_or_default();
            p.track_no = tag.track().unwrap_or(0) as i64;
            p.disc_no = tag.disk().unwrap_or(0) as i64;
            p.year = tag.date().map(|d| d.year as i64).unwrap_or(0);
        }
    }
    if p.artist.is_empty() { p.artist = "Unknown Artist".into(); }
    if p.album.is_empty() { p.album = "Unknown Album".into(); }
    if p.album_artist.is_empty() { p.album_artist = p.artist.clone(); }
    p
}

#[derive(Serialize, Clone)]
struct Progress { done: usize, total: usize, finished: bool }

pub fn scan(app: &AppHandle, conn: &Connection, folders: &[String]) {
    let known = db::known_mtimes(conn).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<(std::path::PathBuf, i64)> = vec![];
    for f in folders {
        for e in WalkDir::new(f).follow_links(true).into_iter().flatten() {
            if !e.file_type().is_file() { continue; }
            let ok = e.path().extension().and_then(|x| x.to_str())
                .map(|x| EXTS.contains(&x.to_lowercase().as_str())).unwrap_or(false);
            if !ok { continue; }
            let key = e.path().to_string_lossy().to_string();
            let mtime = e.metadata().ok().and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            seen.insert(key.clone());
            if known.get(&key) != Some(&mtime) { todo.push((e.path().to_path_buf(), mtime)); }
        }
    }
    // remove files that disappeared from the scanned folders
    let prefixes: Vec<String> = folders.to_vec();
    for (p, _) in known.iter() {
        if !seen.contains(p) && prefixes.iter().any(|f| p.starts_with(f.as_str())) {
            let _ = conn.execute("DELETE FROM tracks WHERE path=?1", [p]);
        }
    }

    let total = todo.len();
    let _ = app.emit("scan-progress", Progress { done: 0, total, finished: total == 0 });
    if total == 0 { return; }

    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let (tx, rx) = mpsc::channel::<Parsed>();
    let todo = std::sync::Arc::new(todo);
    let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..workers {
        let (tx, todo, next) = (tx.clone(), todo.clone(), next.clone());
        std::thread::spawn(move || loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= todo.len() { break; }
            let (p, m) = &todo[i];
            let _ = tx.send(parse(p, *m));
        });
    }
    drop(tx);

    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let _ = conn.execute_batch("BEGIN");
    let mut done = 0usize;
    for t in rx {
        let ck = cover_key(&t.album_artist, &t.album);
        let _ = conn.execute(
            "INSERT INTO tracks(path,title,artist,album_artist,album,track_no,disc_no,year,duration_ms,mtime,added,ck)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(path) DO UPDATE SET title=?2,artist=?3,album_artist=?4,album=?5,track_no=?6,disc_no=?7,
               year=?8,duration_ms=?9,mtime=?10,ck=?12",
            params![t.path, t.title, t.artist, t.album_artist, t.album, t.track_no, t.disc_no, t.year, t.duration_ms, t.mtime, now, ck],
        );
        done += 1;
        if done % 50 == 0 {
            let _ = app.emit("scan-progress", Progress { done, total, finished: false });
        }
    }
    let _ = conn.execute_batch("COMMIT");
    let _ = app.emit("scan-progress", Progress { done, total, finished: true });
}

/// Extract embedded art (or folder.jpg) and return a 512px JPEG.
pub fn make_cover(track_path: &str) -> Option<Vec<u8>> {
    let raw: Option<Vec<u8>> = read(Path::new(track_path), true)
        .ok()
        .and_then(|tf| {
            tf.primary_tag().or_else(|| tf.first_tag()).and_then(|t| t.pictures().first().map(|p| p.data().to_vec()))
        })
        .or_else(|| {
            let dir = Path::new(track_path).parent()?;
            for n in ["cover.jpg", "folder.jpg", "front.jpg", "cover.png", "folder.png", "Cover.jpg", "Folder.jpg"] {
                if let Ok(b) = std::fs::read(dir.join(n)) { return Some(b); }
            }
            None
        });
    let img = image::load_from_memory(&raw?).ok()?;
    let img = img.resize(512, 512, image::imageops::FilterType::Triangle).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&img).ok()?;
    Some(out.into_inner())
}

/// Read tags of a single file that is not (necessarily) in the library.
pub fn probe(path: &Path) -> Option<db::Track> {
    if !path.is_file() { return None; }
    let p = parse(path, 0);
    Some(db::Track {
        id: 0, path: p.path, title: p.title, ck: cover_key(&p.album_artist, &p.album), artist: p.artist, album_artist: p.album_artist,
        album: p.album, track_no: p.track_no, disc_no: p.disc_no, year: p.year, duration_ms: p.duration_ms, added: 0,
    })
}
