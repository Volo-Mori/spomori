<script lang="ts">
  import { HardDrive, KeyRound, LogOut, RefreshCw, SlidersHorizontal, Trash2, Upload } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, refreshLibrary, syncSpotify } from "../stores/library.svelte";
  import { player } from "../stores/player.svelte";
  import { pushToast, ui } from "../stores/ui.svelte";
  import { formatBytes, type AppSettings, type CacheStats, type ResolverStatus } from "../types";

  let settings = $state<AppSettings | null>(null);
  let cacheStats = $state<CacheStats | null>(null);
  let resolverStatus = $state<ResolverStatus | null>(null);
  let spDcInput = $state("");
  let authBusy = $state(false);

  async function load() {
    try {
      [settings, cacheStats, resolverStatus] = await Promise.all([
        api.getSettings(),
        api.getCacheStats(),
        api.getResolverStatus(),
      ]);
    } catch {}
  }

  async function retryRustypipe() {
    resolverStatus = await api.resetRustypipeBreaker();
    pushToast("Reset rustypipe circuit breaker — will retry on next track");
  }

  $effect(() => {
    load();
  });

  async function ephemeralLogin() {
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

<div class="p-6 overflow-y-auto h-full max-w-3xl space-y-6">
  <h1 class="text-3xl font-extrabold text-white tracking-tight">Settings</h1>

  <!-- Spotify Connection -->
  <section class="bg-[#181818] border border-white/[0.06] rounded-xl p-5 space-y-4">
    <div class="flex items-center gap-2.5">
      <KeyRound class="w-4 h-4 text-[#1db954]" />
      <h2 class="text-base font-bold text-white">Spotify Metadata Bridge (Read-Only)</h2>
    </div>

    {#if library.auth.authenticated}
      <div class="flex items-center justify-between gap-3 p-3 rounded-lg bg-[#1db954]/10 border border-[#1db954]/30">
        <div class="text-sm text-white">
          Connected as <strong>{library.auth.userName || "Spotify User"}</strong>
          <span class="text-xs text-[#b3b3b3] ml-2">
            ({settings?.pathfinderHashCount ?? 109} Pathfinder hashes seeded)
          </span>
        </div>
        <div class="flex gap-2">
          <button
            onclick={async () => {
              const s = await syncSpotify();
              pushToast(`Synced ${s.likedTracks} liked songs`);
            }}
            class="h-8 px-3 rounded-full bg-[#1db954] text-black text-xs font-bold flex items-center gap-1 cursor-pointer"
          >
            <RefreshCw class="w-3.5 h-3.5" /> Sync
          </button>
          <button
            onclick={logout}
            class="h-8 px-3 rounded-full bg-[#2a2a2a] text-white text-xs flex items-center gap-1 cursor-pointer"
          >
            <LogOut class="w-3.5 h-3.5" /> Sign Out
          </button>
        </div>
      </div>
    {:else}
      <p class="text-xs text-[#a7a7a7]">
        Sign in via an ephemeral window (closes and frees RAM immediately after capturing <code>sp_dc</code>) or paste your <code>sp_dc</code> cookie manually. Zero audio is downloaded from Spotify.
      </p>
      <div class="flex flex-wrap gap-2">
        <button
          onclick={ephemeralLogin}
          disabled={authBusy}
          class="h-9 px-4 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-sm font-bold cursor-pointer disabled:opacity-50"
        >
          {authBusy ? "Waiting…" : "Sign in with Spotify Window"}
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
          class="flex-1 h-9 px-3 rounded-md bg-[#242424] text-sm text-white outline-none"
        />
        <button
          onclick={manualLogin}
          disabled={authBusy || !spDcInput.trim()}
          class="h-9 px-4 rounded-full bg-[#2a2a2a] hover:bg-[#383838] text-white text-xs font-semibold cursor-pointer disabled:opacity-40"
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
          class="h-8 px-3 rounded-full bg-[#282828] hover:bg-[#333333] text-xs font-semibold text-white cursor-pointer"
        >
          Open 10-Band EQ
        </button>
      </div>

      <div class="space-y-3 text-sm">
        <label class="flex items-center justify-between gap-4">
          <span class="text-[#d4d4d4]">Crossfade ({settings.crossfadeSecs.toFixed(1)} s)</span>
          <input
            type="range"
            min="0"
            max="12"
            step="0.5"
            bind:value={settings.crossfadeSecs}
            onchange={saveSettings}
            class="sp-range w-48"
          />
        </label>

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

        {#if resolverStatus}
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
          class="h-8 px-3 rounded-full bg-[#282828] hover:bg-[#343434] text-xs text-[#e0e0e0] flex items-center gap-1.5 cursor-pointer"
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
  {/if}
</div>
