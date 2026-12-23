<p align="center">
  <img src="src-tauri/icons/source/beside.svg" width="240" height="240" alt="BeSide logo">
</p>

<h1 align="center">BeSide</h1>
<h3 align="center">Music player · Beta 0.9</h3>

<p align="center">
  A desktop music player for your own collection: as powerful as foobar2000 or MusicBee,<br>
  as easy to use as Spotify, Tidal or Apple Music.
</p>

---

**BeSide** takes its name from the B-side of a record, where the gems away from the hits live, and from
*beside*: the music at your side. It plays your local files, keeps your library fast with tens of
thousands of tracks, and adds the things a collector and DJ wants: a search you understand at once,
a beautiful album view, quick playlists, smart playlists, scrobbling, harmonic mixing helpers for DJs
and tools for audiophiles: DSD playback, an exclusive bit-perfect output mode with native DSD (DoP),
equalizer, output device choice, a signal path view and a sound quality check that measures dynamic
range and spots fake hi-res or MP3-sourced "lossless" files. Your Navidrome server can join in as a
second source, internet radio is built in, AutoMix keeps the music going, and a library doctor repairs
broken tags with a backup of every file it touches.

> **Beta:** BeSide is feature-complete for daily use but still being polished. Expect rough edges,
> and keep a backup of your music files if you let it write tags.

<p align="center">
  <img src="docs/screenshots/album.png" alt="Album view with ratings, comments and quality badges" width="900">
</p>

| Albums | Search |
| --- | --- |
| <img src="docs/screenshots/albums.png" alt="Album grid" width="440"> | <img src="docs/screenshots/search.png" alt="Search results grouped into albums, artists and tracks" width="440"> |

### For DJs

Keys in Camelot notation, BPM, and "matching tracks" for the selected song: compatible keys on the
Camelot wheel and BPM within ±6 %, right in the detail panel.

<p align="center">
  <img src="docs/screenshots/dj.png" alt="DJ tab in the detail panel with matching tracks by key and BPM" width="900">
</p>

### For audiophiles

| Signal path | Equalizer |
| --- | --- |
| <img src="docs/screenshots/signal.png" alt="Signal path from the file to the output device" width="440"> | <img src="docs/screenshots/eq.png" alt="10-band equalizer with presets" width="440"> |
| What happens to the sound on its way to your DAC: resampling, ReplayGain, EQ, volume, or "bit-perfect" in exclusive mode. | Ten bands, presets of your own and automatic headroom so nothing clips. |

| Sound quality check | Spectrogram |
| --- | --- |
| <img src="docs/screenshots/quality.png" alt="DR values per track and album, a suspicious track flagged" width="440"> | <img src="docs/screenshots/spectrogram.png" alt="Spectrogram with a hard cut at 16 kHz" width="440"> |
| DR value per track and album; lossless files that look converted from MP3, upsampled or padded to 24 bit are flagged. | The whole track at a glance: a sharp edge at 16 kHz gives away an MP3 source. |

### Library doctor

Finds broken umlauts, albums split in two, compilations without "Various Artists", mixed years, missing
track numbers and missing covers. Nothing is written until you pick the changes; every file is backed up
first, the audio data is verified unchanged afterwards, and any change can be undone in the write history.

<p align="center">
  <img src="docs/screenshots/doctor.png" alt="Library doctor with findings and their folders" width="900">
</p>

| Internet radio | Find a cover |
| --- | --- |
| <img src="docs/screenshots/radio.png" alt="Radio view with saved stations and a station search" width="440"> | <img src="docs/screenshots/cover.png" alt="Cover search with candidates from MusicBrainz and Discogs" width="440"> |
| Your own stations, a search in the free radio-browser.info directory and the current song title live. | Covers from the Cover Art Archive and Discogs for one song or one album, with all details on hover. |

### Statistics

<p align="center">
  <img src="docs/screenshots/stats.png" alt="Listening statistics" width="900">
</p>

<sub>The screenshots show an invented demo library; `scripts/screenshots.sh` recreates them.</sub>

## Features

