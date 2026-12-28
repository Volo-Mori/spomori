<script lang="ts">
  import { HardDrive, KeyRound, LogOut, RefreshCw, SlidersHorizontal, Trash2, Upload } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, refreshLibrary, syncSpotify } from "../stores/library.svelte";
  import { player } from "../stores/player.svelte";
  import { pushToast, ui } from "../stores/ui.svelte";
  import { formatBytes, type AppSettings, type BannedItem, type CacheStats, type ResolverStatus } from "../types";

  let settings = $state<AppSettings | null>(null);
  let cacheStats = $state<CacheStats | null>(null);
  let resolverStatus = $state<ResolverStatus | null>(null);
  let bannedItems = $state<BannedItem[]>([]);
  let localDirInput = $state("");
  let lbTokenInput = $state("");
  let lfmKeyInput = $state("");
  let lfmSecretInput = $state("");
  let lfmSkInput = $state("");
  let lanOffer = $state<{ url: string; pin: string; expiresInSecs: number } | null>(null);
  let lanUrlInput = $state("");
  let lanPinInput = $state("");
  let spDcInput = $state("");

  const hasAndroidBridge =
    typeof window !== "undefined" &&
    (Boolean(
      (window as unknown as { SpomoriAndroid?: { openSpotifyLogin?: () => void } }).SpomoriAndroid
        ?.openSpotifyLogin
    ) ||
      /Android/i.test(navigator.userAgent));

  async function hostLanSync() {
    try {
      lanOffer = await api.startLanSyncOffer();
      pushToast(`LAN Sync ready — PIN ${lanOffer.pin} (60s)`);
    } catch (e: any) {
      pushToast(e?.message ?? "Failed to start LAN sync", "error");
    }
  }

  async function joinLanSync() {
    if (!lanUrlInput.trim() || !lanPinInput.trim()) return;
    try {
      const rep = await api.pullLanSyncFromDesktop(lanUrlInput.trim(), lanPinInput.trim());
      await refreshLibrary();
      pushToast(`Synced ${rep.tracksImported} tracks, ${rep.playlistsImported} playlists, ${rep.bansImported} bans`);
      lanPinInput = "";
    } catch (e: any) {
      pushToast(e?.message ?? "LAN sync failed", "error");
    }
  }
  let authBusy = $state(false);

  async function load() {
    try {
      [settings, cacheStats, resolverStatus, bannedItems] = await Promise.all([
        api.getSettings(),
        api.getCacheStats(),
        api.getResolverStatus(),
        api.listBannedItems(),
      ]);
    } catch {}
  }

  async function addLocalFolder() {
    if (!settings || !localDirInput.trim()) return;
    const dir = localDirInput.trim();
    if (!settings.localMusicDirs.includes(dir)) {
      settings.localMusicDirs = [...settings.localMusicDirs, dir];
      await saveSettings();
    }
    localDirInput = "";
    try {
      const rep = await api.scanLocalFolders(settings.localMusicDirs);
      pushToast(`Scanned ${rep.filesFound} files (${rep.tracksImported} imported)`);
    } catch {
      pushToast("Local scan failed", "error");
    }
  }

  async function rescanLocalFolders() {
    if (!settings) return;
    try {
      const rep = await api.scanLocalFolders(settings.localMusicDirs);
      pushToast(`Scanned ${rep.filesFound} files (${rep.tracksImported} imported)`);
    } catch {
      pushToast("Local scan failed", "error");
    }
  }

  async function removeBanned(item: BannedItem) {
    try {
      await api.unbanItem(item.kind as "track" | "artist", item.itemKey);
      bannedItems = bannedItems.filter((b) => !(b.kind === item.kind && b.itemKey === item.itemKey));
      pushToast(`Unbanned ${item.label || item.itemKey}`);
    } catch {}
  }

  async function saveScrobbleCreds(provider: "listenbrainz" | "lastfm") {
    try {
      if (provider === "listenbrainz") {
        await api.setScrobbleCredentials({ provider, token: lbTokenInput });
        lbTokenInput = "";
      } else {
        await api.setScrobbleCredentials({
          provider,
          apiKey: lfmKeyInput,
          apiSecret: lfmSecretInput,
          sessionKey: lfmSkInput,
        });
        lfmKeyInput = "";
        lfmSecretInput = "";
        lfmSkInput = "";
      }
      pushToast(`Saved ${provider} credentials securely in OS keyring`);
    } catch {
      pushToast("Failed to save credentials", "error");
    }
  }

  async function retryRustypipe() {
    resolverStatus = await api.resetRustypipeBreaker();
    pushToast("Reset rustypipe circuit breaker — will retry on next track");
  }

  $effect(() => {
    load();
  });

  async function ephemeralLogin() {
    if (hasAndroidBridge) {
      const bridge = (window as unknown as { SpomoriAndroid?: { openSpotifyLogin?: () => void } }).SpomoriAndroid;
      if (bridge?.openSpotifyLogin) {
        bridge.openSpotifyLogin();
      } else {
        pushToast("Login dialog unavailable — try pasting sp_dc below", "warn");
      }
      return;
    }
    authBusy = true;
    try {
      const st = await api.loginSpotifyEphemeral();
      library.auth = st;
      pushToast("Spotify connected securely");
      const stats = await syncSpotify();
      pushToast(`Synced ${stats.likedTracks} liked songs & ${stats.playlists} playlists`);
    } catch (e: any) {
      pushToast(e?.message ?? "Login cancelled or failed", "warn");
    } finally {
      authBusy = false;
    }
  }

  async function manualLogin() {
    if (!spDcInput.trim()) return;
    authBusy = true;
    try {
      const st = await api.loginSpotifyManual(spDcInput.trim());
      library.auth = st;
      spDcInput = "";
      pushToast("Spotify connected via sp_dc");
      await refreshLibrary();
    } catch (e: any) {
      pushToast(e?.message ?? "Invalid sp_dc token", "error");
    } finally {
      authBusy = false;
    }
  }

  async function logout() {
    await api.logoutSpotify();
    library.auth = {
      authenticated: false,
      userName: null,
      userUri: null,
      avatarUrl: null,
      expiresAtUnixMs: null,
      hasClientToken: false,
    };
    pushToast("Signed out of Spotify");
  }

  async function saveSettings() {
    if (!settings) return;
    settings = await api.updateSettings(settings);
    player.snapshot.crossfadeSecs = settings.crossfadeSecs;
    player.snapshot.replaygainEnabled = settings.replaygainEnabled;
    pushToast("Settings saved");
  }

  async function clearCache() {
    cacheStats = await api.clearEphemeralCache();
    pushToast("Cleared unpinned cache (downloads kept)");
  }
