'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (s, r = document) => r.querySelector(s);
const el = (tag, cls, html) => { const e = document.createElement(tag); if (cls) e.className = cls; if (html != null) e.innerHTML = html; return e; };
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const fmt = ms => { const s = Math.max(0, Math.floor(ms / 1000)); return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0'); };
const coverUrl = ck => 'http://cover.localhost/' + ck;
function cv(ck, cls = '') {
  const d = el('div', 'cv ' + cls);
  const i = new Image(); i.loading = 'lazy'; i.decoding = 'async'; i.src = coverUrl(ck);
  i.onerror = () => i.remove(); d.appendChild(i); return d;
}
function hue(s) { let h = 0; for (const c of s) h = (h * 31 + c.charCodeAt(0)) % 360; return h; }
function poster(pk, title) {
  const d = el('div', 'cv poster'); const h = hue(pk);
  d.style.background = `linear-gradient(160deg,hsl(${h} 45% 30%),hsl(${(h + 50) % 360} 50% 14%))`;
  d.appendChild(el('div', 'ptitle', esc(title)));
  const i = new Image(); i.loading = 'lazy'; i.decoding = 'async'; i.src = coverUrl(pk); i.onerror = () => i.remove();
  i.style.zIndex = 1; d.appendChild(i); return d;
}
function toast(msg) { const t = $('#toast'); t.textContent = msg; t.classList.remove('hidden'); clearTimeout(toast.t); toast.t = setTimeout(() => t.classList.add('hidden'), 2200); }
function modal(build) {
  const m = el('div', 'modal'), box = el('div', 'box'); m.appendChild(box);
  const close = () => m.remove(); build(box, close);
  m.addEventListener('mousedown', e => { if (e.target === m) close(); });
  document.body.appendChild(m);
}
function askText(title, init = '') {
  return new Promise(res => modal((box, close) => {
    box.innerHTML = `<h2>${esc(title)}</h2>`;
    const inp = el('input', 'txt'); inp.value = init; const ok = el('button', 'pill', 'OK');
    const done = v => { close(); res(v); };
    ok.onclick = () => done(inp.value.trim() || null);
    inp.onkeydown = e => { if (e.key === 'Enter') ok.click(); if (e.key === 'Escape') done(null); e.stopPropagation(); };
    box.append(inp, ok); setTimeout(() => inp.focus(), 0);
  }));
}

/* ================= music library ================= */
let tracks = [], byId = new Map(), albums = [], albumMap = new Map(), artists = [], artistMap = new Map(), recent = [];

function buildIndex() {
  byId = new Map(); albumMap = new Map(); artistMap = new Map();
  for (const t of tracks) {
    byId.set(t.id, t);
    t._s = (t.title + ' ' + t.artist + ' ' + t.album).toLowerCase();
    let a = albumMap.get(t.ck);
    if (!a) { a = { ck: t.ck, name: t.album, artist: t.album_artist, year: t.year, tracks: [], added: 0 }; albumMap.set(t.ck, a); }
    a.tracks.push(t); if (t.added > a.added) a.added = t.added; if (!a.year && t.year) a.year = t.year;
  }
  albums = [...albumMap.values()];
  for (const a of albums) {
    a.tracks.sort((x, y) => (x.disc_no - y.disc_no) || (x.track_no - y.track_no) || x.title.localeCompare(y.title));
    a.duration = a.tracks.reduce((s, t) => s + t.duration_ms, 0);
    let ar = artistMap.get(a.artist);
    if (!ar) { ar = { name: a.artist, albums: [], count: 0 }; artistMap.set(a.artist, ar); }
    ar.albums.push(a); ar.count += a.tracks.length;
  }
  albums.sort((a, b) => a.name.localeCompare(b.name));
  artists = [...artistMap.values()].sort((a, b) => a.name.localeCompare(b.name));
  tracks.sort((a, b) => a.title.localeCompare(b.title));
}
async function loadLibrary() {
  tracks = await invoke('get_library'); recent = await invoke('recent_plays');
  buildIndex();
  if (!restoredOnce) { restoredOnce = true; await restoreState(); }
  await loadPlaylists();
  render();
}
let restoredOnce = false;

/* ================= video library ================= */
let videos = [], vByPath = new Map(), movies = [], shows = [], showMap = new Map(), prog = new Map(), hasEngine = true;
function buildVideos() {
  vByPath = new Map(); showMap = new Map();
  for (const v of videos) {
    vByPath.set(v.path, v);
    if (v.kind === 'episode') {
      let s = showMap.get(v.pk); if (!s) { s = { pk: v.pk, name: v.show, eps: [], added: 0 }; showMap.set(v.pk, s); }
      s.eps.push(v); if (v.added > s.added) s.added = v.added;
    }
  }
  for (const s of showMap.values()) s.eps.sort((a, b) => (a.season - b.season) || (a.episode - b.episode));
  shows = [...showMap.values()].sort((a, b) => a.name.localeCompare(b.name));
  movies = videos.filter(v => v.kind === 'movie').sort((a, b) => a.title.localeCompare(b.title));
}
async function loadProgress() { prog = new Map((await invoke('get_progress')).map(p => [p.path, p])); }
async function loadVideos() {
  videos = await invoke('get_videos'); await loadProgress(); buildVideos();
  if (mode === 'watch') render();
}
const resumeMs = v => { const p = prog.get(v.path); return p && !p.watched && p.pos_ms > 5000 ? p.pos_ms : 0; };
const fracOf = v => { const p = prog.get(v.path); return p && !p.watched && p.dur_ms ? Math.min(1, p.pos_ms / p.dur_ms) : 0; };
const epLabel = v => `S${v.season} E${v.episode}`;

function continueList() {
  const out = [], seenShow = new Set();
  const inprog = [...prog.values()].filter(p => !p.watched && p.pos_ms > 5000 && vByPath.has(p.path)).sort((a, b) => b.updated - a.updated);
  for (const p of inprog) {
    const v = vByPath.get(p.path);
    if (v.kind === 'episode') { if (seenShow.has(v.pk)) continue; seenShow.add(v.pk); }
    out.push({ v, kind: 'resume', t: p.updated });
  }
  for (const s of shows) {
    if (seenShow.has(s.pk)) continue;
    let last = -1, lt = 0;
    s.eps.forEach((e, i) => { const p = prog.get(e.path); if (p && p.watched && p.updated >= lt) { last = i; lt = p.updated; } });
    if (last >= 0 && last + 1 < s.eps.length) out.push({ v: s.eps[last + 1], kind: 'next', t: lt });
  }
  return out.sort((a, b) => b.t - a.t);
}

async function playVideos(list, start) {
  if (!hasEngine) return toast('Video engine (libmpv-2.dll) not found next to PlayBox.');
  if (P.playing) toggle();
  const vtitle = v => v.kind === 'episode' ? `${v.show}  S${v.season}:E${v.episode}  ${v.title}` : (v.title ? (v.year ? `${v.title} (${v.year})` : v.title) : '');
  const items = list.slice(start).map((v, i) => [v.path, i === 0 ? resumeMs(v) : 0, vtitle(v)]);
  toast('Opening player…');
  await invoke('video_play', { items });
}
function playMovie(v, fromStart) { if (fromStart) { prog.delete(v.path); } playVideos([v], 0); }
function playShowFrom(s, idx, fromStart) { const e = s.eps[idx]; if (fromStart) prog.delete(e.path); playVideos(s.eps, idx); }

/* ================= player state ================= */
const P = { queue: [], orig: [], qi: -1, playing: false, loaded: false, pos: 0, shuffle: false, repeat: 0, vol: 0.8, next: -1 };
const cur = () => (P.qi >= 0 ? byId.get(P.queue[P.qi]) : null);
function shuffleArr(a) { for (let i = a.length - 1; i > 0; i--) { const j = (Math.random() * (i + 1)) | 0;[a[i], a[j]] = [a[j], a[i]]; } return a; }
function setQueue(ids, start) {
  P.orig = ids.slice();
  if (P.shuffle) { const first = ids[start]; const rest = ids.filter((_, i) => i !== start); P.queue = [first, ...shuffleArr(rest)]; start = 0; }
  else P.queue = ids.slice();
  playIndex(start);
}
function nextIndex(manual) {
  if (!manual && P.repeat === 2) return P.qi;
  if (P.qi + 1 < P.queue.length) return P.qi + 1;
  if (P.repeat === 1 && P.queue.length) return 0;
  return -1;
}
function playIndex(i, startMs = 0) {
  const t = byId.get(P.queue[i]); if (!t) return;
  if (V) invoke('video_ui', { cmd: 'stop', value: 0 });
  startMs = Math.round(startMs); P.qi = i; P.pos = startMs; P.loaded = true; P.playing = true;
  invoke('play', { path: t.path, durationMs: t.duration_ms, startMs });
  invoke('record_play', { trackId: t.id });
  recent.unshift(t.id);
  armNext(); updateNow(); saveSoon();
}
function armNext() {
  P.next = nextIndex(false);
  const n = P.next >= 0 ? byId.get(P.queue[P.next]) : null;
  invoke('set_next', { path: n ? n.path : null, durationMs: n ? n.duration_ms : 0 });
}
function toggle() {
  if (P.qi < 0) { if (tracks.length) setQueue(tracks.map(t => t.id), 0); return; }
  if (!P.loaded) return playIndex(P.qi, P.pos);
  if (P.playing) { invoke('pause'); P.playing = false; } else { invoke('resume'); P.playing = true; }
  updatePlayBtn(); saveSoon();
}
function next() {
  const n = nextIndex(true);
  if (n >= 0) playIndex(n); else { invoke('stop'); P.loaded = false; P.playing = false; P.pos = 0; updatePlayBtn(); }
}
function prev() { if (P.pos > 3000 || P.qi <= 0) return P.loaded ? seekTo(0) : (P.pos = 0); playIndex(P.qi - 1); }
// The engine takes whole milliseconds: a fraction makes it reject the seek.
function seekTo(ms) {
  ms = Math.max(0, Math.round(ms)); P.pos = ms; P.seekAt = Date.now();
  if (P.loaded) invoke('seek', { ms });
  updateSeek();
}
function setVolume(v) {
  P.vol = Math.min(1, Math.max(0, v)); invoke('set_volume', { v: P.vol });
  const s = $('#volume'); s.value = P.vol * 100; setFill(s); $('#volIcon').textContent = P.vol === 0 ? '🔇' : P.vol < .5 ? '🔉' : '🔊'; saveSoon();
}
function toggleShuffle() {
  const c = cur(); P.shuffle = !P.shuffle;
  if (P.queue.length) {
    if (P.shuffle) { const rest = P.orig.filter(id => !c || id !== c.id); P.queue = c ? [c.id, ...shuffleArr(rest)] : shuffleArr(rest); P.qi = c ? 0 : -1; }
    else { P.queue = P.orig.slice(); P.qi = c ? P.queue.indexOf(c.id) : -1; }
    if (P.loaded) armNext();
  }
  updateModes(); saveSoon();
}
function cycleRepeat() { P.repeat = (P.repeat + 1) % 3; if (P.loaded) armNext(); updateModes(); saveSoon(); }
function playNext(ids) { P.queue.splice(P.qi + 1, 0, ...ids); P.orig.push(...ids); if (P.loaded) armNext(); toast('Playing next'); if (view.name === 'queue') render(); saveSoon(); }
function addQueue(ids) { P.queue.push(...ids); P.orig.push(...ids); if (P.loaded) armNext(); toast('Added to queue'); if (view.name === 'queue') render(); saveSoon(); }

/* ================= persistence ================= */
let saveT = null;
function saveSoon() { clearTimeout(saveT); saveT = setTimeout(saveNow, 800); }
function saveNow() { invoke('kv_set', { key: 'state', value: JSON.stringify({ q: P.queue, o: P.orig, qi: P.qi, pos: Math.floor(P.pos), sh: P.shuffle, rp: P.repeat, vol: P.vol }) }); }
async function restoreState() {
  try {
    const raw = await invoke('kv_get', { key: 'state' }); if (!raw) return setVolume(P.vol);
    const s = JSON.parse(raw);
    P.queue = (s.q || []).filter(id => byId.has(id)); P.orig = (s.o || []).filter(id => byId.has(id));
    P.qi = s.qi < P.queue.length ? s.qi : -1; P.pos = s.pos || 0; P.shuffle = !!s.sh; P.repeat = s.rp || 0;
    setVolume(s.vol ?? 0.8);
    if (!cur()) P.qi = -1;
  } catch { setVolume(P.vol); }
  updateNow(); updateModes(); updateSeek();
}

/* ================= player bar ================= */
function setFill(r) { r.style.setProperty('--p', (r.value - r.min) / (r.max - r.min) * 100 + '%'); }
function updatePlayBtn() { $('#bPlay').textContent = (V ? !V.paused : P.playing) ? '⏸' : '▶'; }
function updateModes() {
  $('#bShuffle').classList.toggle('on', P.shuffle);
  const r = $('#bRepeat'); r.classList.toggle('on', P.repeat > 0); r.textContent = P.repeat === 2 ? '🔂' : '⟳';
}
let seeking = false;
const nowDur = () => (V ? V.dur : cur()?.duration_ms || 0);
function updateSeek() {
  const d = nowDur(), pos = V ? V.pos : P.pos;
  $('#tDur').textContent = fmt(d);
  if (!seeking) { const s = $('#seek'); $('#tCur').textContent = fmt(pos); s.value = d ? Math.min(1000, pos / d * 1000) : 0; setFill(s); }
  if (!V) lyricsTick();
}
function updateLike() { const c = cur(); const b = $('#bLike'); const l = c && likes.has(c.id); b.textContent = l ? '♥' : '♡'; b.classList.toggle('on', !!l); }
function updateNow() {
  if (V) return;
  const c = cur();
  $('#nowTitle').textContent = c ? c.title : 'Nothing playing';
  $('#nowArtist').textContent = c ? c.artist : '';
  const a = $('#nowArt'); a.innerHTML = ''; if (c) { a.appendChild(cv(c.ck)); a.firstChild.style.cssText = 'width:100%;height:100%;border-radius:0'; }
  document.title = c ? `${c.title} · ${c.artist}` : 'PlayBox';
  updatePlayBtn(); updateSeek(); updateLike(); markPlaying();
  if (view.name === 'lyrics') render();
}
function markPlaying() {
  document.querySelectorAll('.row.playing').forEach(r => r.classList.remove('playing'));
  const c = cur(); if (!c) return;
  document.querySelectorAll(`.row[data-id="${c.id}"]`).forEach(r => r.classList.add('playing'));
}

/* ================= playlists & likes ================= */
let playlists = [], likes = new Set(), likesOrder = [];
async function loadPlaylists() { playlists = await invoke('pl_list'); likesOrder = await invoke('likes_list'); likes = new Set(likesOrder); renderPls(); updateLike(); }
function renderPls() {
  const box = $('#pls'); box.innerHTML = ''; box.classList.toggle('hidden', mode !== 'music');
  const h = el('div', 'ph', '<span>Playlists</span>'); const add = el('button', '', '＋'); add.title = 'New playlist';
  add.onclick = async () => { const n = await askText('New playlist'); if (n) { const id = await invoke('pl_create', { name: n }); await loadPlaylists(); go('playlist', id); } };
  h.appendChild(add); box.appendChild(h);
  const item = (label, count, arg) => {
    const b = el('button', 'pi' + (view.name === 'playlist' && view.arg === arg ? ' on' : ''), `<span>${esc(label)}</span><small>${count}</small>`);
    b.onclick = () => go('playlist', arg); box.appendChild(b);
  };
  item('♥ Liked Songs', likesOrder.length, 'liked');
  playlists.forEach(p => item(p.name, p.count, p.id));
}
async function toggleLike(id) { await invoke('like_toggle', { trackId: id }); await loadPlaylists(); if (view.name === 'playlist' && view.arg === 'liked') render(); }
function pickPlaylist(ids) {
  modal((box, close) => {
    box.innerHTML = '<h2>Add to playlist</h2>';
    playlists.forEach(p => { const b = el('button', 'opt', esc(p.name)); b.onclick = async () => { await invoke('pl_add', { id: p.id, ids }); close(); toast('Added to ' + p.name); loadPlaylists(); }; box.appendChild(b); });
    const inp = el('input', 'txt'); inp.placeholder = 'New playlist name…'; inp.onkeydown = e => e.stopPropagation();
    const b = el('button', 'pill', 'Create & add');
    b.onclick = async () => { const n = inp.value.trim(); if (!n) return; const id = await invoke('pl_create', { name: n }); await invoke('pl_add', { id, ids }); close(); toast('Added to ' + n); loadPlaylists(); };
    box.append(inp, b);
  });
}

/* ================= lyrics ================= */
let lyr = { path: null, lines: [], synced: false, idx: -1 };
async function loadLyrics() {
  const c = cur(); if (!c) { lyr = { path: null, lines: [], synced: false, idx: -1 }; return; }
  if (lyr.path === c.path) return;
  lyr = { path: c.path, lines: [], synced: false, idx: -1 };
  const raw = await invoke('get_lyrics', { path: c.path });
  const syn = [];
  for (const line of raw.split(/\r?\n/)) {
    const ts = [...line.matchAll(/\[(\d+):(\d+(?:\.\d+)?)\]/g)];
    const text = line.replace(/\[[^\]]*\]/g, '').trim();
    for (const m of ts) syn.push({ t: (parseInt(m[1]) * 60 + parseFloat(m[2])) * 1000, text });
  }
  if (syn.length) { lyr.synced = true; lyr.lines = syn.sort((a, b) => a.t - b.t); }
  else lyr.lines = raw.split(/\r?\n/).map(t => ({ t: 0, text: t.trim() })).filter(l => l.text);
}
function lyricsTick() {
  if (view.name !== 'lyrics' || !lyr.synced) return;
  let idx = -1; for (let i = 0; i < lyr.lines.length; i++) { if (lyr.lines[i].t <= P.pos + 250) idx = i; else break; }
  if (idx === lyr.idx) return; lyr.idx = idx;
  const ps = document.querySelectorAll('.lyr p'); ps.forEach((p, i) => p.classList.toggle('on', i === idx));
  if (ps[idx]) ps[idx].scrollIntoView({ block: 'center', behavior: 'smooth' });
}
async function vLyrics(v) {
  const c = cur(); v.appendChild(el('h1', '', 'Lyrics'));
  if (!c) return v.appendChild(el('div', 'empty', '<b>Nothing playing</b>Play a song to see its lyrics.'));
  v.appendChild(el('div', 'sub', `${esc(c.title)} · ${esc(c.artist)}`));
  await loadLyrics();
  if (!lyr.lines.length) return v.appendChild(el('div', 'empty', '<b>No lyrics found</b>Put a <code>.lrc</code> file with the same name next to the song, or embed lyrics in its tags.'));
  const box = el('div', 'lyr' + (lyr.synced ? '' : ' plain'));
  lyr.lines.forEach(l => { const p = el('p', '', esc(l.text || '♪')); if (lyr.synced) p.onclick = () => seekTo(l.t); box.appendChild(p); });
  v.appendChild(box); lyr.idx = -2; lyricsTick();
}