**Library**
- Pick your music folders; the scan runs in the background and never blocks the UI.
- Folders are watched: new, changed and removed files show up automatically.
- Compilations stay together: tracks in one folder with the same album title but different artists become one album (under their common main artist or "Various Artists"); the compilation flag and spellings like "VA" are understood.
- Tags and covers are read with [lofty](https://github.com/Serial-ATA/lofty-rs) into SQLite; covers are cached as thumbnails.
- Views: albums (cover grid), album detail, artists, tracks, genres, folders, radio, statistics.
- Album grid in three cover sizes; an A–Z rail jumps through long lists of albums, artists and genres.
- Artist pages sorted by release type: albums, EPs, singles, live albums and compilations (from `RELEASETYPE` or the compilation flag), plus "Appears on" for albums by others.
- Statistics: listening time, top artists, albums and tracks (save them as a playlist), plays over time, when you listen (weekday × hour), genres, library figures and tracks worth rediscovering; per week, month, year or all time, plus a review of past years.
- Duplicates: finds the same recording twice within an album (e.g. as FLAC and as MP3), suggests the best version and, only after you confirm, merges ratings, play counts and playlist entries into it and moves the other files to the recycle bin. The same song on another edition or another album (best-of, live album, sampler) is not counted, but can be shown with a switch; re-recordings are versions of their own.
- Library doctor: finds broken characters (UTF-8 read as Latin-1, "BjÃ¶rk"), albums split by a differing album artist or spelling, compilations without "Various Artists", different years within an album, missing or duplicate track numbers (proposed only from unambiguous file names) and missing covers. Checking reads only the database; fixes are shown old → new per file and field, with only empty fields preselected. The doctor only changes tags: it never deletes, moves or renames files.
- Safety net for every batch of tag changes (doctor, tag editor, Discogs, covers, lyrics): each file is copied before it is written, the audio packets are compared before and after (a mismatch restores the copy at once), and the write history can undo a batch. Backup space is limited in Settings (off, 1–10 GB, default 2 GB; kept at most 30 days) and can be cleared at any time.
- Stays responsive with 50,000+ tracks (virtualised lists, search under 50 ms).

**Playback**
- FLAC, MP3, WAV, AAC/M4A and ALAC, decoded with [symphonia](https://github.com/pdeljanov/Symphonia).
- DSD as DSF and DFF (DSD64, DSD128, DSD256) with BeSide's own reader: converted to PCM (88.2 or 176.4 kHz) or, in exclusive mode, passed to the DAC natively as DoP.
- Gapless playback: the next track is decoded ahead and joined seamlessly.
- Crossfade of 0–12 s between tracks; never within an album and never in exclusive mode.
- AutoMix: when the last track of the queue starts, five similar tracks from your library are added (by genre, years, BPM, shared playlists and what you usually play next), skipping what you heard in the last 24 hours and low-rated tracks; tracks you often skip come up less.
- Skips are counted ("Next" before a track counts as played) and can be used in smart playlists.
- Internet radio: save your own stations, search the free [radio-browser.info](https://www.radio-browser.info) directory by name or genre, or add a stream address (`.pls` and `.m3u` are resolved). The song title the station sends is shown live; radio is not scrobbled.
- ReplayGain from tags, track or album mode. Tracks without it can be measured by BeSide (EBU R128 with true peak, albums gated as a whole, on request); the tags win unless you prefer the measurement.
- Library backup: ratings, comments, plays, playlists and settings are copied every 7 days and before every update that changes the database (the last two are kept); save a copy anywhere or restore one from the settings.
- Queue panel, media keys, volume, seeking. The queue and position are kept across restarts.
- 10-band equalizer (31 Hz–16 kHz, ±12 dB) with preamp, automatic headroom against clipping and presets, including your own; changes are heard at once. Optionally its own settings per output device, applied when the sound moves to it.
- Headphone correction from [AutoEq](https://github.com/jaakkopasanen/AutoEq): search your headphones, and the measured correction runs as a parametric EQ under the ten bands (also per output device).
- Mini player: a small frameless window with cover, transport, progress and volume, optionally always on top; stacks when narrow, side by side when wide.
- Window size and position are remembered.
- Open audio files from Explorer/Finder ("Open with"); files outside your library play without being added.
- Spectrum analyser in the player bar (LED segments, bars or off), FFT in Rust; also works with native DSD (DoP).
- Player bar with title, artist and album of the playing track and stars to rate it: click the title or the album to open the album at that track, the artist to open the artist page, the cover for a large view with lyrics and details.
- The play button is a little record that turns at 33⅓ rpm.

**Album view and editing**
- Album header with large cover, year, track count, total length and an album rating averaged from the rated tracks (half stars, e.g. "4.2 · from 6 of 10 tracks"); the album artist opens the artist page.
- Rate tracks with five stars right in the row; click the set star again to clear it.
- Comments: truncated in the list, full text in a popover on hover or focus, edit with a double-click.
- Quality badge per track (e.g. "FLAC · 912 kbps · 44.1 kHz"), lossless formats highlighted, Hi-Res marked.
- An "E" next to tracks with explicit lyrics (iTunes advisory or `RATING=Explicit` from download tools).
- Columns can be shown/hidden, resized and sorted; multi-select with Ctrl/Cmd and Shift.
- Detail panel for the selected track: full comment, play count and last played, composer and credits from the tags, lyrics (synced lyrics follow along and let you jump to a line, word by word where the lyrics are word-timed) and a DJ tab.
- Tag editor for one or many files at once, including covers. Ratings and comments can be written back into the files (optional).
- Ratings already in your files (e.g. from MusicBee, iTunes/Apple Music, foobar2000 or Mp3tag) are picked up on scan, in FLAC both on the 1–5 and the 0–100 scale; ratings set in BeSide are kept on a rescan.

**Search**
- One field for everything: artists, albums, titles, genres and comments, with results while you type, grouped into albums, artists and tracks.
- Remember a line but not the title? Type it: lyrics in your files are searched too, with the matching line shown.
- Typo-tolerant ("Beatels" finds "Beatles") and umlaut-aware (ä = ae).
- Filter chips for genre, rating, format, Hi-Res, BPM range and key.
- Save the current search with its chips as a smart playlist.

**Playlists and smart playlists**
- Add a song, a selection or a whole album in one move: drag & drop onto a playlist, right-click "Add to playlist" with search and recently used lists on top, keyboard shortcut (Ctrl/Cmd+P), or the "+ Playlist" button in the album header. Duplicates are pointed out.
- The quick picker shows check marks where the selected tracks already are: tick and untick several playlists, then save.
- Folders (nested), pinned favourites and a search in the sidebar; reorder by drag & drop.
- Import and export M3U/M3U8 playlists. On import, tracks are matched by path, then by file name, then by artist and title; anything not found is listed.
- Smart playlists with rules like Apple Music: field + condition + value, "all" or "any", nested groups, limits and sorting. Rules are translated to SQL and update live; the match count shows while you edit. Templates included.

**Navidrome**
- Your [Navidrome](https://www.navidrome.org) server as a second source (Subsonic API): sign in with address, user name and password; only a key derived from the password is stored.
- Tracks only on the server join the library like local ones (search, albums, smart playlists, ratings, playlists, statistics) with a small cloud in the quality column, and stream in original quality with seeking.
- Tracks you have locally appear once and play from the file; the server copy steps in when the file cannot be reached (e.g. the drive is not connected).
- Play only: ratings, play counts and scrobbles stay in BeSide. Synced on every start and on request.

**Scrobbling**
- [ListenBrainz](https://listenbrainz.org) (free, sign in with your personal token) and [Last.fm](https://www.last.fm), each on its own.
- "Now playing", the usual scrobble rule (track longer than 30 s, played for half its length or 4 minutes) and an offline queue that is sent later in batches.
- Optional: love tracks on Last.fm when you give them 5 stars.

**Enrichment**
- Lyrics from [LRCLIB](https://lrclib.net) for a song or an album: written into the file tag only after you confirm (only missing lyrics are preselected); synced lyrics optionally as a `.lrc` next to the song.
- Covers for a song or an album from the [Cover Art Archive](https://coverartarchive.org) (via MusicBrainz) and, with a Discogs token, from Discogs: pick one, compare with the current cover, then write.
- Tags from [Discogs](https://www.discogs.com): search a release, pick fields, compare old and new per track, then write.
- Artist info from [MusicBrainz](https://musicbrainz.org), an excerpt from Wikipedia (via Wikidata, in the UI language) and a Discogs image/profile.
- Recommendations under albums and artists: "In your library" (computed locally from genres, years, BPM, shared playlists and listening history) and "Discover" (similar artists via ListenBrainz).

**DJ tools**
- Keys shown as Camelot plus note name ("3A · Bbm"), switchable; Camelot, Open Key and note names are recognised.
- "Matching tracks" for a track: same key, ±1 on the Camelot wheel or relative major/minor, BPM within ±6 % (half/double tempo included).
- Export playlists as Serato crates (playlist folders become sub-crates).
- Detect missing BPM and keys from the audio, on request (Settings or right-click), running in the background; fills only empty fields, writing to tags is optional. BPM is mostly reliable, the key is an estimate.
- Danceability 0–100, estimated in the same analysis from the groove of bass and highs and the tempo: as a column, in the DJ tab and as a smart playlist field. Set your own value in the DJ tab; the estimate is kept and can be restored. An estimate, typically within ±15 points.

**For audiophiles**
- Choose the output device (e.g. your DAC); if it is unplugged, BeSide falls back to the system default and switches back when it returns.
- Exclusive mode (bit-perfect): BeSide takes the device for itself, without the system mixer (WASAPI exclusive on Windows, hog mode on macOS), and the device follows each track's sample rate and bit depth. Volume can be fixed at 100 % so you turn it down at the DAC or amplifier. If the device refuses, BeSide plays on in shared mode and tells you why.
- Native DSD over DoP (DSD over PCM) in exclusive mode, the way foobar2000 with the SACD plugin does it: EQ, ReplayGain and volume are bypassed automatically. Needs a DAC that supports DoP.
- Signal path: a click on the quality in the player bar shows the way from the file to the device (DSD conversion, sample rate conversion, ReplayGain, EQ, volume) and whether the sound arrives unchanged: "bit-perfect" only in exclusive mode with nothing in between.
- Hi-Res badge and filter (lossless with 24 bit or above 48 kHz), smart playlist fields for bit depth and sample rate.
- Sound quality check, on request and in the background: dynamic range (DR value, as the DR meter computes it) per track and album, and an authenticity check for lossless files: a hard cut below 20.5 kHz suggests an MP3/AAC source, nothing above 22–24 kHz in a high-rate file suggests upsampling, and 24-bit files that only use 16 bit are flagged. Always phrased as a suspicion.
- Spectrogram of any track in the detail panel.

**Interface**
- Dark design with an amber accent: pink, turquoise or any colour of your own, OLED black, compact lists, album headers tinted by the cover, and optionally an accent that follows the playing album.
- English and German.
- Checks for updates at startup (can be switched off) and installs them after you agree. Optional beta channel (under Updates in About): new features earlier, less tested, no easy way back.
- A search in the settings that also understands synonyms ("bit perfect" finds exclusive mode).
- Keyboard: Space play/pause, Ctrl/Cmd+F or K search, Alt+← back, Ctrl/Cmd+P add to playlist, Ctrl/Cmd+I edit tags, Esc clears the selection.

## Download

Installers for Windows and macOS are attached to the [releases](https://github.com/ctrl-alt-del-Till/beside/releases):
- **Windows**: `BeSide_<version>_x64-setup.exe` installs for your user only, without admin rights, into `%LOCALAPPDATA%\BeSide`. The `.msi` installs for all users into `C:\Program Files\BeSide`.
- **macOS** (Apple Silicon and Intel): `BeSide_<version>_universal.dmg`, drag BeSide into Applications.

Once installed, BeSide updates itself.

### First start: security warnings

The installers are not signed with a paid certificate, so Windows and macOS warn the first time. This is expected:
- **Windows** shows "Windows protected your PC" (SmartScreen): click "More info", then "Run anyway". This is needed once per download.
- **macOS** says BeSide "cannot be opened" or that Apple cannot check it: click "Done", then open System Settings → Privacy & Security, scroll down to the message about BeSide and click "Open Anyway". Confirm with your password. This is needed once.
  On macOS 14 and older, right-clicking BeSide in Applications and choosing "Open" also works.
  If macOS says the app "is damaged", run `xattr -dr com.apple.quarantine /Applications/BeSide.app` in Terminal, then open it again.

## Building from source

Requirements:
- [Rust](https://www.rust-lang.org/tools/install) (stable, edition 2024)
- [Node.js](https://nodejs.org) 20 or newer
- The [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system (on Windows: Microsoft C++ Build Tools and WebView2; on macOS: Xcode Command Line Tools)

```sh
git clone https://github.com/ctrl-alt-del-Till/beside.git
cd beside
npm install
npm run tauri dev      # run in development mode
npm run tauri build    # build an installer for your platform
```

Run the checks with:

```sh
npx tsc --noEmit        # type-check the frontend
cd src-tauri
cargo test              # Rust tests (search, ratings, smart playlists, scrobbling, …)
cargo clippy --all-targets
```

`npm run build` also regenerates `src/generated/licenses.json` and `public/third-party-licenses.txt` (the
licenses and their full texts shown under Settings → About BeSide) from `cargo metadata` and `package-lock.json`.

Tests marked `#[ignore]` are timing checks (10,000-file scan, search over 50,000 tracks) or need local audio files in `testdata/`. Run them with `cargo test --release -- --ignored --nocapture`.

### Releasing

1. Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`.
2. Commit, then tag and push: `git tag v0.9.3 && git push origin main v0.9.3`.
3. The release workflow builds the installers and `latest.json` into a draft release. Publish the draft on GitHub.

Betas: version `X.Y.Z-N` (e.g. `1.1.0-1`; the MSI installer only takes numbers after the dash), tag `v1.1.0-1`.
They are published at once as a pre-release. Then `scripts/update-channel.sh` points `beta.json` on the
fixed pre-release `update-channel` at the newer of the newest beta and the newest stable version; it runs
again whenever a stable release is published, so beta users get stable fixes too.

Updates are signed. The workflow needs the secrets `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (from `npx tauri signer generate`); the matching public key is in
`src-tauri/tauri.conf.json` under `plugins.updater.pubkey`. Losing the private key means existing
installations can no longer update themselves.

## Setting up the online services

All services are optional. Everything else works offline.

| Service | What it is used for | How to sign in |
| --- | --- | --- |
| ListenBrainz | Scrobbling, "Discover" recommendations | Personal token from [listenbrainz.org/settings](https://listenbrainz.org/settings/), in Settings |
| Last.fm | Scrobbling, loved tracks | Desktop sign-in in Settings; needs your own API key (see below) |
| Navidrome | Second source: stream your server's library | Address, user name and password, in Settings |
| Discogs | Tag import, artist images, covers | Personal token from [discogs.com/settings/developers](https://www.discogs.com/settings/developers), in Settings |
| LRCLIB, MusicBrainz, Cover Art Archive, Wikipedia, radio-browser.info | Lyrics, artist info, covers, radio stations | No sign-in needed |

**Last.fm API key:** Since December 2026, Last.fm only issues API keys to Pro subscribers. BeSide does not ship
a key. If you have one, create `lastfm.json` in the app's config folder:

```json
{ "api_key": "your key", "api_secret": "your secret" }
```

- Windows: `%APPDATA%\dev.musikplayer.app\lastfm.json`
- macOS: `~/Library/Application Support/dev.musikplayer.app/lastfm.json`

Without this file, Last.fm stays switched off. Never commit this file.

## Built with

[Tauri 2](https://tauri.app), Rust, React, TypeScript, Vite, SQLite (rusqlite, FTS5), symphonia, cpal, lofty,
notify, rustfft, wasapi, coreaudio-rs and TanStack Virtual.

Data from MusicBrainz, the Cover Art Archive, ListenBrainz, Discogs, Wikipedia (CC BY-SA), Wikidata, LRCLIB, radio-browser.info and AutoEq. The full list of data sources and software licenses is in the app under Settings → About BeSide.

## Status and roadmap

BeSide 0.9 is a beta. Planned before 1.0 and after:
- Sleep timer
- Sending music to UPnP/DLNA network players

## License

© 2026 ctrl-alt-del-Till. All rights reserved.

BeSide is free to use: download the installers from the releases and use them as you like. The source code is
published for transparency only; it is not under an open-source license, so it may not be copied, modified or
redistributed. Pull requests are not accepted for now.

BeSide uses open-source libraries under their own licenses (MIT, Apache-2.0, MPL-2.0 and others); the full list is in
the app under Settings → About BeSide.
