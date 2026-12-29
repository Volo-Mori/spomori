<script lang="ts">
  import { ArrowLeft, Ban, Download, LogOut, RefreshCw, SlidersHorizontal, Trash2, Upload } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, refreshLibrary, syncSpotify, unhideAllTracks, unhideTrack } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { goBack } from "../../lib/stores/router.svelte";
  import { pushToast, ui } from "../../lib/stores/ui.svelte";
  import { formatBytes, type AppSettings, type StorageStats } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let settings = $state<AppSettings | null>(null);
  let storage = $state<StorageStats | null>(null);
  let clearing = $state(false);
  let showHidden = $state(false);
  let theme = $state<"dark" | "amoled">(
    typeof localStorage !== "undefined" && localStorage.getItem("spomori:theme") === "amoled" ? "amoled" : "dark"
  );
  let spDc = $state("");

  const LIMITS = [
    { mb: 512, label: "512 MB" },
    { mb: 1024, label: "1 GB" },
    { mb: 2048, label: "2 GB" },
    { mb: 0, label: "Unlimited" },
  ];

  $effect(() => {
    api.getSettings().then((s) => (settings = s)).catch(() => {});
    api.getStorageStats().then((st) => (storage = st)).catch(() => {});
  });

  function setTheme(next: "dark" | "amoled") {
    theme = next;
    try { localStorage.setItem("spomori:theme", next); } catch {}
    document.documentElement.dataset.theme = next;
  }

  async function save(patch: AppSettings) {
    settings = patch;
    try {
      settings = await api.updateSettings(patch);
      storage = await api.getStorageStats();
    } catch {
      pushToast("Failed to save setting", "error");
    }
  }

  async function clearTemp() {
    clearing = true;
    try {
      storage = await api.clearTempCache();
      pushToast("Temp cache cleared (downloads kept)");
    } catch {
      pushToast("Failed to clear cache", "error");
    } finally {
      clearing = false;
    }
  }

  let totalStorage = $derived(storage ? Math.max(storage.downloadsBytes + storage.tempCacheBytes, 1) : 1);
  let dlBarPct = $derived(storage ? Math.round((storage.downloadsBytes / totalStorage) * 100) : 0);
  let tmpBarPct = $derived(storage ? Math.round((storage.tempCacheBytes / totalStorage) * 100) : 0);

  async function doSync() {
    try {
      const st = await syncSpotify();
      pushToast(`Synced ${st.likedTracks} liked songs & ${st.playlists} playlists`);
    } catch {
      pushToast("Sync failed", "error");
    }
  }

  async function signOut() {
    await api.logoutSpotify();
    library.auth = await api.getAuthStatus();
    pushToast("Signed out");
  }

  function openNativeLogin() {
    const b = (window as unknown as { SpomoriAndroid?: { openSpotifyLogin?: () => void } }).SpomoriAndroid;
    if (b?.openSpotifyLogin) b.openSpotifyLogin();
    else pushToast("Paste your sp_dc cookie below", "info");
  }

  async function exportBackup() {
    try {
      const json = await api.exportLibraryBackupJson();
      const b = (window as unknown as { SpomoriAndroid?: { shareText?: (t: string, x: string) => void } }).SpomoriAndroid;
      if (b?.shareText) {
        b.shareText("Spomori Backup", json);
        pushToast(`Exported backup (${formatBytes(json.length)})`);
      } else {
        const blob = new Blob([json], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = "spomori-backup.json";
        a.click();
        URL.revokeObjectURL(url);
        pushToast(`Exported backup (${formatBytes(json.length)})`);
      }
    } catch {
      pushToast("Backup export failed", "error");
    }
  }

  async function importBackup(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const rep = await api.importLibraryBackupJson(text);
      await refreshLibrary();
      pushToast(`Restored ${rep.playlistsRestored} playlists, ${rep.hiddenTracksRestored} hidden songs`);
    } catch {
      pushToast("Invalid backup file", "error");
    }
    (e.currentTarget as HTMLInputElement).value = "";
  }
</script>

