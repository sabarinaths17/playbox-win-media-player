# PlayBox

A music and video player for Windows: playlists, synced lyrics, a 10-band equalizer, resume where you stopped, subtitles, skip by 5, 10 or 15 seconds, and a compact mode. It plays the files on your PC; it does not stream.

**Download:** [latest installer](https://github.com/sabarinaths17/playbox-win-media-player/releases/latest) (Windows 10 or 11, 64-bit). The installer is not signed yet, so Windows may warn you: choose "More info", then "Run anyway".

## Build
Needs Rust, Node and `libmpv-2.dll` in `src-tauri/libs/` (from https://github.com/shinchiro/mpv-winbuild-cmake/releases).

    npm install
    npx tauri build

## Licence
Our code is GPL-3.0 (see [LICENSE.md](LICENSE.md)). Other parts keep their own licences ([THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)).
