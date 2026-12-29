<script lang="ts">
  import { ArrowLeft, LogOut, RefreshCw, SlidersHorizontal } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, syncSpotify } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { goBack } from "../../lib/stores/router.svelte";
  import { pushToast, ui } from "../../lib/stores/ui.svelte";
  import type { AppSettings } from "../../lib/types";

  let settings = $state<AppSettings | null>(null);
  let spDc = $state("");

  $effect(() => {
    api.getSettings().then((s) => (settings = s)).catch(() => {});
  });

  async function save(patch: AppSettings) {
    settings = patch;
    try {
      settings = await api.updateSettings(patch);
    } catch {
      pushToast("Failed to save setting", "error");
    }
  }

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
      {/if}
    </div>
  </div>
</div>
