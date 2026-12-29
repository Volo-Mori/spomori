<script lang="ts">
  import { ArrowLeft, Download, Heart, MoreVertical, Pencil, Play, RefreshCw, Shuffle, Trash2 } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, refreshLibrary } from "../stores/library.svelte";
  import { player, sendCmd } from "../stores/player.svelte";
  import { goBack, navigate } from "../stores/router.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import type { PlaylistSummary, TrackScope } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
  import VirtualTrackList from "../components/library/VirtualTrackList.svelte";

  let { uri, fixedTitle, fixedScope }: { uri?: string; fixedTitle?: string; fixedScope?: TrackScope } = $props();

  let summary = $state<PlaylistSummary | null>(null);
  let refreshKey = $state(0);
  let editingName = $state(false);
  let draftName = $state("");
  let mobileFilterOpen = $state(false);

  let scope = $derived<TrackScope>(fixedScope ?? { kind: "playlist", uri: uri ?? "" });
  let contextUri = $derived(uri ?? fixedScope?.kind ?? "library");
  let headerTitle = $derived(fixedTitle ?? summary?.name ?? "Playlist");
  let accent = $derived(fixedScope?.kind === "liked" ? "#4B39A8" : (summary?.accentHex ?? "#1db954"));

  async function load(force = false) {
    const reqUri = uri;
    if (!reqUri || fixedScope) return;
    try {
      const detail = await api.getPlaylistDetail(reqUri, force);
      if (uri !== reqUri) return;
      summary = detail;
      draftName = detail.name;
      refreshKey += 1;
    } catch (e: any) {
      if (uri === reqUri) pushToast(e?.message ?? "Failed to load playlist", "error");
    }
  }

  $effect(() => {
    uri;
    fixedScope;
    editingName = false;
    load(false);
  });

  async function playAll() {
    if (uri && !fixedScope) {
      const uris = await api.getPlaylistTrackUris(uri);
      if (uris.length > 0) {
        await sendCmd({ type: "playContext", contextUri, trackUris: uris, startIndex: 0 });
      }
      return;
    }
    const page = await api.queryTracksWindow({
      scope,
      filter: null,
      sortBy: "addedAt",
      sortDir: "desc",
      offset: 0,
      limit: 120,
    });
    if (page.items.length > 0) {
      await sendCmd({
        type: "playContext",
        contextUri,
        trackUris: page.items.map((t) => t.uri),
        startIndex: 0,
      });
    }
  }

  async function saveRename() {
    const reqUri = uri;
    const nextName = draftName.trim();
    if (!reqUri || !nextName) {
      editingName = false;
      return;
    }
    try {
      await api.renamePlaylist(reqUri, nextName);
      if (uri === reqUri && summary) summary = { ...summary, name: nextName };
      await refreshLibrary();
      pushToast(`Renamed to "${nextName}"`);
    } catch (e: any) {
      pushToast(e?.message ?? "Rename failed", "error");
    } finally {
      editingName = false;
    }
  }

  async function downloadAll() {
    if (!uri) return;
    const plUri = uri;
    const s = new Set(library.savingPlaylists);
    s.add(plUri);
    library.savingPlaylists = s;
    try {
      const count = await api.downloadPlaylist(plUri);
      pushToast(`Queued ${count} tracks for offline caching`);
    } catch (e: any) {
      pushToast(e?.message ?? "Download failed", "error");
    } finally {
      setTimeout(() => {
        const f = new Set(library.savingPlaylists);
        f.delete(plUri);
        library.savingPlaylists = f;
      }, 2500);
    }
  }

  async function dedupeAll() {
    if (!uri) return;
    try {
      const rep = await api.dedupePlaylist(uri);
      if (rep.removedCount > 0) {
        pushToast(`Removed ${rep.removedCount} duplicate${rep.removedCount === 1 ? "" : "s"}`);
        await load(false);
        await refreshLibrary();
      } else {
        pushToast("No duplicates found", "info");
      }
    } catch (e: any) {
      pushToast(e?.message ?? "Deduplicate failed", "error");
    }
  }

  async function delPlaylist() {
    if (!uri) return;
    await api.deletePlaylist(uri);
    await refreshLibrary();
    navigate({ view: "home" });
    pushToast("Deleted playlist");
  }