</script>

<div class="p-4 md:p-6 pb-36 md:pb-12 overflow-y-auto h-full max-w-3xl space-y-5 md:space-y-6">
  <h1 class="text-3xl font-extrabold text-white tracking-tight">Settings</h1>

  <!-- Spotify Connection -->
  <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-4">
    <div class="flex items-center gap-2.5">
      <KeyRound class="w-4 h-4 text-[#1db954]" />
      <h2 class="text-base font-bold text-white">Spotify Metadata Bridge (Read-Only)</h2>
    </div>

    {#if library.auth.authenticated}
      <div class="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3 p-3.5 rounded-lg bg-[#1db954]/10 border border-[#1db954]/30">
        <div class="min-w-0">
          <div class="text-sm text-white font-medium">
            Connected as <strong>{library.auth.userName || "Spotify User"}</strong>
          </div>
          <div class="text-xs text-[#b3b3b3] mt-0.5">
            {settings?.pathfinderHashCount ?? 109} Pathfinder hashes seeded
          </div>
        </div>
        <div class="flex gap-2 shrink-0">
          <button
            onclick={async () => {
              const s = await syncSpotify();
              pushToast(`Synced ${s.likedTracks} liked songs`);
            }}
            class="h-8 px-3.5 rounded-full bg-[#1db954] text-black text-xs font-bold flex items-center gap-1.5 whitespace-nowrap cursor-pointer"
          >
            <RefreshCw class="w-3.5 h-3.5" /> Sync
          </button>
          <button
            onclick={logout}
            class="h-8 px-3.5 rounded-full bg-[#2a2a2a] text-white text-xs font-medium flex items-center gap-1.5 whitespace-nowrap cursor-pointer"
          >
            <LogOut class="w-3.5 h-3.5" /> Sign Out
          </button>
        </div>
      </div>
    {:else}
      <p class="text-xs text-[#a7a7a7]">
        {#if hasAndroidBridge}
          Sign in inside the app to sync your Spotify library &amp; Liked Songs, or paste your <code>sp_dc</code> cookie manually. Zero audio is downloaded from Spotify.
        {:else}
          Sign in via an ephemeral window (closes and frees RAM immediately after capturing <code>sp_dc</code>) or paste your <code>sp_dc</code> cookie manually. Zero audio is downloaded from Spotify.
        {/if}
      </p>
      <div class="flex flex-wrap gap-2">
        <button
          onclick={ephemeralLogin}
          disabled={authBusy}
          class="h-9 px-4 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-sm font-bold cursor-pointer disabled:opacity-50"
        >
          {#if hasAndroidBridge}
            Connect Spotify
          {:else}
            {authBusy ? "Waiting…" : "Sign in with Spotify Window"}
          {/if}
        </button>
        <button
          onclick={() => (ui.importerOpen = true)}
          class="h-9 px-4 rounded-full bg-[#282828] hover:bg-[#333333] text-white text-sm font-medium flex items-center gap-1.5 cursor-pointer"
        >
          <Upload class="w-4 h-4" /> Import Instead
        </button>
      </div>
      <div class="flex gap-2 pt-1">
        <input
          type="password"
          bind:value={spDcInput}
          placeholder="Or paste sp_dc cookie…"
          class="min-w-0 flex-1 h-9 px-3 rounded-md bg-[#242424] text-sm text-white outline-none"
        />
        <button
          onclick={manualLogin}
          disabled={authBusy || !spDcInput.trim()}
          class="h-9 px-4 rounded-full bg-[#2a2a2a] hover:bg-[#383838] text-white text-xs font-semibold whitespace-nowrap shrink-0 cursor-pointer disabled:opacity-40"
        >
          Save sp_dc
        </button>
      </div>
    {/if}
  </section>

  <!-- Audio & DSP -->
  {#if settings}
    <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-4">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2.5">
          <SlidersHorizontal class="w-4 h-4 text-[#1db954]" />
          <h2 class="text-base font-bold text-white">Audio & DSP Engine</h2>
        </div>
        <button
          onclick={() => (ui.eqOpen = true)}
          class="h-8 px-3 rounded-full bg-[#282828] hover:bg-[#333333] text-xs font-semibold text-white whitespace-nowrap shrink-0 cursor-pointer"
        >
          Open 10-Band EQ
        </button>
      </div>

      <div class="space-y-3 text-sm">
        <div class="space-y-1.5">
          <div class="flex items-center justify-between text-sm">
            <span class="text-[#d4d4d4]">Crossfade</span>
            <span class="text-white/75 tabular-nums">{settings.crossfadeSecs.toFixed(1)}s</span>
          </div>
          <input
            type="range"
            min="0"
            max="12"
            step="0.5"
            bind:value={settings.crossfadeSecs}
            onchange={saveSettings}
            class="sp-range w-full"
          />
        </div>

        <label class="flex items-center justify-between cursor-pointer">
          <span class="text-[#d4d4d4]">Loudness normalization (ReplayGain / -14 LUFS)</span>
          <input
            type="checkbox"
            bind:checked={settings.replaygainEnabled}
            onchange={saveSettings}
            class="accent-[#1db954]"
          />
        </label>

        <label class="flex items-center justify-between cursor-pointer">
          <span class="text-[#d4d4d4]">Prefer Opus (WebM 48kHz) over M4A (AAC)</span>
          <input
            type="checkbox"
            bind:checked={settings.preferOpus}
            onchange={saveSettings}
            class="accent-[#1db954]"
          />
        </label>

        {#if !hasAndroidBridge}
          <label class="flex items-center justify-between cursor-pointer">
            <span class="text-[#d4d4d4]">Minimize to tray & trim WebView2 RAM on close</span>
            <input
              type="checkbox"
              bind:checked={settings.minimizeToTray}
              onchange={saveSettings}
              class="accent-[#1db954]"
            />
          </label>

          <label class="block space-y-1">
            <span class="text-xs text-[#a7a7a7]">Optional custom <code>yt-dlp</code> fallback path</span>
            <div class="flex gap-2">
              <input
                bind:value={settings.ytdlpPath}
                placeholder="Auto-detect yt-dlp on PATH"
                class="flex-1 h-9 px-3 rounded-md bg-[#242424] text-sm text-white outline-none"
              />
              <button
                onclick={saveSettings}
                class="h-9 px-4 rounded-full bg-[#2a2a2a] hover:bg-[#383838] text-xs font-semibold text-white cursor-pointer"
              >
                Save
              </button>
            </div>
          </label>
        {/if}

        {#if !hasAndroidBridge && resolverStatus}
          <div class="flex items-center justify-between gap-3 p-3 rounded-lg bg-[#222222] text-xs">
            <div class="min-w-0">
              <div class="font-semibold text-white">
                rustypipe Extractor:
                <span class="{resolverStatus.rustypipeBypassed ? 'text-amber-400' : 'text-[#1db954]'} ml-1">
                  {resolverStatus.rustypipeBypassed ? "Bypassed (using yt-dlp fast-path)" : "Active"}
                </span>
              </div>
              {#if resolverStatus.lastFailure}
                <div class="text-[#8c8c8c] truncate mt-0.5">{resolverStatus.lastFailure}</div>
              {/if}
            </div>
            <button
              onclick={retryRustypipe}
              class="h-8 px-3 rounded-full bg-[#2a2a2a] hover:bg-[#383838] text-xs font-semibold text-white shrink-0 cursor-pointer"
            >
              Retry rustypipe
            </button>
          </div>
        {/if}
      </div>
    </section>

    <!-- Cache & Offline -->
    <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-4">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2.5">
          <HardDrive class="w-4 h-4 text-[#1db954]" />
          <h2 class="text-base font-bold text-white">Offline Cache & Downloads</h2>
        </div>
        <button
          onclick={clearCache}
          class="h-8 px-3 rounded-full bg-[#282828] hover:bg-[#343434] text-xs text-[#e0e0e0] flex items-center gap-1.5 whitespace-nowrap shrink-0 cursor-pointer"
        >
          <Trash2 class="w-3.5 h-3.5" /> Clear Unpinned
        </button>
      </div>

      {#if cacheStats}
        <div class="grid grid-cols-3 gap-3 text-xs">
          <div class="p-3 rounded-lg bg-[#222222]">
            <div class="text-[#a7a7a7]">Auto-cache</div>
            <div class="text-base font-bold text-white mt-0.5">{formatBytes(cacheStats.audioEphemeralBytes)}</div>
          </div>
          <div class="p-3 rounded-lg bg-[#222222]">
            <div class="text-[#a7a7a7]">Pinned ({cacheStats.pinnedTrackCount})</div>
            <div class="text-base font-bold text-[#1db954] mt-0.5">{formatBytes(cacheStats.audioPinnedBytes)}</div>
          </div>
          <div class="p-3 rounded-lg bg-[#222222]">
            <div class="text-[#a7a7a7]">Artwork</div>
            <div class="text-base font-bold text-white mt-0.5">{formatBytes(cacheStats.artworkBytes)}</div>
          </div>
        </div>
      {/if}

      <label class="flex items-center justify-between gap-4 text-sm">
        <span class="text-[#d4d4d4]">Cache size cap ({settings.cacheBudgetMb} MB)</span>
        <input
          type="range"
          min="256"
          max="16384"
          step="256"
          bind:value={settings.cacheBudgetMb}
          onchange={saveSettings}
          class="sp-range w-48"
        />
      </label>
    </section>

    <!-- Anti-Slop Trim & M2B Gold Controls -->
    <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-4">
      <div class="flex items-center justify-between">
        <h2 class="text-base font-bold text-white">Anti-Slop &amp; Integrations</h2>
        {#if !hasAndroidBridge}
          <button
            onclick={() => api.toggleMiniPlayer()}
            class="h-8 px-3 rounded-full bg-[#282828] hover:bg-[#333333] text-xs font-semibold text-white cursor-pointer"
          >
            Mini-Player (Alt+Shift+M)
          </button>
        {/if}
      </div>

      <div class="space-y-3 text-sm">
        <label class="flex items-center justify-between cursor-pointer">
          <span class="text-[#d4d4d4]">SponsorBlock auto-skip (music_offtopic intros/outros)</span>
          <input type="checkbox" bind:checked={settings.sponsorblockEnabled} onchange={saveSettings} class="accent-[#1db954]" />
        </label>
        <label class="flex items-center justify-between cursor-pointer">
          <span class="text-[#d4d4d4]">RMS leading silence trim (-50 dBFS)</span>
          <input type="checkbox" bind:checked={settings.trimSilence} onchange={saveSettings} class="accent-[#1db954]" />
        </label>
        {#if !hasAndroidBridge}
          <label class="flex items-center justify-between cursor-pointer">
            <span class="text-[#d4d4d4]">Discord Rich Presence (native IPC)</span>
            <input type="checkbox" bind:checked={settings.discordRpcEnabled} onchange={saveSettings} class="accent-[#1db954]" />
          </label>
        {/if}
        <label class="flex items-center justify-between cursor-pointer">
          <span class="text-[#d4d4d4]">ListenBrainz scrobbling</span>
          <input type="checkbox" bind:checked={settings.listenbrainzEnabled} onchange={saveSettings} class="accent-[#1db954]" />
        </label>
        {#if settings.listenbrainzEnabled}
          <div class="flex gap-2">
            <input type="password" bind:value={lbTokenInput} placeholder="ListenBrainz User Token (saved in OS keyring)" class="flex-1 h-8 px-3 rounded-md bg-[#242424] text-xs text-white outline-none" />
            <button onclick={() => saveScrobbleCreds("listenbrainz")} class="h-8 px-3 rounded-full bg-[#1db954] text-black text-xs font-semibold cursor-pointer">Save Token</button>
          </div>
        {/if}
        <label class="flex items-center justify-between cursor-pointer">
          <span class="text-[#d4d4d4]">Last.fm scrobbling</span>
          <input type="checkbox" bind:checked={settings.lastfmEnabled} onchange={saveSettings} class="accent-[#1db954]" />
        </label>
        {#if settings.lastfmEnabled}
          <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
            <input type="password" bind:value={lfmKeyInput} placeholder="API Key" class="h-8 px-3 rounded-md bg-[#242424] text-xs text-white outline-none" />
            <input type="password" bind:value={lfmSecretInput} placeholder="API Secret" class="h-8 px-3 rounded-md bg-[#242424] text-xs text-white outline-none" />
            <input type="password" bind:value={lfmSkInput} placeholder="Session Key" class="h-8 px-3 rounded-md bg-[#242424] text-xs text-white outline-none" />
          </div>
          <button onclick={() => saveScrobbleCreds("lastfm")} class="h-8 px-3 rounded-full bg-[#1db954] text-black text-xs font-semibold cursor-pointer">Save Last.fm Keys</button>
        {/if}
      </div>
    </section>

    <!-- Local Music Folders -->
    <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-3">
      <div class="flex items-center justify-between">
        <h2 class="text-base font-bold text-white">Local Music Folders (FLAC/MP3/Opus/Ogg/M4A/WAV)</h2>
        <button onclick={rescanLocalFolders} class="h-8 px-3 rounded-full bg-[#282828] hover:bg-[#333333] text-xs font-semibold text-white cursor-pointer">Rescan</button>
      </div>
      <div class="flex gap-2">
        <input bind:value={localDirInput} placeholder={hasAndroidBridge ? "e.g. /storage/emulated/0/Music" : "e.g. D:\\Music"} class="flex-1 h-9 px-3 rounded-md bg-[#242424] text-xs text-white outline-none" />
        <button onclick={addLocalFolder} class="h-9 px-4 rounded-full bg-[#1db954] text-black text-xs font-semibold cursor-pointer">Add & Scan</button>
      </div>
      {#if settings.localMusicDirs.length > 0}
        <div class="space-y-1">
          {#each settings.localMusicDirs as dir}
            <div class="flex items-center justify-between rounded bg-[#222222] px-3 py-1.5 text-xs text-[#d4d4d4]">
              <span class="truncate">{dir}</span>
              <button
                onclick={() => {
                  if (!settings) return;
                  settings.localMusicDirs = settings.localMusicDirs.filter((d) => d !== dir);
                  saveSettings();
                }}
                class="text-white/40 hover:text-red-400 cursor-pointer ml-2"
              >
                Remove
              </button>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- Universal Trashbin -->
    <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-3">
      <h2 class="text-base font-bold text-white">Universal Trashbin ({bannedItems.length})</h2>
      {#if bannedItems.length === 0}
        <p class="text-xs text-[#8c8c8c]">No banned tracks or artists. Banned items are skipped automatically before decoding.</p>
      {:else}
        <div class="space-y-1.5 max-h-48 overflow-y-auto">
          {#each bannedItems as item (`${item.kind}:${item.itemKey}`)}
            <div class="flex items-center justify-between rounded bg-[#222222] px-3 py-2 text-xs">
              <div class="min-w-0">
                <span class="uppercase text-[10px] px-1.5 py-0.5 rounded bg-white/10 text-white/70 mr-2">{item.kind}</span>
                <span class="text-white">{item.label || item.itemKey}</span>
              </div>
              <button onclick={() => removeBanned(item)} class="text-[#1db954] hover:underline font-semibold cursor-pointer">Unban</button>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 1-Tap Desktop <-> Android LAN Sync -->
    <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-3">
      <div class="flex items-center justify-between">
        <h2 class="text-base font-bold text-white">Desktop ↔ Android LAN Sync (Zero Cloud)</h2>
        {#if !hasAndroidBridge}
          <button onclick={hostLanSync} class="h-8 px-3 rounded-full bg-[#1db954] text-black text-xs font-semibold cursor-pointer">
            Sync to Android (LAN)
          </button>
        {/if}
      </div>
      {#if lanOffer}
        <div class="rounded-lg bg-[#222222] p-3 text-xs space-y-1">
          <div class="text-white/70">Open Spomori on Android and enter:</div>
          <div class="font-mono text-sm text-[#1db954]">{lanOffer.url} · PIN <strong>{lanOffer.pin}</strong></div>
          <div class="text-white/45">Auto-closes after 1 transfer or {lanOffer.expiresInSecs}s.</div>
        </div>
      {/if}
      <div class="flex flex-wrap gap-2 pt-1">
        <input bind:value={lanUrlInput} placeholder="http://192.168.1.x:port" class="flex-1 min-w-[160px] h-9 px-3 rounded-md bg-[#242424] text-xs text-white outline-none" />
        <input bind:value={lanPinInput} placeholder="6-digit PIN" maxlength="6" class="w-28 h-9 px-3 rounded-md bg-[#242424] text-xs text-white outline-none font-mono" />
        <button onclick={joinLanSync} class="h-9 px-4 rounded-full bg-[#282828] hover:bg-[#333333] text-xs font-semibold text-white cursor-pointer">
          Pair with Desktop
        </button>
      </div>
    </section>
  {/if}
</div>
