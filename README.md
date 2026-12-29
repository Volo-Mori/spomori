<div align="center">

# Spomori

**Ultra-light cross-platform Spotify-style music player for Windows & Android — pure Rust (`spomori-core`) + Tauri 2 + Svelte 5.**

<p>
  <a href="https://github.com/Volo-Mori/spomori/releases/latest">
    <img src="https://img.shields.io/badge/release-v2.4.0-1DB954?style=flat-square&logo=github" alt="Release v2.4.0" />
  </a>
  <img src="https://img.shields.io/badge/Rust-spomori--core-DEA584?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Tauri-2.x-24C8D8?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2" />
  <img src="https://img.shields.io/badge/Svelte-5-FF3E00?style=flat-square&logo=svelte&logoColor=white" alt="Svelte 5" />
  <img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows x64" />
  <img src="https://img.shields.io/badge/Android-ARM64%20%7C%2016%20KB-3DDC84?style=flat-square&logo=android&logoColor=white" alt="Android ARM64 16 KB" />
  <img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="MIT License" />
</p>

<p>
  <a href="https://github.com/Volo-Mori/spomori/releases/latest"><strong>Download Latest Release</strong></a>
  &nbsp;&middot;&nbsp;
  <a href="#why-spomori">Why Spomori</a>
  &nbsp;&middot;&nbsp;
  <a href="#architecture">Architecture</a>
  &nbsp;&middot;&nbsp;
  <a href="#install">Install</a>
</p>

</div>

---

## Why Spomori

| Metric | Spomori v2.4.0 | Typical Electron Client |
| :--- | :--- | :--- |
| **Initial Frontend Bundle** | **`~68 kB`** gzipped (JS + CSS, lazy chunks) | Multi-MB JS bundle |
| **Windows Host RAM** | **`~41 MB`** (zero Electron, zero FFmpeg) | 300–600+ MB |
| **Android APK Size** | **`~18 MB`** release (16 KB ELF aligned) | 80–150+ MB |
| **Audio Engine** | Pure-Rust dual-deck (`rtrb` + `cpal` / AAudio) | Chromium media pipeline |
| **Streaming Stack** | Pure-Rust InnerTube `VISIONOS` + HTTP/2 range pool | External Node/Python helpers |
| **Automated Tests** | **`131`** deterministic unit & mock-TCP tests | — |
| **Static Checks** | **`0`** Clippy warnings &middot; **`0`** Svelte warnings | — |

## Architecture

```mermaid
flowchart LR
    UI["Svelte 5 UI<br/>(63.3 kB gzipped)"] <-->|"Tauri v2 IPC"| Core["spomori-core<br/>(Platform-Agnostic Rust)"]

    subgraph Stream["Streaming & Discovery"]
        YT["InnerTube VISIONOS<br/>HTTP/2 Pool"]
        FB["rustypipe / yt-dlp<br/>Fallback"]
        SP["Spotify Catalog<br/>& Lyrics"]
    end

    subgraph Engine["Real-Time Audio Engine"]
        BUF["64 KiB Sparse Range Buffer<br/>+ .prewarm Sidecars"]
        DEC["Symphonia Decoder<br/>(FLAC / Opus / AAC / MP3 / WAV)"]
        DSP["10-Band EQ &middot; Freeverb<br/>Pitch / Speed &middot; 32-Band FFT"]
        OUT["Lock-Free rtrb Mixer<br/>cpal (Win) / AAudio (Android)"]
    end

    DB[("SQLite WAL<br/>Library &middot; Cache &middot; Wrapped")]

    Core --> YT & FB & SP
    YT & FB --> BUF --> DEC --> DSP --> OUT
    Core <--> DB
    DSP -.->|"32-band FFT"| UI
```

## Highlights

- **Pure-Rust Dual-Deck DSP Engine (`spomori-core`)**
  - Lock-free `rtrb` + `cpal` stereo mixer with sample-accurate gapless handoff and equal-power crossfades
  - Variable speed (`0.5x–2.0x`), pitch shift, stereo Freeverb reverb, 10-band graphic EQ, auto-preamp soft limiter, and ReplayGain loudness normalization
  - Zero Electron, zero FFmpeg — 100% platform-agnostic core powering both Windows and Android (AAudio / Oboe)
- **Fast-Start Stream Loading**
  - HTTP/2 connection-pooled pure-Rust InnerTube `VISIONOS` `/youtubei/v1/player` fast-path with per-client cooldown circuit breaker
  - Seamless `rustypipe` + `yt-dlp` fallback (`kill_on_drop(true)`, zero zombie processes)
  - `expire=`-aware stream URL cache (5-minute safety margin), bounded 64 KiB sparse range buffer, fingerprinted 256 KiB `.prewarm` sidecars, and speculative hover/tap pre-resolve