/* ================= equalizer ================= */
const EQ_F = ['31', '62', '125', '250', '500', '1k', '2k', '4k', '8k', '16k'];
const EQ_PRESETS = {
  Flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 'Bass boost': [6, 5, 4, 2, 0, 0, 0, 0, 0, 0], 'Treble boost': [0, 0, 0, 0, 0, 1, 3, 5, 6, 6],
  Vocal: [-2, -2, -1, 1, 3, 4, 3, 1, 0, -1], Rock: [5, 4, 2, -1, -2, -1, 2, 4, 5, 5], Electronic: [5, 4, 1, 0, -2, 2, 1, 2, 4, 5], Acoustic: [4, 3, 2, 1, 2, 2, 3, 3, 3, 2],
};
let eqS = { on: false, pre: 0, g: new Array(10).fill(0), preset: 'Flat' };
function applyEq() { invoke('set_eq', { gains: eqS.g, preamp: eqS.pre, enabled: eqS.on }); invoke('kv_set', { key: 'eq', value: JSON.stringify(eqS) }); }
async function loadEq() { try { const r = await invoke('kv_get', { key: 'eq' }); if (r) eqS = { ...eqS, ...JSON.parse(r) }; } catch { } applyEq(); }
function vEq(v) {
  v.appendChild(el('h1', '', 'Equalizer'));
  const ctl = el('div', 'eqctl');
  const sw = el('button', 'switch' + (eqS.on ? ' on' : ''), eqS.on ? 'On' : 'Off'); sw.onclick = () => { eqS.on = !eqS.on; applyEq(); render(); };
  const sel = el('select'); Object.keys(EQ_PRESETS).forEach(k => sel.appendChild(new Option(k, k, false, k === eqS.preset)));
  sel.onchange = () => { eqS.preset = sel.value; eqS.g = EQ_PRESETS[sel.value].slice(); eqS.pre = -Math.max(0, ...eqS.g) / 2; if (!eqS.on) eqS.on = true; applyEq(); render(); };
  ctl.append(sw, sel); v.appendChild(ctl);
  const box = el('div', 'eqbox');
  const mk = (label, val, min, max, fn) => {
    const b = el('div', 'eqband'); const r = el('input'); r.type = 'range'; r.min = min; r.max = max; r.step = .5; r.value = val;
    const lab = el('span', '', label); const dbv = el('span', '', (val > 0 ? '+' : '') + val + ' dB');
    const paint = () => { r.style.setProperty('--p', (r.value - min) / (max - min) * 100 + '%'); r.style.background = 'linear-gradient(0deg,var(--acc) var(--p),#3a3a4e var(--p))'; };
    r.oninput = () => { fn(+r.value); dbv.textContent = (r.value > 0 ? '+' : '') + r.value + ' dB'; paint(); applyEq(); };
    paint(); b.append(dbv, r, lab); box.appendChild(b);
  };
  mk('Preamp', eqS.pre, -12, 12, x => { eqS.pre = x; });
  EQ_F.forEach((f, i) => mk(f, eqS.g[i], -12, 12, x => { eqS.g[i] = x; eqS.preset = 'Custom'; }));
  v.appendChild(box);
  v.appendChild(el('div', 'sub', 'Tip: if a boosted preset sounds harsh, lower the preamp a little.'));
}

