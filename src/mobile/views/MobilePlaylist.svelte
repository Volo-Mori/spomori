<script lang="ts">
  import {
    ArrowDown,
    ArrowDownUp,
    ArrowLeft,
    Ban,
    Download,
    Heart,
    MoreVertical,
    Play,
    PlusCircle,
    Search,
    Shuffle,
    X,
  } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, refreshLibrary } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { goBack } from "../../lib/stores/router.svelte";
  import { pushToast, ui } from "../../lib/stores/ui.svelte";
  import type { PlaylistSummary, Track, TrackScope } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";
  import SwipeTrackRow from "../components/SwipeTrackRow.svelte";

  let { uri, fixedTitle, fixedScope }: { uri?: string; fixedTitle?: string; fixedScope?: TrackScope } = $props();

  let summary = $state<PlaylistSummary | null>(null);
  let tracks = $state<Track[]>([]);
  let totalCount = $state(0);
  let loading = $state(true);
  let filter = $state("");
  let filterOpen = $state(false);
  let scrolled = $state(false);
  let recs = $state<Track[]>([]);
  let recOffset = $state(0);
  let recLoading = $state(false);
  let sortMode = $state<"position" | "title" | "artist" | "duration" | "downloaded">("position");
  let menuOpen = $state(false);
  let renaming = $state(false);
  let renameDraft = $state("");
  let confirmDelete = $state(false);
  let removedSyncedCount = $state(0);
  let pullY = $state(0);
  let refreshing = $state(false);
  let pullStartY = 0;

  let scope = $derived<TrackScope>(fixedScope ?? { kind: "playlist", uri: uri ?? "" });
  let playlistKey = $derived(uri ?? (fixedScope?.kind === "liked" ? "liked" : ""));
  let contextUri = $derived(uri ?? fixedScope?.kind ?? "library");
  let title = $derived(fixedTitle ?? summary?.name ?? "Playlist");
  let accent = $derived(fixedScope?.kind === "liked" ? "#4B39A8" : (summary?.accentHex ?? "#1e3a5f"));
  let dlProg = $derived(uri ? library.playlistDownloads[uri] : undefined);
  let isDlAll = $derived(Boolean(dlProg?.active || (uri && library.savingPlaylists.has(uri))));
  let dlPct = $derived(dlProg && dlProg.total > 0 ? Math.min(100, Math.round((dlProg.completed / dlProg.total) * 100)) : 0);
  let displayTracks = $derived.by(() => {
    if (sortMode === "position") return tracks;
    const copy = [...tracks];
    if (sortMode === "title") copy.sort((a, b) => a.title.localeCompare(b.title));
    else if (sortMode === "artist") copy.sort((a, b) => a.artistsDisplay.localeCompare(b.artistsDisplay));
    else if (sortMode === "duration") copy.sort((a, b) => b.durationMs - a.durationMs);
    else if (sortMode === "downloaded") {
      copy.sort((a, b) => Number(b.isPinnedAudio || library.downloadedUris.has(b.uri)) - Number(a.isPinnedAudio || library.downloadedUris.has(a.uri)));
    }
    return copy;
  });
  const SORT_LABELS: Record<typeof sortMode, string> = {
    position: "Custom order",
    title: "Title A–Z",
    artist: "Artist A–Z",
    duration: "Duration",
    downloaded: "Downloaded",
  };
  function cycleSort() {
    const order: (typeof sortMode)[] = ["position", "title", "artist", "duration", "downloaded"];
    sortMode = order[(order.indexOf(sortMode) + 1) % order.length];
  }
  async function removeTrack(track: Track) {
    if (!playlistKey) return;
    const origIdx = tracks.findIndex((x) => x.uri === track.uri);
    const saved = [...tracks];
    tracks = tracks.filter((x) => x.uri !== track.uri);
    totalCount = Math.max(0, totalCount - 1);
    try {
      const idx = await api.removeTrackFromPlaylist(playlistKey, track.uri);
      if (playlistKey === "liked") {
        const lk = new Set(library.likedUris);
        lk.delete(track.uri);
        library.likedUris = lk;
      } else if (summary?.source === "spotify") {
        removedSyncedCount += 1;
      }
      pushToast(`Removed "${track.title}" from playlist`, "info", {
        label: "Undo",
        onClick: async () => {
          try {
            await api.restoreTrackToPlaylist(playlistKey, track.uri, idx ?? (origIdx >= 0 ? origIdx : null));
            await refreshLibrary();
            await loadAllTracks(scope, filter);
            if (uri && !fixedScope) removedSyncedCount = await api.countRemovedSyncedTracks(uri).catch(() => 0);
            pushToast(`Restored "${track.title}"`);
          } catch {
            pushToast("Could not undo removal", "error");
          }
        },
      });
    } catch {
      tracks = saved;
      totalCount = saved.length;
      pushToast("Could not remove song", "error");
    }
  }
  function openTrackMenu(track: Track) {
    ui.actionSheetContext = playlistKey ? { playlistUri: playlistKey, onRemoved: (tr) => void removeTrack(tr) } : null;
    ui.actionSheetTrack = track;
  }
  async function sharePlaylist() {
    menuOpen = false;
    const txt = `Check out "${title}" (${totalCount} songs) on Spomori${uri?.startsWith("spotify:playlist:") ? `\nhttps://open.spotify.com/playlist/${uri.split(":").pop()}` : ""}`;
    const b = (window as unknown as { SpomoriAndroid?: { shareText?: (t: string, x: string) => void } }).SpomoriAndroid;
    if (b?.shareText) b.shareText(title, txt);
    else { await navigator.clipboard.writeText(txt).catch(() => {}); pushToast("Playlist copied"); }
  }
  async function queuePlaylist() {
    menuOpen = false;
    for (const t of tracks.slice(0, 50)) {
      await sendCmd({ type: "enqueueEnd", trackUri: t.uri });
    }
    pushToast(`Queued ${Math.min(tracks.length, 50)} songs`);
  }
  async function restoreRemoved() {
    if (!uri) return;
    menuOpen = false;
    const n = await api.restoreSyncedPlaylistRemovals(uri);
    removedSyncedCount = 0;
    await loadAllTracks(scope, filter);
    pushToast(`Restored ${n} removed ${n === 1 ? "track" : "tracks"}`);
  }
  async function saveRename() {
    if (!uri || !renameDraft.trim()) return;
    await api.renamePlaylist(uri, renameDraft.trim());
    if (summary) summary = { ...summary, name: renameDraft.trim() };
    await refreshLibrary();
    renaming = false;
    menuOpen = false;
    pushToast("Playlist renamed");
  }
  async function deletePlaylistNow() {
    if (!uri) return;
    await api.deletePlaylist(uri);
    await refreshLibrary();
    menuOpen = false;
    confirmDelete = false;
    pushToast(`Deleted "${title}"`);
    goBack();
  }

  // Render 100% of tracks cleanly in batches so Peace (146) & Liked Songs (172) NEVER truncate at 60!
  async function loadAllTracks(reqScope: TrackScope, q: string, allowForceHydrate = true) {
    loading = true;
    const all: Track[] = [];
    let offset = 0;
    let total = 0;
    const limit = 200;
    try {
      for (let i = 0; i < 20; i++) {
        const page = await api.queryTracksWindow({
          scope: reqScope,
          filter: q.trim() || null,
          sortBy: reqScope.kind === "playlist" ? "position" : "addedAt",
          sortDir: reqScope.kind === "playlist" ? "asc" : "desc",
          offset,
          limit,
        });
        total = page.totalCount;
        all.push(...page.items);
        offset += page.items.length;
        if (page.items.length === 0 || offset >= total) break;
      }
      if (
        allowForceHydrate &&
        !q.trim() &&
        all.length === 0 &&
        reqScope.kind === "playlist" &&
        reqScope.uri.startsWith("spotify:playlist:")
      ) {
        try {
          const fresh = await api.getPlaylistDetail(reqScope.uri, true);
          if (uri === reqScope.uri) summary = fresh;
          await loadAllTracks(reqScope, q, false);
          return;
        } catch {}
      }
      totalCount = total;
      tracks = all;
    } catch {
      pushToast("Failed to load tracks", "error");
    } finally {
      loading = false;
    }
  }

  async function loadRecs(next = false) {
    const reqUri = uri;
    if (!reqUri || fixedScope) return;
    if (next) recOffset += 1;
    recLoading = true;
    try {
      const items = await api.getPlaylistRecommendations(reqUri, recOffset, 18);
      if (uri === reqUri) recs = items;
    } catch {
      if (uri === reqUri) recs = [];
    } finally {
      if (uri === reqUri) recLoading = false;
    }
  }

  $effect(() => {
    const reqUri = uri;
    const reqScope = scope;
    filter = "";
    filterOpen = false;
    scrolled = false;
    recs = [];
    recOffset = 0;
    if (reqUri && !fixedScope) {
      api.getPlaylistDetail(reqUri, false).then((d) => { if (uri === reqUri) summary = d; }).catch(() => {});
      api.countRemovedSyncedTracks(reqUri).then((n) => { if (uri === reqUri) removedSyncedCount = n; }).catch(() => {});
      void loadRecs(false);
    } else {
      summary = null;
      removedSyncedCount = 0;
    }
    void loadAllTracks(reqScope, "");
  });

  let filterTimer: ReturnType<typeof setTimeout> | null = null;
  function onFilterInput() {
    if (filterTimer) clearTimeout(filterTimer);
    filterTimer = setTimeout(() => void loadAllTracks(scope, filter), 140);
  }

  async function playFrom(idx: number) {
    if (displayTracks.length === 0) return;
    await sendCmd({
      type: "playContext",
      contextUri,
      trackUris: displayTracks.map((t) => t.uri),
      startIndex: idx,
    });
  }

  async function downloadAll() {
    if (!uri) return;
    if (isDlAll) {
      await api.cancelPlaylistDownload(uri);
      pushToast("Stopped offline download");
      return;
    }
    const s = new Set(library.savingPlaylists);
    s.add(uri);
    library.savingPlaylists = s;
    try {
      const n = await api.downloadPlaylist(uri);
      pushToast(`Downloading ${n} tracks offline`);
    } catch {
      const f = new Set(library.savingPlaylists);
      f.delete(uri);
      library.savingPlaylists = f;
      pushToast("Download failed", "error");
    }
  }

  async function addRec(track: Track) {
    if (!uri) return;
    recs = recs.filter((r) => r.uri !== track.uri);
    try {
      await api.addTracksToPlaylist(uri, [track.uri]);
      await loadAllTracks(scope, filter);
      await refreshLibrary();
      pushToast(`Added "${track.title}"`);
    } catch {
      pushToast("Could not add track", "error");
    }
  }
