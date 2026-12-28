# Spomori

A fast, lightweight, Rust-powered music player for **Windows & Android** combining Spotify catalog discovery, YouTube Music streaming, local lossless audio, and real-time DSP — built with **Tauri v2**, **Rust (`spomori-core`)**, **Svelte 5**, and **SQLite**.

## Highlights

- **Pure-Rust Dual-Deck DSP Engine (`spomori-core`)**
  - Lock-free `rtrb` + `cpal` stereo mixer with sample-accurate gapless handoff and equal-power crossfades
  - Variable speed (`0.5x–2.0x`), pitch shift, stereo Freeverb reverb, 10-band graphic EQ, soft limiter, and ReplayGain loudness normalization
  - Zero Electron, zero FFmpeg — 100% platform-agnostic core powering both Windows and Android (AAudio / Oboe)
- **Stupidly Fast Stream Loading**
  - Connection-pooled pure-Rust InnerTube `/youtubei/v1/player` fast-path with per-client cooldown circuit breaker
  - Seamless `rustypipe` + `yt-dlp` fallback (`kill_on_drop(true)`, zero zombie processes)
  - `expire=`-aware stream URL cache (5-minute safety margin), 64 KiB instant-start sparse range buffer, fingerprinted 256 KiB `.prewarm` sidecars, and 350 ms debounced hover pre-resolve
- **Anti-Slop Audio**
  - Optional SponsorBlock `music_offtopic` auto-skip (SQLite cached)
  - Optional pure-Rust RMS leading silence trim
  - Universal Trashbin for globally auto-skipping banned tracks or artists
- **Cinema Mode 2.0 & Lyrics Supremacy**
  - Fullscreen ambient 3-stop GPU-composited backdrop with auto-hiding HUD (3 s idle)
  - Real-time 32-band logarithmic FFT visualizer (**Bars** | **Mirrored Wave** | **Ambient**) with 0% CPU when hidden/minimized
  - Enhanced LRC word-by-word karaoke sweep, zero-dep **Romanize** toggle (Japanese Kana, Korean Hangul, Hindi Devanagari, Arabic, Cyrillic), and automatic offline `.lrc` caching
- **Power-User Library & Integrations**
  - Unified playlists mixing Spotify, YouTube Music, and local lossless files (`FLAC`, `MP3`, `Opus`, `Ogg`, `M4A`, `WAV`)
  - 1-click playlist deduplicator, timestamp bookmarks (`Ctrl+B`), and local **Wrapped Anytime** analytics (`7d` / `30d` / `all`)
  - Opt-in native Discord Rich Presence IPC, ListenBrainz & Last.fm scrobbling (credentials stored in OS keyring)
  - Frameless always-on-top **Floating Mini-Player** (`Alt+Shift+M`) whose WebView is completely destroyed when closed (0 MB RAM)
- **Android Mobile App (16 KB Aligned, ~18 MB Release APK)**
  - Pure-Rust YouTube Music search & streaming with zero login required (`webpki-roots` + HTTP/2 TLS)
  - Native in-app Spotify login WebView (`sp_dc` stored in app-private SQLite) plus 1-tap Desktop ↔ Android LAN Sync
  - Spotify-Mobile layout: floating accent-tinted mini-player with swipe skip, fullscreen Now Playing with swipe gestures, background `MediaPlaybackService` + `MediaSession`, and hardware back navigation

## Keyboard Shortcuts

| Key | Action |
|---|---|
| `Space` | Play / Pause |
| `F` | Toggle Fullscreen Cinema Mode |
| `Ctrl + K` | Quick Jump search |
| `Ctrl + B` | Timestamp Bookmarks |
| `Alt + Shift + M` | Toggle Floating Mini-Player |
| `M` | Mute / Unmute |
| `← / →` | Seek backward / forward 5 seconds |
| `?` | Show keyboard shortcuts |
| `Esc` | Close active modal / Cinema Mode |

## Build from Source (Windows)

```powershell
npm install
npx svelte-check --tsconfig ./tsconfig.json --fail-on-warnings
npm run build
cargo test --workspace
npx tauri build
```

Release artifacts are written to `target/release/`:
- `spomori.exe`
- `bundle/nsis/Spomori_1.0.0_x64-setup.exe`
- `bundle/msi/Spomori_1.0.0_x64_en-US.msi`

## Build from Source (Android)

Requires JDK 17+, Android SDK (`platform-tools`, `build-tools;35.0.0`, `platforms;android-36`), NDK r27+, and Rust Android targets (`aarch64-linux-android`, `armv7-linux-androideabi`).

```powershell
.\scripts\build-android.ps1 -Target aarch64 -Release
.\scripts\build-android.ps1 -Target armv7 -Release
```

Signed release APKs are output to `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk` with `0x4000` (16 KB) ELF alignment for Android 15/16.

## Demos

Windows desktop and Android demo clips are attached to the `v1.0.0` GitHub Release.

## License

MIT