/* ================= mini player ================= */
let mini = false;
function toggleMini() { mini = !mini; document.body.classList.toggle('mini', mini); invoke('set_mini', { on: mini }); }

/* ---- compact video (sound only, the video window is closed) ---- */
let V = null, videoActive = false;
const vui = (cmd, value = 0) => invoke('video_ui', { cmd, value });
function setVideoCompact(on) {
  if (on === !!V) return;
  V = on ? { pos: 0, dur: 0, paused: false, title: '', volume: 100 } : null;
  mini = false; document.body.classList.toggle('mini', on); document.body.classList.toggle('vmini', on);
  if (on) {
    $('#nowTitle').textContent = 'Video'; $('#nowArtist').textContent = 'Sound only'; $('#nowArt').innerHTML = ''; updatePlayBtn(); updateSeek();
  } else { setVolume(P.vol); updateNow(); updateSeek(); }
}
function videoCompactTick(p) {
  if (!V) return;
  Object.assign(V, { pos: p.pos_ms, dur: p.dur_ms, paused: p.paused, title: p.title, volume: p.volume });
  $('#nowTitle').textContent = p.title; const v = $('#volume'); v.value = Math.min(100, p.volume); setFill(v);
  updatePlayBtn(); updateSeek();
}

/* ---- skip back / forward ---- */
let skip = 10;
function setSkip(n, save) {
  skip = [5, 10, 15].includes(+n) ? +n : 10; $('#skipSel').value = skip;
  $('#bBack').textContent = '«' + skip; $('#bFwd').textContent = skip + '»';
  if (save) invoke('kv_set', { key: 'skip', value: String(skip) });
}
function skipBy(dir) {
  if (V) return vui('seek', dir * skip);
  const c = cur(); if (c) seekTo(Math.min(c.duration_ms || Infinity, P.pos + dir * skip * 1000));
}