</script>

<div class="flex flex-col h-full min-h-0">
  <!-- Mobile 1:1 Spotify Playlist Header -->
  <div
    class="flex md:hidden flex-col px-4 pt-3 pb-3 shrink-0 relative"
    style="background: linear-gradient(180deg, {accent}aa 0%, #121212 100%);"
  >
    <div class="flex items-start justify-between">
      <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/35 flex items-center justify-center text-white cursor-pointer shrink-0" aria-label="Back">
        <ArrowLeft class="w-5 h-5" />
      </button>
      <div class="my-0.5">
        {#if fixedScope?.kind === "liked"}
          <div class="w-[184px] h-[184px] rounded-[6px] bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] shadow-2xl flex items-center justify-center">
            <Heart class="w-20 h-20 text-white fill-white drop-shadow-lg" />
          </div>
        {:else}
          <CachedImage src={summary?.artworkUrl ?? null} alt={headerTitle} rounded="rounded-[6px]" className="w-[184px] h-[184px] shadow-2xl" />
        {/if}
      </div>
      {#if uri && !fixedScope}
        <button onclick={dedupeAll} class="w-9 h-9 rounded-full bg-black/35 flex items-center justify-center text-white cursor-pointer shrink-0" aria-label="Dedupe">
          <MoreVertical class="w-5 h-5" />
        </button>
      {:else}
        <div class="w-9 h-9 shrink-0"></div>
      {/if}
    </div>
    <h1 class="text-[24px] font-bold text-white tracking-tight mt-3 truncate">{headerTitle}</h1>
    {#if summary?.description}
      <p class="text-[12px] text-[#b3b3b3] line-clamp-2 mt-0.5">{summary.description}</p>
    {/if}
    <div class="flex items-center justify-between mt-2.5">
      <div class="flex items-center gap-2 text-[#b3b3b3]">
        <button
          onclick={() => (mobileFilterOpen = !mobileFilterOpen)}
          class="h-8 px-3 rounded-full text-xs font-medium cursor-pointer {mobileFilterOpen ? 'bg-[#1db954] text-black' : 'bg-white/10 text-white'}"
        >
          Filter
        </button>
        {#if uri && !fixedScope}
          <button onclick={downloadAll} class="h-8 px-3 rounded-full text-xs font-medium flex items-center gap-1.5 cursor-pointer {uri && library.savingPlaylists.has(uri) ? 'bg-[#1db954] text-black' : 'bg-white/10 text-white'}" aria-label="Download offline">
            {#if uri && library.savingPlaylists.has(uri)}
              <span class="w-3 h-3 border-2 border-black/30 border-t-black rounded-full animate-spin"></span> Saving…
            {:else}
              <Download class="w-3.5 h-3.5" /> Save
            {/if}
          </button>
          <button onclick={dedupeAll} class="h-8 px-3 rounded-full bg-white/10 text-xs font-medium text-white cursor-pointer">Dedupe</button>
        {/if}
      </div>
      <div class="flex items-center gap-4">
        <button
          onclick={() => sendCmd({ type: "setShuffle", enabled: !player.snapshot.shuffle })}
          class="p-1.5 cursor-pointer {player.snapshot.shuffle ? 'text-[#1db954]' : 'text-[#b3b3b3]'}"
          aria-label="Shuffle"
        >
          <Shuffle class="w-6 h-6" />
        </button>
        <button
          onclick={playAll}
          class="w-[50px] h-[50px] rounded-full bg-[#1db954] text-black flex items-center justify-center shadow-lg active:scale-95 transition-transform cursor-pointer"
          aria-label="Play"
        >
          <Play class="w-6 h-6 fill-black ml-0.5" />
        </button>
      </div>
    </div>
  </div>

  <!-- Desktop Playlist Header -->
  <div
    class="hidden md:flex px-6 pt-7 pb-5 items-end gap-5 shrink-0"
    style="background: linear-gradient(180deg, {accent}aa 0%, #121212 100%);"
  >
    {#if fixedScope?.kind === "liked"}
      <div class="w-44 h-44 shrink-0 rounded-lg bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] shadow-2xl flex items-center justify-center">
        <Heart class="w-16 h-16 text-white fill-white drop-shadow-lg" />
      </div>
    {:else}
      <CachedImage src={summary?.artworkUrl ?? null} alt={headerTitle} className="w-40 h-40 shadow-2xl" />
    {/if}
    <div class="min-w-0 flex-1 space-y-2">
      <div class="text-xs font-semibold uppercase tracking-wider text-white/80">
        {fixedScope ? "Library" : "Playlist"}
      </div>
      {#if editingName}
        <input
          bind:value={draftName}
          onblur={saveRename}
          onkeydown={(e) => {
            if (e.key === "Enter") saveRename();
            if (e.key === "Escape") editingName = false;
          }}
          class="text-3xl font-extrabold text-white bg-white/10 rounded px-2 py-0.5 outline-none w-full max-w-lg"
        />
      {:else}
        <h1 class="text-4xl font-extrabold text-white tracking-tight truncate">{headerTitle}</h1>
      {/if}
      {#if summary?.description}
        <p class="text-sm text-[#c4c4c4] line-clamp-2">{summary.description}</p>
      {/if}
      <div class="flex items-center gap-3 pt-1">
        <button
          onclick={playAll}
          class="w-12 h-12 rounded-full bg-[#1db954] hover:bg-[#1ed760] hover:scale-105 transition-transform flex items-center justify-center cursor-pointer shadow-lg"
          title="Play"
        >
          <Play class="w-5 h-5 fill-black text-black ml-0.5" />
        </button>
        {#if uri && !fixedScope}
          <button
            onclick={downloadAll}
            class="p-2 rounded-full text-[#b3b3b3] hover:text-[#1db954] hover:bg-white/10 cursor-pointer"
            title="Download playlist offline"
          >
            <Download class="w-4 h-4" />
          </button>
          <button
            onclick={dedupeAll}
            class="px-3 py-1 rounded-full bg-white/10 hover:bg-white/20 text-[11px] font-semibold text-white cursor-pointer"
            title="Remove exact & normalized duplicates"
          >
            Dedupe
          </button>
        {/if}
        {#if uri && summary?.source === "spotify"}
          <button
            onclick={() => load(true)}
            class="p-2 rounded-full text-[#b3b3b3] hover:text-white hover:bg-white/10 cursor-pointer"
            title="Refresh from Spotify"
          >
            <RefreshCw class="w-4 h-4" />
          </button>
        {/if}
        {#if uri && summary?.source !== "spotify" && !fixedScope}
          <button
            onclick={() => {
              draftName = summary?.name ?? "";
              editingName = true;
            }}
            class="p-2 rounded-full text-[#b3b3b3] hover:text-white hover:bg-white/10 cursor-pointer"
            title="Rename playlist"
          >
            <Pencil class="w-4 h-4" />
          </button>
          <button
            onclick={delPlaylist}
            class="p-2 rounded-full text-[#b3b3b3] hover:text-red-400 hover:bg-white/10 cursor-pointer"
            title="Delete playlist"
          >
            <Trash2 class="w-4 h-4" />
          </button>
        {/if}
      </div>
    </div>
  </div>

  <VirtualTrackList {scope} {contextUri} {refreshKey} {mobileFilterOpen} />
</div>
