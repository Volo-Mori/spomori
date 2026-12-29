<script lang="ts">
  import {
    ArrowLeft,
    Download,
    Heart,
    MoreVertical,
    Pencil,
    Play,
    PlusCircle,
    RefreshCw,
    Shuffle,
    Trash2,
    X,
  } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, refreshLibrary } from "../stores/library.svelte";
  import { player, sendCmd } from "../stores/player.svelte";
  import { goBack, navigate } from "../stores/router.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import type { PlaylistSummary, Track, TrackScope } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
  import VirtualTrackList from "../components/library/VirtualTrackList.svelte";

  let { uri, fixedTitle, fixedScope }: { uri?: string; fixedTitle?: string; fixedScope?: TrackScope } = $props();

  let summary = $state<PlaylistSummary | null>(null);
  let refreshKey = $state(0);
  let editingName = $state(false);
  let draftName = $state("");
  let mobileFilterOpen = $state(false);
  let scrolledPastHero = $state(false);
  let heroProgress = $state(0);
  let mobileScrollEl = $state<HTMLDivElement | null>(null);

  // Recommended Songs state (Spotify-style footer)
  let recBuffer = $state<Track[]>([]);
  let recSeedOffset = $state(0);
  let recLoading = $state(false);
  let visibleRecs = $derived(recBuffer.slice(0, 6));

  let scope = $derived<TrackScope>(fixedScope ?? { kind: "playlist", uri: uri ?? "" });
  let contextUri = $derived(uri ?? fixedScope?.kind ?? "library");
  let headerTitle = $derived(fixedTitle ?? summary?.name ?? "Playlist");
  let accent = $derived(fixedScope?.kind === "liked" ? "#4B39A8" : (summary?.accentHex ?? "#1db954"));
  let dlProg = $derived(uri ? library.playlistDownloads[uri] : undefined);
  let isDownloadingAll = $derived(Boolean(dlProg?.active || (uri && library.savingPlaylists.has(uri))));
  let dlPct = $derived(dlProg && dlProg.total > 0 ? Math.min(100, Math.round((dlProg.completed / dlProg.total) * 100)) : 0);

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
      if (uri === reqUri) {
        pushToast(e?.message ?? "Failed to load playlist", "error");
      }
    }
  }

  async function loadRecs(nextSeed = false) {
    const reqUri = uri;
    if (!reqUri || fixedScope) return;
    if (nextSeed) recSeedOffset += 1;
    const offset = recSeedOffset;
    recLoading = true;
    try {
      const items = await api.getPlaylistRecommendations(reqUri, offset, 18);
      if (uri !== reqUri) return;
      recBuffer = items;
    } catch {
      if (uri === reqUri) recBuffer = [];
    } finally {
      if (uri === reqUri) recLoading = false;
    }
  }

  async function addRecToPlaylist(track: Track) {
    const reqUri = uri;
    if (!reqUri) return;
    const title = track.title;
    const plName = summary?.name ?? "playlist";
    // Swap out immediately for crisp 0ms feedback
    recBuffer = recBuffer.filter((r) => r.uri !== track.uri);
    try {
      await api.addTracksToPlaylist(reqUri, [track.uri]);
      refreshKey += 1;
      await refreshLibrary();
      pushToast(`Added "${title}" to ${plName}`);
    } catch (e: any) {
      pushToast(e?.message ?? "Could not add track", "error");
    }
  }

  $effect(() => {
    uri;
    fixedScope;
    editingName = false;
    scrolledPastHero = false;
    recBuffer = [];
    recSeedOffset = 0;
    load(false);
    if (uri && !fixedScope) {
      void loadRecs(false);
    }
  });

  function onMobileScroll(e: Event) {
    const el = e.currentTarget as HTMLElement;
    const y = el.scrollTop;
    scrolledPastHero = y > 175;
    heroProgress = Math.min(1, Math.max(0, y / 220));
  }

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
      if (summary && uri === reqUri) summary = { ...summary, name: nextName };
      await refreshLibrary();
      pushToast(`Renamed to "${nextName}"`);
    } catch (e: any) {
      pushToast(e?.message ?? "Rename failed", "error");
    } finally {
      editingName = false;
    }
  }

  async function downloadAll() {
    const plUri = uri;
    if (!plUri) return;
    if (isDownloadingAll) {
      await api.cancelPlaylistDownload(plUri);
      pushToast("Stopped offline download");
      return;
    }
    const s = new Set(library.savingPlaylists);
    s.add(plUri);
    library.savingPlaylists = s;
    try {
      const count = await api.downloadPlaylist(plUri);
      pushToast(`Downloading ${count} tracks offline`);
    } catch (e: any) {
      const f = new Set(library.savingPlaylists);
      f.delete(plUri);
      library.savingPlaylists = f;
      pushToast(e?.message ?? "Download failed", "error");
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

<!-- Mobile: Single unified scroll container with collapsing Spotify sticky bar -->
<div class="flex flex-col h-full min-h-0 relative md:overflow-hidden">
  <!-- Compact Collapsing Sticky Header (Mobile only, fades in after scrolling past hero) -->
  <div
    class="glass-surface flex md:hidden items-center justify-between px-4 z-30 absolute top-0 left-0 right-0 h-14 border-b border-white/[0.08] transition-opacity duration-200 {scrolledPastHero
      ? 'opacity-100 pointer-events-auto shadow-lg'
      : 'opacity-0 pointer-events-none'}"
    style="background: linear-gradient(180deg, {accent}cc, {accent}99);"
  >
    <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/25 flex items-center justify-center text-white cursor-pointer shrink-0" aria-label="Back">
      <ArrowLeft class="w-5 h-5" />
    </button>
    <span class="text-[16px] font-bold text-white truncate px-3 flex-1 text-center">{headerTitle}</span>
    <button
      onclick={playAll}
      class="w-10 h-10 rounded-full bg-[#1db954] text-black flex items-center justify-center shadow-lg cursor-pointer shrink-0 active:scale-95 transition-transform"
      aria-label="Play"
    >
      <Play class="w-5 h-5 fill-black ml-0.5" />
    </button>
  </div>

  <!-- Scrollable area on mobile; fixed header + virtual scroll on desktop -->
  <div
    bind:this={mobileScrollEl}
    onscroll={onMobileScroll}
    class="flex-1 min-h-0 overflow-y-auto md:overflow-hidden md:flex md:flex-col"
  >
    <!-- Mobile Hero Header (scrolls naturally inside unified container) -->
    <div
      class="flex md:hidden flex-col px-4 pt-3 pb-3 relative"
      style="background: linear-gradient(180deg, {accent}bb 0%, #0b0b0d 100%);"
    >
      <div class="flex items-start justify-between">
        <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/35 flex items-center justify-center text-white cursor-pointer shrink-0 active:scale-95 transition-transform" aria-label="Back">
          <ArrowLeft class="w-5 h-5" />
        </button>
        <div
          class="my-0.5 transition-transform duration-75"
          style="transform: scale({1 - heroProgress * 0.14}); opacity: {1 - heroProgress * 0.65};"
        >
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
      <div class="flex items-center justify-between mt-2.5 gap-2">
        <div class="flex items-center gap-2 text-[#b3b3b3] min-w-0">
          <button
            onclick={() => (mobileFilterOpen = !mobileFilterOpen)}
            class="h-8 px-3 rounded-full text-xs font-medium cursor-pointer shrink-0 {mobileFilterOpen ? 'bg-[#1db954] text-black' : 'bg-white/10 text-white'}"
          >
            Filter
          </button>
          {#if uri && !fixedScope}
            <button
              onclick={downloadAll}
              class="h-8 px-3 rounded-full text-xs font-medium flex items-center gap-1.5 cursor-pointer shrink-0 {isDownloadingAll ? 'bg-[#1db954] text-black font-bold' : 'bg-white/10 text-white'}"
              aria-label={isDownloadingAll ? "Cancel download" : "Download offline"}
            >
              {#if isDownloadingAll}
                <span class="w-3 h-3 border-2 border-black/30 border-t-black rounded-full animate-spin"></span>
                <span class="tabular-nums">{dlProg ? `${dlProg.completed}/${dlProg.total}` : "Saving"}</span>
                <X class="w-3 h-3 ml-0.5" />
              {:else}
                <Download class="w-3.5 h-3.5" /> Save
              {/if}
            </button>
            <button onclick={dedupeAll} class="h-8 px-3 rounded-full bg-white/10 text-xs font-medium text-white cursor-pointer shrink-0">Dedupe</button>
          {/if}
        </div>
        <div class="flex items-center gap-3 shrink-0">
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

      {#if isDownloadingAll && dlProg && dlProg.total > 0}
        <div class="mt-2.5 h-1 w-full rounded-full bg-white/10 overflow-hidden">
          <div class="h-full bg-[#1db954] transition-all duration-300" style="width: {dlPct}%;"></div>
        </div>
      {/if}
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
              class="h-8 px-3 rounded-full text-[11px] font-semibold flex items-center gap-1.5 cursor-pointer {isDownloadingAll ? 'bg-[#1db954] text-black' : 'bg-white/10 hover:bg-white/20 text-white'}"
              title={isDownloadingAll ? "Cancel download" : "Download playlist offline"}
            >
              {#if isDownloadingAll}
                <span class="w-3 h-3 border-2 border-black/30 border-t-black rounded-full animate-spin"></span>
                <span class="tabular-nums">Downloading {dlProg ? `${dlProg.completed}/${dlProg.total}` : "…"}</span>
                <X class="w-3 h-3" />
              {:else}
                <Download class="w-3.5 h-3.5" /> Save
              {/if}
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
        {#if isDownloadingAll && dlProg && dlProg.total > 0}
          <div class="h-1 w-64 rounded-full bg-white/10 overflow-hidden">
            <div class="h-full bg-[#1db954] transition-all duration-300" style="width: {dlPct}%;"></div>
          </div>
        {/if}
      </div>
    </div>

    <!-- Track List -->
    <div class="md:flex-1 md:min-h-0 md:flex md:flex-col">
      <VirtualTrackList {scope} {contextUri} {refreshKey} {mobileFilterOpen} scrollParentEl={mobileScrollEl} />
    </div>

    <!-- 1:1 Spotify Recommended Songs Footer (for playlists) -->
    {#if uri && !fixedScope}
      <section class="px-4 md:px-6 pt-7 shrink-0" style="padding-bottom: calc(156px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
        <div class="mb-3">
          <h2 class="text-[20px] font-bold text-white tracking-tight">Recommended Songs</h2>
          <p class="text-[13px] text-[#b3b3b3]">Based on the songs in this playlist</p>
        </div>

        {#if recLoading && visibleRecs.length === 0}
          <div class="py-6 text-sm text-[#a7a7a7] flex items-center gap-2">
            <span class="w-4 h-4 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full animate-spin"></span>
            Finding songs…
          </div>
        {:else if visibleRecs.length > 0}
          <div class="space-y-1">
            {#each visibleRecs as rec (rec.uri)}
              <div class="flex items-center gap-3 h-14 px-1 rounded-md hover:bg-white/[0.06]">
                <button
                  onclick={() => sendCmd({ type: "playTrack", trackUri: rec.uri })}
                  class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
                >
                  <CachedImage src={rec.artworkUrl} alt={rec.title} rounded="rounded-[4px]" className="w-12 h-12 shrink-0" />
                  <div class="min-w-0">
                    <div class="text-[15px] font-medium text-white truncate">{rec.title}</div>
                    <div class="text-[13px] text-[#b3b3b3] truncate">{rec.artistsDisplay}</div>
                  </div>
                </button>
                <button
                  onclick={() => addRecToPlaylist(rec)}
                  class="w-10 h-10 flex items-center justify-center text-[#b3b3b3] hover:text-[#1db954] shrink-0 cursor-pointer"
                  aria-label="Add to playlist"
                >
                  <PlusCircle class="w-5 h-5" />
                </button>
              </div>
            {/each}
          </div>
        {/if}

        <div class="pt-4 flex justify-center">
          <button
            onclick={() => loadRecs(true)}
            disabled={recLoading}
            class="h-10 px-7 rounded-full bg-white text-[#121212] text-[14px] font-bold active:scale-95 transition-transform cursor-pointer disabled:opacity-60 flex items-center gap-2"
          >
            {#if recLoading}
              <span class="w-3.5 h-3.5 border-2 border-black/30 border-t-black rounded-full animate-spin"></span>
            {/if}
            Refresh
          </button>
        </div>
      </section>
    {:else}
      <!-- Bottom clearance for Liked Songs / Downloads / History -->
      <div class="md:hidden shrink-0" style="height: calc(156px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"></div>
    {/if}
  </div>
</div>
