<script lang="ts">
  import { ChevronLeft, ChevronRight, RefreshCw, Search, User } from "lucide-svelte";
  import { formatIpcError } from "../../ipc";
  import { library, syncSpotify } from "../../stores/library.svelte";
  import { canGoBack, canGoForward, goBack, goForward, navigate } from "../../stores/router.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";

  async function handleSync() {
    if (!library.auth.authenticated) {
      navigate({ view: "settings" });
      return;
    }
    try {
      const stats = await syncSpotify();
      pushToast(`Synced ${stats.likedTracks} liked songs & ${stats.playlists} playlists`);
    } catch (e: unknown) {
      const msg = formatIpcError(e, "Spotify sync failed");
      console.error("[spomori:sync]", e);
      pushToast(msg, "error");
    }
  }
</script>

<header class="hidden md:flex h-14 px-4 items-center justify-between gap-3 shrink-0 bg-[#121212]/80 backdrop-blur-md border-b border-white/[0.05]">
  <div class="flex items-center gap-2">
    <button
      onclick={goBack}
      disabled={!canGoBack()}
      class="w-8 h-8 rounded-full bg-black/60 flex items-center justify-center text-white disabled:opacity-35 hover:bg-black cursor-pointer disabled:cursor-default"
      title="Back"
    >
      <ChevronLeft class="w-5 h-5" />
    </button>
    <button
      onclick={goForward}
      disabled={!canGoForward()}
      class="w-8 h-8 rounded-full bg-black/60 flex items-center justify-center text-white disabled:opacity-35 hover:bg-black cursor-pointer disabled:cursor-default"
      title="Forward"
    >
      <ChevronRight class="w-5 h-5" />
    </button>

    <button
      onclick={() => (ui.quickJumpOpen = true)}
      class="ml-2 flex items-center gap-2.5 h-9 px-3.5 rounded-full bg-[#242424] hover:bg-[#2c2c2c] text-[#b3b3b3] text-sm w-64 md:w-80 transition-colors cursor-pointer"
    >
      <Search class="w-4 h-4 shrink-0" />
      <span class="truncate">Quick jump or search…</span>
      <kbd class="ml-auto text-[11px] font-mono bg-black/40 border border-white/10 px-1.5 py-0.5 rounded text-[#a7a7a7]">
        Ctrl+K
      </kbd>
    </button>
  </div>

  <div class="flex items-center gap-2">
    {#if library.auth.authenticated}
      <button
        onclick={handleSync}
        disabled={library.syncing}
        class="flex items-center gap-1.5 h-8 px-3 rounded-full bg-[#242424] hover:bg-[#2e2e2e] text-xs font-medium text-[#e0e0e0] cursor-pointer disabled:opacity-50"
        title="Sync Spotify library metadata"
      >
        <RefreshCw class="w-3.5 h-3.5 {library.syncing ? 'animate-spin' : ''}" />
        <span>{library.syncing ? "Syncing…" : "Sync"}</span>
      </button>
    {/if}

    <button
      onclick={() => navigate({ view: "settings" })}
      class="flex items-center gap-2 h-8 pl-1 pr-3 rounded-full bg-black/70 hover:bg-[#242424] text-xs font-semibold cursor-pointer border border-white/10"
    >
      <div class="w-6 h-6 rounded-full bg-[#282828] flex items-center justify-center overflow-hidden">
        {#if library.auth.avatarUrl}
          <img src={library.auth.avatarUrl} alt="" decoding="async" class="w-full h-full object-cover" />
        {:else}
          <User class="w-3.5 h-3.5 {library.auth.authenticated ? 'text-[#1db954]' : 'text-[#b3b3b3]'}" />
        {/if}
      </div>
      <span class="max-w-28 truncate">
        {library.auth.authenticated ? library.auth.userName || "Spotify Connected" : "Connect Spotify"}
      </span>
    </button>
  </div>
</header>
