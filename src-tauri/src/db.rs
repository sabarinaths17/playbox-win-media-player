use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Serialize, Clone)]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub track_no: i64,
    pub disc_no: i64,
    pub year: i64,
    pub duration_ms: i64,
    pub added: i64,
    pub ck: String,
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         CREATE TABLE IF NOT EXISTS tracks(
            id INTEGER PRIMARY KEY,
            path TEXT UNIQUE NOT NULL,
            title TEXT, artist TEXT, album_artist TEXT, album TEXT,
            track_no INTEGER, disc_no INTEGER, year INTEGER,
            duration_ms INTEGER, mtime INTEGER, added INTEGER, ck TEXT);
         CREATE INDEX IF NOT EXISTS idx_tracks_ck ON tracks(ck);
         CREATE TABLE IF NOT EXISTS folders(path TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE IF NOT EXISTS plays(track_id INTEGER, ts INTEGER);
         CREATE TABLE IF NOT EXISTS vfolders(path TEXT PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS videos(
            id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, title TEXT, show TEXT,
            season INTEGER, episode INTEGER, year INTEGER, kind TEXT, pk TEXT, mtime INTEGER, added INTEGER);
         CREATE INDEX IF NOT EXISTS idx_videos_pk ON videos(pk);
         CREATE TABLE IF NOT EXISTS progress(path TEXT PRIMARY KEY, pos_ms INTEGER, dur_ms INTEGER, watched INTEGER, updated INTEGER);
         CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS playlist_tracks(playlist_id INTEGER, track_id INTEGER, pos INTEGER);
         CREATE INDEX IF NOT EXISTS idx_pt ON playlist_tracks(playlist_id);
         CREATE TABLE IF NOT EXISTS likes(track_id INTEGER PRIMARY KEY, ts INTEGER);",
    )?;
    Ok(conn)
}

pub fn all_tracks(conn: &Connection) -> rusqlite::Result<Vec<Track>> {
    let mut st = conn.prepare(
        "SELECT id,path,title,artist,album_artist,album,track_no,disc_no,year,duration_ms,added,ck FROM tracks",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Track {
            id: r.get(0)?,
            path: r.get(1)?,
            title: r.get(2)?,
            artist: r.get(3)?,
            album_artist: r.get(4)?,
            album: r.get(5)?,
            track_no: r.get(6)?,
            disc_no: r.get(7)?,
            year: r.get(8)?,
            duration_ms: r.get(9)?,
            added: r.get(10)?,
            ck: r.get(11)?,
        })
    })?;
    rows.collect()
}

pub fn known_mtimes(conn: &Connection) -> rusqlite::Result<HashMap<String, i64>> {
    let mut st = conn.prepare("SELECT path, mtime FROM tracks")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    rows.collect()
}

pub fn kv_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0)).ok()
}

pub fn kv_set(conn: &Connection, key: &str, value: &str) {
    let _ = conn.execute(
        "INSERT INTO kv(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
        params![key, value],
    );
}

pub fn folders(conn: &Connection) -> Vec<String> {
    let mut st = match conn.prepare("SELECT path FROM folders ORDER BY path") {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    st.query_map([], |r| r.get(0)).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn path_for_cover(conn: &Connection, ck: &str) -> Option<String> {
    conn.query_row("SELECT path FROM tracks WHERE ck=?1 LIMIT 1", [ck], |r| r.get(0)).ok()
}

#[derive(Serialize, Clone)]
pub struct Video {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub show: String,
    pub season: i64,
    pub episode: i64,
    pub year: i64,
    pub kind: String,
    pub pk: String,
    pub added: i64,
}

pub fn all_videos(conn: &Connection) -> rusqlite::Result<Vec<Video>> {
    let mut st = conn.prepare("SELECT id,path,title,show,season,episode,year,kind,pk,added FROM videos")?;
    let rows = st.query_map([], |r| {
        Ok(Video { id: r.get(0)?, path: r.get(1)?, title: r.get(2)?, show: r.get(3)?, season: r.get(4)?, episode: r.get(5)?,
            year: r.get(6)?, kind: r.get(7)?, pk: r.get(8)?, added: r.get(9)? })
    })?;
    rows.collect()
}

pub fn vfolders(conn: &Connection) -> Vec<String> {
    let mut st = match conn.prepare("SELECT path FROM vfolders ORDER BY path") { Ok(s) => s, Err(_) => return vec![] };
    st.query_map([], |r| r.get(0)).map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn known_video_mtimes(conn: &Connection) -> rusqlite::Result<HashMap<String, i64>> {
    let mut st = conn.prepare("SELECT path, mtime FROM videos")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    rows.collect()
}

pub fn video_path_for_pk(conn: &Connection, pk: &str) -> Option<String> {
    conn.query_row("SELECT path FROM videos WHERE pk=?1 ORDER BY season, episode LIMIT 1", [pk], |r| r.get(0)).ok()
}

#[derive(Serialize)]
pub struct Prog { pub path: String, pub pos_ms: i64, pub dur_ms: i64, pub watched: i64, pub updated: i64 }

pub fn all_progress(conn: &Connection) -> Vec<Prog> {
    let mut st = match conn.prepare("SELECT path,pos_ms,dur_ms,watched,updated FROM progress") { Ok(s) => s, Err(_) => return vec![] };
    st.query_map([], |r| Ok(Prog { path: r.get(0)?, pos_ms: r.get(1)?, dur_ms: r.get(2)?, watched: r.get(3)?, updated: r.get(4)? }))
        .map(|r| r.flatten().collect()).unwrap_or_default()
}

pub fn save_progress(conn: &Connection, path: &str, pos_ms: i64, dur_ms: i64, watched: bool) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let _ = conn.execute(
        "INSERT INTO progress(path,pos_ms,dur_ms,watched,updated) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(path) DO UPDATE SET pos_ms=?2,dur_ms=?3,watched=?4,updated=?5",
        params![path, pos_ms, dur_ms, watched as i64, now],
    );
}

pub fn set_duration(conn: &Connection, path: &str, dur_ms: i64) {
    if dur_ms <= 0 { return; }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let _ = conn.execute(
        "INSERT INTO progress(path,pos_ms,dur_ms,watched,updated) VALUES(?1,0,?2,0,?3)
         ON CONFLICT(path) DO UPDATE SET dur_ms=?2 WHERE dur_ms IS NULL OR dur_ms=0",
        params![path, dur_ms, now],
    );
}