/* ================= virtual list & rows ================= */
function vlist(host, n, rowH, make) {
  const rows = el('div', 'rows'); rows.style.height = n * rowH + 'px'; host.appendChild(rows);
  const live = new Map();
  function update() {
    const top = host.scrollTop, h = host.clientHeight || 600;
    const a = Math.max(0, Math.floor(top / rowH) - 6), b = Math.min(n - 1, Math.ceil((top + h) / rowH) + 6);
    for (const [i, e] of live) if (i < a || i > b) { e.remove(); live.delete(i); }
    for (let i = a; i <= b; i++) if (!live.has(i)) { const e = make(i); e.style.top = i * rowH + 'px'; rows.appendChild(e); live.set(i, e); }
    markPlaying();
  }
  host.addEventListener('scroll', update, { passive: true });
  new ResizeObserver(update).observe(host);
  update();
}
function trackRow(list, i, opts = {}) {
  const t = list[i];
  const r = el('div', 'row'); r.dataset.id = t.id;
  const noTxt = opts.num ? (t.track_no || i + 1) : i + 1;
  r.innerHTML = `<div class="no"><span>${noTxt}</span><b class="pl">▶</b></div>
    <div class="tc"><div class="tcv"></div><div style="min-width:0"><div class="tt">${esc(t.title)}</div><div class="ta">${esc(t.artist)}</div></div></div>
    <div class="c">${esc(t.album)}</div><div class="c">${t.year || ''}</div><div class="d">${fmt(t.duration_ms)}</div>`;
  const slot = $('.tcv', r);
  if (opts.noCover) { slot.remove(); r.querySelector('.tc').style.paddingLeft = '0'; } else slot.replaceWith(cv(t.ck));
  const playHere = () => setQueue(list.map(x => x.id), i);
  r.addEventListener('dblclick', playHere); $('.no', r).addEventListener('click', playHere);
  r.addEventListener('contextmenu', e => {
    e.preventDefault();
    const items = [['Play', playHere], ['Play next', () => playNext([t.id])], ['Add to queue', () => addQueue([t.id])],
    ['Add to playlist…', () => pickPlaylist([t.id])], [likes.has(t.id) ? 'Unlike' : 'Like', () => toggleLike(t.id)],
    ['Go to album', () => go('album', t.ck)], ['Go to artist', () => go('artist', t.album_artist)]];
    if (opts.pl) items.push(['Remove from this playlist', async () => { await invoke('pl_remove', { id: opts.pl, trackId: t.id }); await loadPlaylists(); render(); }]);
    ctxMenu(e, items);
  });
  return r;
}
function ctxMenu(e, items) {
  const m = $('#ctx'); m.innerHTML = '';
  for (const [label, fn] of items) { const b = el('button', '', label); b.onclick = () => { m.classList.add('hidden'); fn(); }; m.appendChild(b); }
  m.classList.remove('hidden');
  m.style.left = Math.min(e.clientX, innerWidth - 200) + 'px'; m.style.top = Math.min(e.clientY, innerHeight - items.length * 36 - 20) + 'px';
}
addEventListener('click', () => $('#ctx').classList.add('hidden'));
addEventListener('blur', () => $('#ctx').classList.add('hidden'));

/* ================= navigation ================= */
let mode = 'music';
let view = { name: 'home', arg: null }; const stack = [];
const NAV = {
  music: [['home', '⌂', 'Home'], ['songs', '♫', 'Songs'], ['albums', '◉', 'Albums'], ['artists', '☺', 'Artists'], ['queue', '≡', 'Queue'], ['lyrics', '♬', 'Lyrics'], ['eq', '≋', 'Equalizer'], ['folders', '▣', 'Folders']],
  watch: [['whome', '⌂', 'Home'], ['movies', '▶', 'Movies'], ['shows', '▤', 'Shows'], ['wfolders', '▣', 'Folders']],
};
function renderNav() {
  const nav = $('#nav'); nav.innerHTML = '';
  for (const [v, ic, label] of NAV[mode]) { const b = el('button', '', `<i>${ic}</i>${label}`); b.dataset.v = v; b.onclick = () => go(v); nav.appendChild(b); }
  $('#mMusic').classList.toggle('on', mode === 'music'); $('#mWatch').classList.toggle('on', mode === 'watch');
  renderPls();
}
function setMode(m, push = true) {
  if (m === mode) return; mode = m; invoke('kv_set', { key: 'mode', value: m }); renderNav();
  stack.length = 0; view = { name: m === 'music' ? 'home' : 'whome', arg: null }; $('#search').value = ''; render();
}
function go(name, arg = null, push = true) {
  if (push) stack.push(view);
  view = { name, arg }; if (name !== 'search') $('#search').value = '';
  render();
}
function highlightNav() {
  const map = { album: 'albums', artist: 'artists', wshow: 'shows' };
  document.querySelectorAll('#nav button').forEach(b => b.classList.toggle('on', b.dataset.v === (map[view.name] || view.name)));
  document.querySelectorAll('#pls .pi').forEach(b => b.classList.remove('on'));
  $('#bLyrics').classList.toggle('on', view.name === 'lyrics'); $('#bEq').classList.toggle('on', view.name === 'eq');
}
const VIEWS = {
  home: vHome, songs: vSongs, albums: vAlbums, artists: vArtists, album: vAlbum, artist: vArtist, queue: vQueue, folders: vFolders, search: vSearch,
  playlist: vPlaylist, lyrics: vLyrics, eq: vEq, whome: vWHome, movies: vMovies, shows: vShows, wshow: vWShow, wfolders: vWFolders,
};
function render() {
  const v = $('#view'); v.innerHTML = ''; v.className = ''; v.scrollTop = 0; highlightNav();
  const name = view.name;
  if (mode === 'music' && !tracks.length && ['home', 'songs', 'albums', 'artists', 'queue'].includes(name)) return vEmpty(v, 'music');
  VIEWS[name](v); markPlaying(); renderPls();
}
function vEmpty(v, kind) {
  const m = kind === 'music';
  v.innerHTML = `<div class="empty"><b>${m ? 'Your music library is empty' : 'No videos yet'}</b>${m ? 'Add a music folder and PlayBox will index it in seconds.' : 'Add a folder with movies or shows. Episodes are grouped automatically (Show.S01E02.mkv).'}<br><br><button class="pill" id="addF">${m ? 'Add music folder' : 'Add video folder'}</button></div>`;
  $('#addF').onclick = m ? addFolder : addVFolder;
}