<div class="h-full overflow-y-auto bg-[#121212] text-white" style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
  <div class="px-4 pt-3 pb-3 flex items-center gap-3">
    <button onclick={goBack} class="w-9 h-9 rounded-full bg-[#242424] flex items-center justify-center cursor-pointer" aria-label="Back">
      <ArrowLeft class="w-5 h-5" />
    </button>
    <h1 class="text-[22px] font-bold">Settings</h1>
  </div>

  <div class="px-4 space-y-4">
    <div class="rounded-[12px] bg-[#1e1e1e] p-4 space-y-3">
      {#if library.auth.authenticated}
        <div>
          <div class="text-[16px] font-bold">Connected as {library.auth.userName ?? "Spotify User"}</div>
          <div class="text-[12px] text-[#b3b3b3]">Read-only catalog & library sync</div>
        </div>
        <div class="flex gap-2">
          <button onclick={() => void doSync()} class="h-9 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold flex items-center gap-1.5 whitespace-nowrap cursor-pointer">
            <RefreshCw class="w-3.5 h-3.5 {library.syncing ? 'animate-spin' : ''}" /> Sync
          </button>
          <button onclick={() => void signOut()} class="h-9 px-4 rounded-full bg-[#2a2a2a] text-white text-xs font-semibold flex items-center gap-1.5 whitespace-nowrap cursor-pointer">
            <LogOut class="w-3.5 h-3.5" /> Sign Out
          </button>
        </div>
      {:else}
        <div class="text-[15px] font-bold">Spotify Account</div>
        <button onclick={openNativeLogin} class="w-full h-10 rounded-full bg-[#1db954] text-black text-sm font-bold cursor-pointer">Sign in with Spotify</button>
        <div class="flex gap-2">
          <input bind:value={spDc} placeholder="Or paste sp_dc…" class="min-w-0 flex-1 h-9 px-3 rounded-[6px] bg-[#2a2a2a] text-xs outline-none" />
          <button onclick={async () => { if (!spDc.trim()) return; library.auth = await api.loginSpotifyManual(spDc.trim()); spDc = ""; pushToast("Connected"); }} class="h-9 px-3 rounded-full bg-white text-black text-xs font-bold whitespace-nowrap shrink-0 cursor-pointer">Save</button>
        </div>
      {/if}
    </div>

    <div class="rounded-[12px] bg-[#1e1e1e] p-4 space-y-2.5">
      <div class="text-[15px] font-bold">Appearance</div>
      <div class="grid grid-cols-2 gap-2">
        <button onclick={() => setTheme("dark")} class="h-9 rounded-full text-xs font-bold cursor-pointer {theme === 'dark' ? 'bg-[#1db954] text-black' : 'bg-[#2a2a2a] text-white'}">Spotify Dark</button>
        <button onclick={() => setTheme("amoled")} class="h-9 rounded-full text-xs font-bold cursor-pointer {theme === 'amoled' ? 'bg-[#1db954] text-black' : 'bg-[#2a2a2a] text-white'}">AMOLED Black</button>
      </div>
    </div>

    <div class="rounded-[12px] bg-[#1e1e1e] p-4 space-y-4">
      <button onclick={() => (ui.eqOpen = true)} class="w-full flex items-center justify-between cursor-pointer">
        <span class="text-[15px] font-semibold">Music Tuner & 10-Band EQ</span>
        <SlidersHorizontal class="w-5 h-5 text-[#1db954]" />
      </button>

      {#if settings}
        <div class="space-y-1.5">
          <div class="flex justify-between text-[13px]">
            <span>Crossfade</span>
            <span class="text-[#b3b3b3] tabular-nums">{settings.crossfadeSecs.toFixed(1)}s</span>
          </div>
          <input type="range" min="0" max="12" step="0.5" value={settings.crossfadeSecs} oninput={(e) => { if (settings) settings = { ...settings, crossfadeSecs: Number((e.currentTarget as HTMLInputElement).value) }; }} onchange={(e) => { const v = Number((e.currentTarget as HTMLInputElement).value); if (settings) { void save({ ...settings, crossfadeSecs: v }); void sendCmd({ type: "setCrossfade", seconds: v }); } }} class="sp-range w-full" />
        </div>

        <label class="flex items-center justify-between text-[14px] cursor-pointer">
          <span>Prefer Opus (48 kHz Hi-Fi)</span>
          <input type="checkbox" checked={settings.preferOpus} onchange={(e) => settings && save({ ...settings, preferOpus: (e.currentTarget as HTMLInputElement).checked })} class="accent-[#1db954] w-4 h-4" />
        </label>

        <label class="flex items-center justify-between text-[14px] cursor-pointer">
          <span>ReplayGain Normalization</span>
          <input type="checkbox" checked={player.snapshot.replaygainEnabled} onchange={(e) => void sendCmd({ type: "setReplayGain", enabled: (e.currentTarget as HTMLInputElement).checked })} class="accent-[#1db954] w-4 h-4" />
        </label>

        <label class="flex items-center justify-between text-[14px] cursor-pointer">
          <span>Skip Silence (&lt; -48 dBFS)</span>
          <input type="checkbox" checked={Boolean(settings.skipSilence)} onchange={(e) => settings && save({ ...settings, skipSilence: (e.currentTarget as HTMLInputElement).checked })} class="accent-[#1db954] w-4 h-4" />
        </label>
      {/if}
    </div>

    {#if storage && settings}
      <div class="rounded-[12px] bg-[#1e1e1e] p-4 space-y-3">
        <div class="flex items-center justify-between gap-2">
          <div class="text-[15px] font-bold">Storage & Cache</div>
          <button
            onclick={() => void clearTemp()}
            disabled={clearing}
            class="h-8 px-3 rounded-full bg-[#2a2a2a] text-white text-[11px] font-semibold flex items-center gap-1 whitespace-nowrap cursor-pointer disabled:opacity-50"
          >
            <Trash2 class="w-3.5 h-3.5" /> {clearing ? "Clearing…" : "Clear temp cache"}
          </button>
        </div>

        <div class="h-2.5 rounded-full bg-[#2a2a2a] overflow-hidden flex">
          <div class="h-full bg-[#1db954]" style="width: {dlBarPct}%;"></div>
          <div class="h-full bg-white/55" style="width: {tmpBarPct}%;"></div>
        </div>

        <div class="grid grid-cols-2 gap-2 text-[12px]">
          <div>
            <div class="flex items-center gap-1.5 text-[#b3b3b3]"><span class="w-2 h-2 rounded-full bg-[#1db954]"></span> Downloads</div>
            <div class="font-bold tabular-nums">{formatBytes(storage.downloadsBytes)} · {storage.downloadsCount}</div>
          </div>
          <div>
            <div class="flex items-center gap-1.5 text-[#b3b3b3]"><span class="w-2 h-2 rounded-full bg-white/55"></span> Temp Cache</div>
            <div class="font-bold tabular-nums">{formatBytes(storage.tempCacheBytes)} · {storage.tempCacheCount}</div>
          </div>
        </div>

        <div class="space-y-1.5">
          <div class="text-[12px] text-[#b3b3b3]">Cache limit</div>
          <div class="grid grid-cols-4 gap-1.5">
            {#each LIMITS as opt}
              <button
                onclick={() => settings && save({ ...settings, cacheBudgetMb: opt.mb })}
                class="h-8 rounded-full text-[11px] font-semibold cursor-pointer {settings.cacheBudgetMb === opt.mb ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2a2a2a] text-white'}"
              >{opt.label}</button>
            {/each}
          </div>
        </div>
      </div>
    {/if}

    <!-- Hidden Songs Manager -->
    <div class="rounded-[12px] bg-[#1e1e1e] p-4 space-y-3">
      <div class="flex items-center justify-between gap-2">
        <button onclick={() => (showHidden = !showHidden)} class="flex items-center gap-2 text-[15px] font-bold cursor-pointer">
          <Ban class="w-4 h-4 text-rose-400" />
          <span>Hidden Songs ({library.hiddenTracks.length})</span>
        </button>
        {#if library.hiddenTracks.length > 0}
          <button onclick={() => void unhideAllTracks()} class="h-7 px-3 rounded-full bg-[#2a2a2a] text-[11px] font-semibold text-[#1db954] cursor-pointer">Unhide All</button>
        {/if}
      </div>
      {#if showHidden || library.hiddenTracks.length > 0}
        <div class="space-y-2">
          {#each library.hiddenTracks as h (h.trackUri)}
            <div class="flex items-center gap-3">
              <SafeArt src={h.artworkUrl} alt={h.title} className="w-10 h-10" />
              <div class="min-w-0 flex-1">
                <div class="text-[13px] font-medium truncate">{h.title}</div>
                <div class="text-[11px] text-[#b3b3b3] truncate">{h.artist}</div>
              </div>
              <button onclick={() => void unhideTrack(h.trackUri)} class="h-8 px-3 rounded-full bg-[#2a2a2a] text-[#1db954] text-[11px] font-bold shrink-0 cursor-pointer">Unhide</button>
            </div>
          {:else}
            <div class="text-xs text-[#b3b3b3]">No hidden songs.</div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Library Backup & Restore -->
    <div class="rounded-[12px] bg-[#1e1e1e] p-4 space-y-3">
      <div class="text-[15px] font-bold">Backup & Restore</div>
      <div class="text-[12px] text-[#b3b3b3]">Local playlists, removals, hidden songs, presets & Wrapped history.</div>
      <div class="flex gap-2">
        <button onclick={() => void exportBackup()} class="h-9 px-4 rounded-full bg-[#2a2a2a] text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer">
          <Download class="w-3.5 h-3.5" /> Export Backup
        </button>
        <label class="h-9 px-4 rounded-full bg-[#2a2a2a] text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer">
          <Upload class="w-3.5 h-3.5" /> Import Backup
          <input type="file" accept=".json,application/json" onchange={importBackup} class="hidden" />
        </label>
      </div>
    </div>
  </div>
</div>