- **Anti-Slop Audio**
  - Optional SponsorBlock `music_offtopic` auto-skip (SQLite cached)
  - Optional pure-Rust RMS leading silence trim
  - Universal Trashbin for globally auto-skipping banned tracks or artists
- **Cinema Mode & Lyrics**
  - Fullscreen ambient GPU-composited backdrop with auto-hiding HUD (3 s idle)
  - Real-time 32-band logarithmic FFT visualizer (**Bars** | **Mirrored Wave** | **Ambient**) with 0% CPU when hidden/minimized
  - Enhanced LRC word-by-word karaoke sweep, zero-dep **Romanize** toggle (Japanese Kana, Korean Hangul, Hindi Devanagari, Arabic, Cyrillic), and offline `.lrc` caching
- **Power-User Library & Integrations**
  - Unified playlists mixing Spotify, YouTube Music, and local lossless files (`FLAC`, `MP3`, `Opus`, `Ogg`, `M4A`, `WAV`)
  - 1-click playlist deduplicator, timestamp bookmarks (`Ctrl+B`), and local **Wrapped Anytime** analytics (`7d` / `30d` / `all`)
  - Opt-in native Discord Rich Presence IPC, ListenBrainz & Last.fm scrobbling (credentials stored in OS keyring)
  - Frameless always-on-top **Floating Mini-Player** (`Alt+Shift+M`) whose WebView is completely destroyed when closed (0 MB RAM)
- **Android Mobile App**
  - Pure-Rust YouTube Music search & streaming with zero login required (`webpki-roots` + HTTP/2 TLS)
  - Native in-app Spotify login WebView (`sp_dc` stored in app-private SQLite) plus 1-tap Desktop &harr; Android LAN Sync
  - Floating accent-tinted mini-player with swipe skip, cold-start session resume, fullscreen Now Playing, right-swipe-to-queue & left-swipe-to-remove tracks (with Undo), local overrides for synced Spotify playlist removals, complete Hide/Unhide system (`opacity-40` + `Hidden` badge + Settings manager), multi-select Add to Playlist sheet, in-playlist sort & header menu, Start Song Radio (`RDAMVM`), Listening History view (`Today`/`Yesterday`/`Earlier`), Library JSON Backup & Restore, pull-to-refresh, drag-to-reorder queue, full-screen sing-along & lyric sharing, YTM lyrics fallback, Skip Silence DSP, Smart Storage & Cache Manager, pure AMOLED black theme, `4x1` home widget, `ACTION_SEND`/`ACTION_VIEW` deep links, background `MediaPlaybackService` + `MediaSession`, and full `OnBackPressedCallback` stack navigation

## Keyboard Shortcuts

| Key | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `F` | Toggle Fullscreen Cinema Mode |
| `Ctrl + K` | Quick Jump search |
| `Ctrl + B` | Timestamp Bookmarks |
| `Alt + Shift + M` | Toggle Floating Mini-Player |
| `M` | Mute / Unmute |
| `←` / `→` | Seek backward / forward 5 seconds |
| `?` | Show keyboard shortcuts |
| `Esc` | Close active modal / Cinema Mode |

## Install

Grab the latest pre-built binaries from **[GitHub Releases (`v1.0.1`)](https://github.com/Volo-Mori/spomori/releases/latest)**:

- **Windows (x64):**
  - **Installer (recommended):** `Spomori_1.0.1_x64-setup.exe` (NSIS) or `Spomori_1.0.1_x64_en-US.msi` (MSI)
  - **Portable:** `spomori.exe`
- **Android (ARM64 / ARMv7, Android 15/16 16 KB page-size ready):**
  - Download and sideload the signed release APK (`app-universal-release.apk` / `spomori-v1.0.1-android.apk`).

## Build from Source

### Windows

```powershell
npm install
npx svelte-check --tsconfig ./tsconfig.json --fail-on-warnings
npm run build
cargo test --workspace
npx tauri build
```

Release artifacts are written to `target/release/`:
- `spomori.exe`
- `bundle/nsis/Spomori_1.0.1_x64-setup.exe`
- `bundle/msi/Spomori_1.0.1_x64_en-US.msi`

### Android

Requires JDK 17+, Android SDK (`platform-tools`, `build-tools;35.0.0`, `platforms;android-36`), NDK r27+, and Rust Android targets (`aarch64-linux-android`, `armv7-linux-androideabi`).

```powershell
.\scripts\build-android.ps1 -Target aarch64 -Release
.\scripts\build-android.ps1 -Target armv7 -Release
```

Signed release APKs are output to `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk` with `0x4000` (16 KB) ELF alignment for Android 15/16.

## Demos

Windows desktop and Android demo clips are attached to the [GitHub Release (`v1.0.1`)](https://github.com/Volo-Mori/spomori/releases/latest).

## License

MIT