/* ================= music views ================= */
function albumCard(a) {
  const c = el('div', 'card'); c.appendChild(cv(a.ck));
  c.insertAdjacentHTML('beforeend', `<div class="n">${esc(a.name)}</div><div class="s">${esc(a.artist)}${a.year ? ' · ' + a.year : ''}</div><div class="go">▶</div>`);
  c.onclick = () => go('album', a.ck);
  $('.go', c).onclick = e => { e.stopPropagation(); setQueue(a.tracks.map(t => t.id), 0); };
  c.oncontextmenu = e => { e.preventDefault(); const ids = a.tracks.map(t => t.id); ctxMenu(e, [['Play', () => setQueue(ids, 0)], ['Play next', () => playNext(ids)], ['Add to queue', () => addQueue(ids)], ['Add to playlist…', () => pickPlaylist(ids)]]); };
  return c;
}
function artistCard(ar) {
  const c = el('div', 'card round'); c.appendChild(cv(ar.albums[0].ck));
  c.insertAdjacentHTML('beforeend', `<div class="n">${esc(ar.name)}</div><div class="s">${ar.albums.length} album${ar.albums.length > 1 ? 's' : ''} · ${ar.count} songs</div>`);
  c.onclick = () => go('artist', ar.name); return c;
}
function grid(items, fn) { const g = el('div', 'cards'); items.forEach(i => g.appendChild(fn(i))); return g; }
function playShuffled(ids) { P.shuffle = true; updateModes(); setQueue(ids, (Math.random() * ids.length) | 0); }

function vHome(v) {
  const h = new Date().getHours();
  v.innerHTML = `<h1>${h < 5 ? 'Late night' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening'}</h1><button class="pill" id="shAll">⤮ Shuffle all ${tracks.length.toLocaleString()} songs</button>`;
  $('#shAll', v).onclick = () => playShuffled(tracks.map(t => t.id));
  const seen = new Set(), ra = [];
  for (const id of recent) { const t = byId.get(id); if (t && !seen.has(t.ck)) { seen.add(t.ck); ra.push(albumMap.get(t.ck)); if (ra.length >= 12) break; } }
  if (ra.length) { v.appendChild(el('h2', '', 'Jump back in')); v.appendChild(grid(ra, albumCard)); }
  v.appendChild(el('h2', '', 'Recently added')); v.appendChild(grid([...albums].sort((a, b) => b.added - a.added).slice(0, 12), albumCard));
  v.appendChild(el('h2', '', 'Artists')); v.appendChild(grid([...artists].sort((a, b) => b.count - a.count).slice(0, 8), artistCard));
}
let sortKey = 'title', sortDir = 1;
function vSongs(v) {
  v.classList.add('flex'); v.appendChild(el('h1', '', 'Songs'));
  const list = [...tracks];
  const keyf = { title: t => t.title, artist: t => t.artist, album: t => t.album, year: t => t.year, added: t => t.added, time: t => t.duration_ms };
  const k = keyf[sortKey];
  list.sort((a, b) => { const x = k(a), y = k(b); return (typeof x === 'number' ? x - y : String(x).localeCompare(String(y))) * sortDir; });
  const head = el('div', 'thead', '<span>#</span><span data-k="title">Title</span><span data-k="album">Album</span><span data-k="year">Year</span><span data-k="time" style="text-align:right">Time</span>');
  head.querySelectorAll('[data-k]').forEach(s => s.onclick = () => { if (sortKey === s.dataset.k) sortDir *= -1; else { sortKey = s.dataset.k; sortDir = 1; } render(); });
  v.appendChild(head);
  const host = el('div', 'vs'); v.appendChild(host);
  vlist(host, list.length, 52, i => trackRow(list, i));
}
function vAlbums(v) { v.appendChild(el('h1', '', 'Albums')); v.appendChild(grid(albums, albumCard)); }
function vArtists(v) { v.appendChild(el('h1', '', 'Artists')); v.appendChild(grid(artists, artistCard)); }
function trackTable(v, list, opts) {
  v.appendChild(el('div', 'thead', '<span>#</span><span>Title</span><span>Album</span><span>Year</span><span style="text-align:right">Time</span>'));
  const box = el('div', 'plain'); list.forEach((_, i) => box.appendChild(trackRow(list, i, opts))); v.appendChild(box);
}
function actions(v, ids, extra = []) {
  const play = el('button', 'pill', '▶ Play'); play.onclick = () => setQueue(ids, 0);
  const sh = el('button', 'pill ghost', '⤮ Shuffle'); sh.onclick = () => playShuffled(ids);
  v.append(play, sh, ...extra);
}
function vAlbum(v) {
  const a = albumMap.get(view.arg); if (!a) return go('albums', null, false);
  const h = el('div', 'hero'); h.appendChild(cv(a.ck));
  h.insertAdjacentHTML('beforeend', `<div><div class="sub">ALBUM</div><h1>${esc(a.name)}</h1><div class="sub"><a style="cursor:pointer;color:var(--text);font-weight:600" id="artL">${esc(a.artist)}</a> · ${a.year || ''} · ${a.tracks.length} songs · ${Math.round(a.duration / 60000)} min</div></div>`);
  v.appendChild(h);
  const ids = a.tracks.map(t => t.id);
  const pl = el('button', 'pill ghost', '＋ Playlist'); pl.onclick = () => pickPlaylist(ids);
  actions(v, ids, [pl]); $('#artL', v).onclick = () => go('artist', a.artist);
  trackTable(v, a.tracks, { num: true, noCover: true });
}
function vArtist(v) {
  const ar = artistMap.get(view.arg); if (!ar) return go('artists', null, false);
  v.appendChild(el('h1', '', esc(ar.name)));
  actions(v, ar.albums.flatMap(a => a.tracks).map(t => t.id));
  v.appendChild(el('h2', '', 'Albums')); v.appendChild(grid(ar.albums, albumCard));
}
function vQueue(v) {
  v.appendChild(el('h1', '', 'Queue'));
  if (!P.queue.length) return v.appendChild(el('div', 'empty', '<b>Queue is empty</b>Play something to get started.'));
  const upcoming = P.queue.slice(Math.max(0, P.qi)).slice(0, 300).map(id => byId.get(id)).filter(Boolean);
  v.appendChild(el('div', 'sub', `${P.queue.length - Math.max(0, P.qi)} songs · now playing + up next`));
  trackTable(v, upcoming, {});
}
async function vPlaylist(v) {
  const isLiked = view.arg === 'liked';
  const pl = isLiked ? { id: 'liked', name: 'Liked Songs' } : playlists.find(p => p.id === view.arg);
  if (!pl) return go('home', null, false);
  const idsRaw = isLiked ? likesOrder : await invoke('pl_tracks', { id: pl.id });
  const list = idsRaw.map(id => byId.get(id)).filter(Boolean);
  v.appendChild(el('h1', '', esc(pl.name))); v.appendChild(el('div', 'sub', `${list.length} songs`));
  const extra = [];
  if (!isLiked) {
    const rn = el('button', 'pill ghost', 'Rename'); rn.onclick = async () => { const n = await askText('Rename playlist', pl.name); if (n) { await invoke('pl_rename', { id: pl.id, name: n }); await loadPlaylists(); render(); } };
    const del = el('button', 'pill ghost', 'Delete'); del.onclick = async () => { await invoke('pl_delete', { id: pl.id }); await loadPlaylists(); go('home'); };
    extra.push(rn, del);
  }
  if (list.length) actions(v, list.map(t => t.id), extra); else v.append(...extra);
  if (!list.length) return v.appendChild(el('div', 'empty', '<b>Nothing here yet</b>Right-click any song → Add to playlist / Like.'));
  v.appendChild(el('div', '', '<br>'));
  trackTable(v, list, { pl: isLiked ? null : pl.id });
}
async function vFolders(v) {
  v.appendChild(el('h1', '', 'Music folders'));
  v.appendChild(el('div', 'sub', 'PlayBox watches these folders. Re-scans only read files that changed.'));
  const add = el('button', 'pill', '＋ Add folder'); add.onclick = addFolder;
  const rs = el('button', 'pill ghost', '↻ Rescan'); rs.onclick = () => { invoke('rescan'); toast('Scanning…'); };
  v.append(el('div', '', '<br>'), add, rs, el('div', '', '<br>'));
  const fs = await invoke('get_folders');
  if (!fs.length) v.appendChild(el('div', 'empty', '<b>No folders yet</b>'));
  for (const f of fs) {
    const r = el('div', 'frow', `<span>${esc(f)}</span>`); const x = el('button', 'x', 'Remove');
    x.onclick = async () => { await invoke('remove_folder', { path: f }); await loadLibrary(); };
    r.appendChild(x); v.appendChild(r);
  }
}
async function addFolder() {
  const p = await window.__TAURI__.dialog.open({ directory: true, multiple: false, title: 'Choose your music folder' });
  if (p) { await invoke('add_folder', { path: p }); toast('Scanning…'); }
}
async function addVFolder() {
  const p = await window.__TAURI__.dialog.open({ directory: true, multiple: false, title: 'Choose a folder with movies or shows' });
  if (p) { await invoke('add_vfolder', { path: p }); toast('Scanning videos…'); }
}