</script>

<div class="relative h-full bg-[#121212] text-white">
  <!-- Collapsing sticky top bar (1:1 Spotify 04-playlist-scrolled.png) -->
  <div
    class="absolute top-0 left-0 right-0 h-14 px-4 flex items-center justify-between z-30 transition-opacity duration-200 {scrolled ? 'opacity-100 pointer-events-auto shadow-lg' : 'opacity-0 pointer-events-none'}"
    style="background: {accent};"
  >
    <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/25 flex items-center justify-center cursor-pointer shrink-0" aria-label="Back">
      <ArrowLeft class="w-5 h-5" />
    </button>
    <span class="text-[16px] font-bold truncate px-3 flex-1 text-center">{title}</span>
    <button onclick={() => void playFrom(0)} class="w-11 h-11 rounded-full bg-[#1db954] text-black flex items-center justify-center shadow-lg cursor-pointer shrink-0 translate-y-2" aria-label="Play">
      <Play class="w-5 h-5 fill-black ml-0.5" />
    </button>
  </div>

  <!-- Unified single scroll container -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="h-full overflow-y-auto overflow-x-hidden"
    onscroll={(e) => (scrolled = (e.currentTarget as HTMLElement).scrollTop > 160)}
    ontouchstart={(e) => { pullStartY = (e.currentTarget as HTMLElement).scrollTop === 0 ? (e.touches[0]?.clientY ?? 0) : -1; }}
    ontouchmove={(e) => { if (pullStartY > 0 && (e.currentTarget as HTMLElement).scrollTop === 0) { const dy = (e.touches[0]?.clientY ?? 0) - pullStartY; if (dy > 0) pullY = Math.min(64, dy * 0.5); } }}
    ontouchend={async () => { if (pullY >= 46 && !refreshing) { refreshing = true; try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {} await loadAllTracks(scope, filter); refreshing = false; } pullY = 0; pullStartY = 0; }}
    style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"
  >
    {#if pullY > 8 || refreshing}
      <div class="flex justify-center items-center overflow-hidden" style="height: {refreshing ? 40 : pullY}px;">
        <span class="w-5 h-5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full {refreshing ? 'animate-spin' : ''}"></span>
      </div>
    {/if}
    <!-- Hero header (1:1 Spotify 04-playlist-top.png) -->
    <div class="px-4 pt-3 pb-3" style="background: linear-gradient(180deg, {accent}cc 0%, #121212 100%);">
      <div class="flex items-start justify-between">
        <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/35 flex items-center justify-center cursor-pointer shrink-0" aria-label="Back">
          <ArrowLeft class="w-5 h-5" />
        </button>
        {#if fixedScope?.kind === "liked"}
          <div class="w-[176px] h-[176px] rounded-[6px] bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] shadow-2xl flex items-center justify-center">
            <Heart class="w-20 h-20 text-white fill-white" />
          </div>
        {:else if fixedScope?.kind === "downloads"}
          <div class="w-[176px] h-[176px] rounded-[6px] bg-[#006450] shadow-2xl flex items-center justify-center">
            <Download class="w-20 h-20 text-[#1db954]" />
          </div>
        {:else}
          <SafeArt src={summary?.artworkUrl ?? null} alt={title} rounded="rounded-[6px]" className="w-[176px] h-[176px] shadow-2xl" />
        {/if}
        {#if uri && !fixedScope}
          <button onclick={() => { renameDraft = title; renaming = false; confirmDelete = false; menuOpen = true; }} class="w-9 h-9 rounded-full bg-black/35 flex items-center justify-center cursor-pointer shrink-0" aria-label="Playlist options">
            <MoreVertical class="w-5 h-5" />
          </button>
        {:else}
          <div class="w-9 h-9 shrink-0"></div>
        {/if}
      </div>

      <h1 class="text-[26px] font-bold tracking-[-0.02em] mt-3 truncate">{title}</h1>
      <div class="text-[13px] text-[#d4d4d4] tabular-nums mt-0.5">{totalCount} songs</div>

      <div class="flex items-center justify-between mt-3">
        <div class="flex items-center gap-1.5 min-w-0">
          <button
            onclick={() => (filterOpen = !filterOpen)}
            class="h-8 px-2.5 rounded-full text-[11px] font-semibold flex items-center gap-1 whitespace-nowrap cursor-pointer {filterOpen ? 'bg-[#1db954] text-black' : 'bg-[#2a2a2a] text-white'}"
          >
            <Search class="w-3.5 h-3.5" /> Filter
          </button>
          <button
            onclick={cycleSort}
            class="h-8 px-2.5 rounded-full text-[11px] font-semibold flex items-center gap-1 whitespace-nowrap cursor-pointer {sortMode !== 'position' ? 'bg-[#1db954] text-black' : 'bg-[#2a2a2a] text-white'}"
          >
            <ArrowDownUp class="w-3 h-3" /> {SORT_LABELS[sortMode]}
          </button>
          {#if uri && !fixedScope}
            <button
              onclick={() => void downloadAll()}
              class="h-8 px-2.5 rounded-full text-[11px] font-semibold flex items-center gap-1 whitespace-nowrap cursor-pointer {isDlAll ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2a2a2a] text-white'}"
            >
              {#if isDlAll}
                <span class="w-3 h-3 border-2 border-black/30 border-t-black rounded-full animate-spin"></span>
                <span class="tabular-nums">{dlProg ? `${dlProg.completed}/${dlProg.total}` : "Saving"}</span>
                <X class="w-3 h-3" />
              {:else}
                <Download class="w-3.5 h-3.5" /> Save
              {/if}
            </button>
          {/if}
        </div>

        <div class="flex items-center gap-3">
          <button
            onclick={() => void sendCmd({ type: "setShuffle", enabled: !player.snapshot.shuffle })}
            class="p-1.5 cursor-pointer {player.snapshot.shuffle ? 'text-[#1db954]' : 'text-[#b3b3b3]'}"
            aria-label="Shuffle"
          >
            <Shuffle class="w-6 h-6" />
          </button>
          <button
            onclick={() => void playFrom(0)}
            class="w-[50px] h-[50px] rounded-full bg-[#1db954] text-black flex items-center justify-center shadow-lg active:scale-95 transition-transform cursor-pointer"
            aria-label="Play"
          >
            <Play class="w-6 h-6 fill-black ml-0.5" />
          </button>
        </div>
      </div>

      {#if isDlAll && dlProg && dlProg.total > 0}
        <div class="mt-2.5 h-1 rounded-full bg-white/15 overflow-hidden">
          <div class="h-full bg-[#1db954] transition-all duration-300" style="width: {dlPct}%;"></div>
        </div>
      {/if}

      {#if filterOpen}
        <input
          type="text"
          bind:value={filter}
          oninput={onFilterInput}
          placeholder="Find in playlist…"
          class="w-full h-9 px-3 rounded-[6px] bg-white/12 text-sm text-white placeholder:text-white/60 outline-none mt-3"
        />
      {/if}
    </div>

    <!-- Track Rows (100% of playlist — zero truncation) -->
    <div class="px-4">
      {#if loading && tracks.length === 0}
        <div class="py-10 text-sm text-[#b3b3b3] text-center">Loading songs…</div>
      {:else if tracks.length === 0}
        <div class="py-12 text-sm text-[#b3b3b3] text-center">No tracks yet.</div>
      {:else}
        {#each displayTracks as t, idx (t.uri + ":" + idx)}
          <SwipeTrackRow trackUri={t.uri} trackTitle={t.title} onRemove={playlistKey ? () => void removeTrack(t) : undefined}>
            <div class="h-[60px] flex items-center gap-3 {library.hiddenUris.has(t.uri) ? 'opacity-40' : ''}">
              <button
                onclick={() => { if (library.hiddenUris.has(t.uri)) { openTrackMenu(t); return; } void playFrom(idx); }}
                class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer active:scale-[0.99] transition-transform"
              >
                <SafeArt src={t.artworkUrl} videoId={t.matchedVideoId} alt={t.title} className="w-[48px] h-[48px]" />
                <div class="min-w-0 flex-1">
                  <div class="text-[15px] font-medium truncate flex items-center gap-1.5 {library.hiddenUris.has(t.uri) ? 'text-[#b3b3b3]' : player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">
                    {#if player.snapshot.currentTrack?.uri === t.uri && !library.hiddenUris.has(t.uri)}
                      <span class="eq-bars {player.snapshot.status === 'playing' ? '' : 'paused'}" aria-hidden="true"><span></span><span></span><span></span></span>
                    {/if}
                    <span class="truncate">{t.title}</span>
                  </div>
                  <div class="text-[13px] text-[#b3b3b3] truncate flex items-center gap-1.5 mt-0.5">
                    {#if library.hiddenUris.has(t.uri)}
                      <span class="inline-flex items-center gap-0.5 text-[10px] font-bold text-rose-400 shrink-0"><Ban class="w-3 h-3" /> Hidden</span>
                    {:else if library.downloadingUris.has(t.uri)}
                      <span class="w-3.5 h-3.5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full animate-spin shrink-0"></span>
                    {:else if t.isPinnedAudio || library.downloadedUris.has(t.uri)}
                      <span class="w-3.5 h-3.5 rounded-full bg-[#1db954] text-black flex items-center justify-center shrink-0">
                        <ArrowDown class="w-2.5 h-2.5 stroke-[3]" />
                      </span>
                    {/if}
                    {#if t.explicit}
                      <span class="text-[9px] font-bold px-1 rounded bg-[#a7a7a7] text-black leading-tight shrink-0">E</span>
                    {/if}
                    <span class="truncate">{t.artistsDisplay}</span>
                  </div>
                </div>
              </button>
              <button onclick={() => openTrackMenu(t)} class="w-10 h-10 -mr-2 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More">
                <MoreVertical class="w-5 h-5" />
              </button>
            </div>
          </SwipeTrackRow>
        {/each}
      {/if}
    </div>

    <!-- Recommended Songs (1:1 Spotify footer) -->
    {#if uri && !fixedScope}
      <section class="px-4 pt-8">
        <h2 class="text-[20px] font-bold text-white">Recommended Songs</h2>
        <p class="text-[13px] text-[#b3b3b3] mb-3">Based on the songs in this playlist</p>
        {#each recs.slice(0, 6) as rec (rec.uri)}
          <div class="h-[60px] flex items-center gap-3">
            <button onclick={() => void sendCmd({ type: "playTrack", trackUri: rec.uri })} class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer">
              <SafeArt src={rec.artworkUrl} videoId={rec.matchedVideoId} alt={rec.title} className="w-[48px] h-[48px]" />
              <div class="min-w-0">
                <div class="text-[15px] font-medium text-white truncate">{rec.title}</div>
                <div class="text-[13px] text-[#b3b3b3] truncate">{rec.artistsDisplay}</div>
              </div>
            </button>
            <button onclick={() => void addRec(rec)} class="w-10 h-10 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="Add to playlist">
              <PlusCircle class="w-5 h-5" />
            </button>
          </div>
        {/each}
        <div class="pt-4 flex justify-center">
          <button
            onclick={() => void loadRecs(true)}
            disabled={recLoading}
            class="h-10 px-7 rounded-full bg-white text-[#121212] text-[14px] font-bold active:scale-95 transition-transform cursor-pointer disabled:opacity-60"
          >
            {recLoading ? "Refreshing…" : "Refresh"}
          </button>
        </div>
      </section>
    {/if}
  </div>

  {#if menuOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={() => (menuOpen = false)}>
      <div class="w-full rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white px-4 pt-3 pb-2 shadow-2xl space-y-1" onclick={(e) => e.stopPropagation()}>
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto mb-2"></div>
        <div class="text-[15px] font-bold truncate pb-2 border-b border-white/10">{title}</div>
        {#if renaming}
          <div class="flex gap-2 py-2">
            <input bind:value={renameDraft} placeholder="Playlist name…" class="min-w-0 flex-1 h-10 px-3 rounded-[6px] bg-white/10 text-sm outline-none" />
            <button onclick={() => void saveRename()} class="h-10 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Save</button>
          </div>
        {:else if confirmDelete}
          <div class="py-3 space-y-2">
            <div class="text-sm text-white/90">Delete "{title}" permanently?</div>
            <div class="flex gap-2">
              <button onclick={() => (confirmDelete = false)} class="h-9 px-4 rounded-full bg-[#2a2a2a] text-xs font-semibold cursor-pointer">Cancel</button>
              <button onclick={() => void deletePlaylistNow()} class="h-9 px-4 rounded-full bg-rose-500 text-white text-xs font-bold cursor-pointer">Delete</button>
            </div>
          </div>
        {:else}
          <button onclick={() => (renaming = true)} class="w-full h-11 text-left text-[15px] cursor-pointer">Rename playlist</button>
          {#if summary?.source === "local"}
            <button onclick={() => (confirmDelete = true)} class="w-full h-11 text-left text-[15px] text-rose-400 cursor-pointer">Delete playlist</button>
          {/if}
          {#if removedSyncedCount > 0}
            <button onclick={() => void restoreRemoved()} class="w-full h-11 text-left text-[15px] text-[#1db954] font-semibold cursor-pointer">Restore removed tracks ({removedSyncedCount})</button>
          {/if}
          <button onclick={() => void queuePlaylist()} class="w-full h-11 text-left text-[15px] cursor-pointer">Add playlist to queue</button>
          <button onclick={() => void sharePlaylist()} class="w-full h-11 text-left text-[15px] cursor-pointer">Share playlist</button>
        {/if}
        <div style="height: max(56px, calc(env(safe-area-inset-bottom) + 8px), calc(var(--safe-bottom, 48px) + 8px));"></div>
      </div>
    </div>
  {/if}
</div>