/* ================= watch views ================= */
function vcard(v, opts = {}) {
  const isShow = opts.show;
  const pk = isShow ? opts.show.pk : v.pk, title = isShow ? opts.show.name : v.title;
  const c = el('div', 'pcard'); const pst = poster(pk, title); c.appendChild(pst);
  const sub = isShow ? `${opts.show.eps.length} episodes` : (v.kind === 'episode' ? `${esc(v.show)} · ${epLabel(v)}` : (v.year || 'Movie'));
  const name = isShow ? opts.show.name : (v.kind === 'episode' && opts.entry ? v.show : v.title);
  pst.insertAdjacentHTML('beforeend', '<div class="go">▶</div>');
  c.insertAdjacentHTML('beforeend', `<div class="n">${esc(name)}</div><div class="s">${opts.entry && opts.entry.kind === 'next' ? 'Next up · ' + epLabel(v) : sub}</div>`);
  if (!isShow) { const f = fracOf(v); if (f > 0) pst.insertAdjacentHTML('beforeend', `<div class="pb"><b style="width:${f * 100}%"></b></div>`); }
  c.onclick = () => {
    if (isShow) return go('wshow', opts.show.pk);
    if (v.kind === 'episode') { const s = showMap.get(v.pk); playShowFrom(s, s.eps.indexOf(v), false); } else playMovie(v, false);
  };
  c.oncontextmenu = e => {
    e.preventDefault();
    if (isShow) return ctxMenu(e, [['Open', () => go('wshow', opts.show.pk)]]);
    ctxMenu(e, [['Play / Resume', () => c.click()], ['Play from start', () => { if (v.kind === 'episode') { const s = showMap.get(v.pk); playShowFrom(s, s.eps.indexOf(v), true); } else playMovie(v, true); }],
    ['Mark as watched', async () => { await invoke('mark_watched', { path: v.path, watched: true }); await loadProgress(); render(); }],
    ['Mark as unwatched', async () => { await invoke('mark_watched', { path: v.path, watched: false }); await loadProgress(); render(); }]]);
  };
  return c;
}
function row(title, cards) {
  if (!cards.length) return; const f = document.createDocumentFragment();
  f.appendChild(el('h2', '', title)); const r = el('div', 'hrow'); cards.forEach(c => r.appendChild(c)); f.appendChild(r); return f;
}
function banner(entry) {
  const v = entry.v; const isEp = v.kind === 'episode';
  const pk = v.pk, title = isEp ? v.show : v.title;
  const b = el('div', 'banner'); const bg = el('div', 'bg'); bg.appendChild(poster(pk, title)); b.appendChild(bg);
  const inn = el('div', 'in'); inn.appendChild(poster(pk, title));
  const info = el('div', '', `<div class="sub">${entry.kind === 'resume' ? 'CONTINUE WATCHING' : entry.kind === 'next' ? 'NEXT UP' : 'FEATURED'}</div><h1>${esc(title)}</h1><div class="sub">${isEp ? epLabel(v) + ' · ' + esc(v.title) : (v.year || 'Movie')}</div>`);
  const play = el('button', 'pill', entry.kind === 'resume' ? '▶ Resume' : '▶ Play');
  play.onclick = () => { if (isEp) { const s = showMap.get(v.pk); playShowFrom(s, s.eps.indexOf(v), false); } else playMovie(v, false); };
  info.appendChild(play); inn.appendChild(info); b.appendChild(inn); return b;
}
function vWHome(v) {
  if (!hasEngine) v.appendChild(el('div', 'warn', 'Video engine <code>libmpv-2.dll</code> was not found next to PlayBox. Browsing works, playback will not.'));
  if (!videos.length) return vEmpty(v, 'watch');
  const cont = continueList();
  const feat = cont[0] || { v: [...videos].sort((a, b) => b.added - a.added)[0], kind: 'new' };
  v.appendChild(banner(feat));
  const r1 = row('Continue watching', cont.slice(0, 20).map(e => vcard(e.v, { entry: e }))); if (r1) v.appendChild(r1);
  const r2 = row('Movies', movies.slice(0, 30).map(m => vcard(m))); if (r2) v.appendChild(r2);
  const r3 = row('Shows', shows.slice(0, 30).map(s => vcard(null, { show: s }))); if (r3) v.appendChild(r3);
  const r4 = row('Recently added', [...videos].filter(x => x.kind === 'movie').sort((a, b) => b.added - a.added).slice(0, 20).map(m => vcard(m))); if (r4) v.appendChild(r4);
}
function vMovies(v) {
  v.appendChild(el('h1', '', 'Movies'));
  if (!movies.length) return v.appendChild(el('div', 'empty', '<b>No movies found</b>Files without S01E02-style names are treated as movies.'));
  v.appendChild(grid(movies, m => { const c = vcard(m); c.style.width = 'auto'; return c; })).style.gridTemplateColumns = 'repeat(auto-fill,minmax(250px,1fr))';
}
function vShows(v) {
  v.appendChild(el('h1', '', 'Shows'));
  if (!shows.length) return v.appendChild(el('div', 'empty', '<b>No shows found</b>Name episodes like <code>Show.S01E02.mkv</code>.'));
  v.appendChild(grid(shows, s => { const c = vcard(null, { show: s }); c.style.width = 'auto'; return c; })).style.gridTemplateColumns = 'repeat(auto-fill,minmax(250px,1fr))';
}
function vWShow(v) {
  const s = showMap.get(view.arg); if (!s) return go('shows', null, false);
  const b = el('div', 'banner'); const bg = el('div', 'bg'); bg.appendChild(poster(s.pk, s.name)); b.appendChild(bg);
  const inn = el('div', 'in'); inn.appendChild(poster(s.pk, s.name));
  const seasons = new Set(s.eps.map(e => e.season)).size;
  const info = el('div', '', `<div class="sub">SHOW</div><h1>${esc(s.name)}</h1><div class="sub">${seasons} season${seasons > 1 ? 's' : ''} · ${s.eps.length} episodes</div>`);
  let idx = s.eps.findIndex(e => { const p = prog.get(e.path); return !p || !p.watched; }); if (idx < 0) idx = 0;
  const any = s.eps.some(e => prog.has(e.path));
  const play = el('button', 'pill', (any ? '▶ Resume ' : '▶ Play ') + epLabel(s.eps[idx])); play.onclick = () => playShowFrom(s, idx, false);
  info.appendChild(play); inn.appendChild(info); b.appendChild(inn); v.appendChild(b);
  let curSeason = null;
  s.eps.forEach((e, i) => {
    if (e.season !== curSeason) { curSeason = e.season; v.appendChild(el('h2', '', e.season ? 'Season ' + e.season : 'Episodes')); }
    const p = prog.get(e.path); const f = fracOf(e);
    const r = el('div', 'eprow', `<div class="sub">${e.episode}</div><div>${esc(e.title)}</div><div class="sub">${p && p.dur_ms ? Math.round(p.dur_ms / 60000) + ' min' : ''}</div><div class="chk">${p && p.watched ? '✓' : ''}</div>${f > 0 ? `<div class="pbar"><b style="width:${f * 100}%"></b></div>` : ''}`);
    r.onclick = () => playShowFrom(s, i, false);
    r.oncontextmenu = ev => { ev.preventDefault(); ctxMenu(ev, [['Play from here', () => playShowFrom(s, i, false)], ['Play from start', () => playShowFrom(s, i, true)],
    ['Mark as watched', async () => { await invoke('mark_watched', { path: e.path, watched: true }); await loadProgress(); render(); }],
    ['Mark as unwatched', async () => { await invoke('mark_watched', { path: e.path, watched: false }); await loadProgress(); render(); }]]); };
    v.appendChild(r);
  });
}
async function vWFolders(v) {
  v.appendChild(el('h1', '', 'Video folders'));
  v.appendChild(el('div', 'sub', 'Movies and episodes are grouped from file names. Put poster.jpg / folder.jpg next to your files for local posters.'));
  if (!hasEngine) v.appendChild(el('div', 'warn', 'Video engine <code>libmpv-2.dll</code> not found next to PlayBox.'));
  const add = el('button', 'pill', '＋ Add folder'); add.onclick = addVFolder;
  const rs = el('button', 'pill ghost', '↻ Rescan'); rs.onclick = () => { invoke('rescan_videos'); toast('Scanning videos…'); };
  v.append(el('div', '', '<br>'), add, rs, el('div', '', '<br>'));
  const fs = await invoke('get_vfolders');
  for (const f of fs) {
    const r = el('div', 'frow', `<span>${esc(f)}</span>`); const x = el('button', 'x', 'Remove');
    x.onclick = async () => { await invoke('remove_vfolder', { path: f }); await loadVideos(); render(); };
    r.appendChild(x); v.appendChild(r);
  }
  v.appendChild(el('h2', '', 'Online posters (optional)'));
  v.appendChild(el('div', 'sub', 'Paste your own free TMDB API key to download posters. Only movie/show titles are sent to TMDB, and only if a key is set.'));
  const inp = el('input', 'txt'); inp.placeholder = 'TMDB API key'; inp.value = await invoke('kv_get', { key: 'tmdb_key' }) || ''; inp.onkeydown = e => e.stopPropagation();
  const sv = el('button', 'pill ghost', 'Save & fetch posters'); sv.onclick = async () => { await invoke('kv_set', { key: 'tmdb_key', value: inp.value.trim() }); invoke('rescan_videos'); toast('Fetching posters…'); };
  v.append(inp, sv);
}

/* ================= search ================= */
function vSearch(v) {
  const q = view.arg.toLowerCase().trim(); const words = q.split(/\s+/);
  v.appendChild(el('h1', '', `Results for “${esc(view.arg)}”`));
  const ts = tracks.filter(t => words.every(w => t._s.includes(w)));
  const al = albums.filter(a => words.every(w => (a.name + ' ' + a.artist).toLowerCase().includes(w))).slice(0, 12);
  const ar = artists.filter(a => words.every(w => a.name.toLowerCase().includes(w))).slice(0, 8);
  const mv = movies.filter(m => words.every(w => m.title.toLowerCase().includes(w))).slice(0, 20);
  const sh = shows.filter(s => words.every(w => s.name.toLowerCase().includes(w))).slice(0, 20);
  const vid = () => {
    const r = row('Movies', mv.map(m => vcard(m))); if (r) v.appendChild(r);
    const r2 = row('Shows', sh.map(s => vcard(null, { show: s }))); if (r2) v.appendChild(r2);
  };
  const mus = () => {
    if (ar.length) { v.appendChild(el('h2', '', 'Artists')); v.appendChild(grid(ar, artistCard)); }
    if (al.length) { v.appendChild(el('h2', '', 'Albums')); v.appendChild(grid(al, albumCard)); }
    if (ts.length) { v.appendChild(el('h2', '', `Songs (${ts.length})`)); trackTable(v, ts.slice(0, 100), {}); }
  };
  if (!ts.length && !al.length && !ar.length && !mv.length && !sh.length) return v.appendChild(el('div', 'empty', '<b>No results</b>Try a different spelling.'));
  if (mode === 'watch') { vid(); mus(); } else { mus(); vid(); }
}

/* ================= open files (dialog, drag & drop, command line) ================= */
const AUDIO_EXT = ['mp3', 'flac', 'm4a', 'aac', 'ogg', 'wav', 'aiff', 'aif', 'caf'];
const VIDEO_EXT = ['mkv', 'mp4', 'avi', 'mov', 'webm', 'm4v', 'wmv', 'ts', 'flv', 'mpg', 'mpeg'];
const extOf = p => (p.split('.').pop() || '').toLowerCase();
let adhoc = 0;
async function openPaths(paths) {
  if (!paths || !paths.length) return;
  const vids = paths.filter(p => VIDEO_EXT.includes(extOf(p))), auds = paths.filter(p => AUDIO_EXT.includes(extOf(p)));
  if (!vids.length && !auds.length) return toast('Unsupported file type');
  if (vids.length) { await playVideos(vids.map(path => ({ path })), 0); return; }
  const ids = [];
  for (const p of auds) {
    const t = await invoke('probe_audio', { path: p }); if (!t) continue;
    t.id = -(++adhoc); t._s = ''; byId.set(t.id, t); ids.push(t.id);
  }
  if (ids.length) setQueue(ids, 0);
}
async function openDialog() {
  const sel = await window.__TAURI__.dialog.open({ multiple: true, title: 'Open media file(s)', filters: [{ name: 'Media files', extensions: [...AUDIO_EXT, ...VIDEO_EXT] }, { name: 'Audio', extensions: AUDIO_EXT }, { name: 'Video', extensions: VIDEO_EXT }] });
  if (sel) openPaths(Array.isArray(sel) ? sel : [sel]);
}
$('#openF').onclick = openDialog;
listen('open-files', ({ payload }) => openPaths(payload));
try {
  window.__TAURI__.webview.getCurrentWebview().onDragDropEvent(e => {
    const t = e.payload.type;
    if (t === 'enter' || t === 'over') { if (!$('#drop')) document.body.appendChild(el('div', '', 'Drop to play')).id = 'drop'; }
    else { $('#drop')?.remove(); if (t === 'drop') openPaths(e.payload.paths); }
  });
} catch { }

/* ================= wiring ================= */
$('#mMusic').onclick = () => setMode('music'); $('#mWatch').onclick = () => setMode('watch');
$('#back').onclick = () => { if (stack.length) { view = stack.pop(); render(); } };
let st = null;
$('#search').addEventListener('input', e => {
  clearTimeout(st); const q = e.target.value;
  st = setTimeout(() => { if (q.trim()) { if (view.name !== 'search') stack.push(view); view = { name: 'search', arg: q }; render(); } else if (view.name === 'search') { view = stack.pop() || { name: 'home' }; render(); } }, 120);
});
$('#bPlay').onclick = () => (V ? vui('toggle') : toggle()); $('#bNext').onclick = () => (V ? vui('next') : next()); $('#bPrev').onclick = () => (V ? vui('prev') : prev());
$('#bBack').onclick = () => skipBy(-1); $('#bFwd').onclick = () => skipBy(1);
$('#skipSel').onchange = e => { setSkip(e.target.value, true); e.target.blur(); };
$('#bCompact').onclick = () => (videoActive ? vui('compact') : toggleMini());
$('#bShuffle').onclick = toggleShuffle; $('#bRepeat').onclick = cycleRepeat;
$('#bLike').onclick = () => { const c = cur(); if (c) toggleLike(c.id); };
$('#bLyrics').onclick = () => { setModeSilent('music'); go('lyrics'); };
$('#bEq').onclick = () => { setModeSilent('music'); go('eq'); };
$('#bMini').onclick = () => (V ? vui('expand') : toggleMini());
function setModeSilent(m) { if (mode !== m) { mode = m; invoke('kv_set', { key: 'mode', value: m }); renderNav(); } }
$('#bar').addEventListener('dblclick', e => { if (e.target.closest('.now')) { if (V) vui('expand'); else if (mini) toggleMini(); } });
const seekEl = $('#seek');
// While the pointer is down, playback updates must not move the knob.
seekEl.addEventListener('pointerdown', () => { seeking = true; });
for (const ev of ['pointerup', 'pointercancel']) addEventListener(ev, () => setTimeout(() => { seeking = false; }));
seekEl.addEventListener('input', () => { seeking = true; $('#tCur').textContent = fmt(seekEl.value / 1000 * nowDur()); setFill(seekEl); });
seekEl.addEventListener('change', () => {
  seeking = false; const d = nowDur(); if (!d) return;
  const ms = Math.round(seekEl.value / 1000 * d);
  if (V) { V.pos = ms; updateSeek(); vui('seekto', ms); } else seekTo(ms);
});
$('#volume').addEventListener('input', e => { if (V) { setFill(e.target); vui('volume', +e.target.value); } else setVolume(e.target.value / 100); });
let preMute = 0.8;
$('#volIcon').onclick = () => { if (V) return; if (P.vol > 0) { preMute = P.vol; setVolume(0); } else setVolume(preMute); };

addEventListener('keydown', e => {
  const tag = document.activeElement && document.activeElement.tagName;
  const typing = tag === 'INPUT' && document.activeElement.type !== 'range';
  if (e.ctrlKey && e.key.toLowerCase() === 'o') { e.preventDefault(); openDialog(); return; }
  if ((e.key === '/' && !typing) || (e.ctrlKey && e.key.toLowerCase() === 'k')) { e.preventDefault(); $('#search').focus(); $('#search').select(); return; }
  if (e.key === 'Escape') { if (typing) document.activeElement.blur(); else if (V) vui('expand'); else if (mini) toggleMini(); return; }
  if (e.altKey && e.key === 'ArrowLeft') { $('#back').click(); return; }
  if (typing) return;
  switch (e.key) {
    case ' ': e.preventDefault(); $('#bPlay').click(); break;
    case 'ArrowRight': e.preventDefault(); e.ctrlKey ? $('#bNext').click() : skipBy(1); break;
    case 'ArrowLeft': e.preventDefault(); e.ctrlKey ? $('#bPrev').click() : skipBy(-1); break;
    case 'ArrowUp': if (e.ctrlKey) { e.preventDefault(); setVolume(P.vol + .05); } break;
    case 'ArrowDown': if (e.ctrlKey) { e.preventDefault(); setVolume(P.vol - .05); } break;
    case 'm': case 'M': $('#volIcon').click(); break;
    case 's': case 'S': toggleShuffle(); break;
    case 'r': case 'R': cycleRepeat(); break;
    case 'l': case 'L': $('#bLyrics').click(); break;
  }
});

/* ---- engine events ---- */
listen('player-state', ({ payload }) => {
  if (!P.loaded || V || Date.now() - (P.seekAt || 0) < 250) return;
  P.pos = payload.pos_ms; P.playing = payload.playing; updatePlayBtn(); updateSeek();
  if (Date.now() - (listen.lastSave || 0) > 5000) { listen.lastSave = Date.now(); saveNow(); }
});
listen('track-changed', ({ payload }) => {
  if (P.next >= 0 && byId.get(P.queue[P.next])?.path === payload.path) {
    P.qi = P.next; P.pos = 0; P.playing = true;
    invoke('record_play', { trackId: P.queue[P.qi] }); recent.unshift(P.queue[P.qi]);
    armNext(); updateNow(); saveSoon();
  }
});
listen('track-ended', () => { P.loaded = false; P.playing = false; const n = nextIndex(true); if (n >= 0 && P.repeat !== 0) playIndex(n); else { P.pos = 0; updatePlayBtn(); updateSeek(); } });
listen('player-error', ({ payload }) => toast(payload));
listen('audio-device', ({ payload }) => { toast(payload); if (/paused/i.test(payload)) { P.playing = false; updatePlayBtn(); } });
listen('media-key', ({ payload }) => (V ? { toggle: () => vui('toggle'), next: () => vui('next'), prev: () => vui('prev'), stop: () => vui('stop') } : { toggle, next, prev, stop: () => { if (P.playing) toggle(); } })[payload]?.());

let rt = null; const refreshWatch = () => { clearTimeout(rt); rt = setTimeout(async () => { await loadProgress(); if (mode === 'watch' && ['whome', 'wshow'].includes(view.name)) { const y = $('#view').scrollTop; render(); $('#view').scrollTop = y; } }, 300); };
listen('video-error', ({ payload }) => toast(payload));
listen('video-started', () => { videoActive = true; toast('Playing in the PlayBox player window'); });
listen('video-state', ({ payload: p }) => { prog.set(p.path, { path: p.path, pos_ms: p.pos_ms, dur_ms: p.dur_ms, watched: 0, updated: Math.floor(Date.now() / 1000) }); });
listen('video-changed', refreshWatch); listen('video-closed', () => { videoActive = false; refreshWatch(); });
listen('video-state', ({ payload }) => { videoActive = true; videoCompactTick(payload); });
listen('video-compact', ({ payload }) => setVideoCompact(payload));
listen('skip-changed', ({ payload }) => setSkip(payload));

let wasScanning = false, wasVScanning = false;
function scanUi(label, p, flag) {
  const s = $('#scan');
  if (p.finished) { s.classList.add('hidden'); return false; }
  s.classList.remove('hidden');
  s.innerHTML = `${label} ${p.done.toLocaleString()} / ${p.total.toLocaleString()}<div class="bar"><b style="width:${p.total ? p.done / p.total * 100 : 0}%"></b></div>`; return true;
}
listen('scan-progress', ({ payload: p }) => { const was = wasScanning; wasScanning = scanUi('Indexing music…', p); if (p.finished && (p.total > 0 || was)) loadLibrary(); });
listen('vscan-progress', ({ payload: p }) => { const was = wasVScanning; wasVScanning = scanUi('Indexing videos…', p); if (p.finished && (p.total > 0 || was)) loadVideos(); });

/* ---- boot ---- */
(async function boot() {
  setFill($('#volume')); setFill($('#seek'));
  try { setSkip(await invoke('kv_get', { key: 'skip' })); } catch { }
  try { if (await invoke('video_compact')) { videoActive = true; setVideoCompact(true); } } catch { }
  try { hasEngine = await invoke('video_has_engine'); } catch { }
  try { const m = await invoke('kv_get', { key: 'mode' }); if (m === 'watch') { mode = 'watch'; view = { name: 'whome', arg: null }; } } catch { }
  renderNav();
  await loadEq();
  await loadVideos();
  await loadLibrary();
  try { openPaths(await invoke('take_pending_open')); } catch { }
})();
