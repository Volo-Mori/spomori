<script lang="ts">
  import { ArrowDown, ArrowUp, Ban, Clock, Download, Heart, ListEnd, ListPlus, MoreVertical, Pin, Play, Radio, Search, Wand2 } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import {
    formatDuration,
    type SortDir,
    type SortField,
    type Track,
    type TrackScope,
  } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let {
    scope,
    contextUri,
    refreshKey = 0,
  }: {
    scope: TrackScope;
    contextUri: string;
    refreshKey?: number;
  } = $props();

  const ROW_H = 56;
  const WINDOW_SIZE = 60;

  let containerEl = $state<HTMLDivElement | null>(null);
  let filter = $state("");
  let pendingPlayUri = $state<string | null>(null);
  let hoverTimer: ReturnType<typeof setTimeout> | null = null;
  let preResolving = false;

  function scheduleHoverPreResolve(uri: string) {
    if (hoverTimer) clearTimeout(hoverTimer);
    if (uri.startsWith("local://") || preResolving) return;
    hoverTimer = setTimeout(() => {
      preResolving = true;
      api.preResolveTrack(uri).catch(() => {}).finally(() => {
        preResolving = false;
      });
    }, 350);
  }

  function cancelHoverPreResolve() {
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
  }
  let sortBy = $state<SortField>("position");
  let sortDir = $state<SortDir>("asc");
  let totalCount = $state(0);
  let windowOffset = $state(0);
  let rows = $state<Track[]>([]);
  let loading = $state(false);
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;

  async function fetchWindow(offset: number) {
    loading = true;
    try {
      const page = await api.queryTracksWindow({
        scope,
        filter: filter.trim() || null,
        sortBy,
        sortDir,
        offset,
        limit: WINDOW_SIZE,
      });
      totalCount = page.totalCount;
      windowOffset = page.offset;
      rows = page.items;
    } catch (e: any) {
      pushToast(e?.message ?? "Failed to load tracks", "error");
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    // Re-query when scope/sort/refreshKey changes
    scope;
    sortBy;
    sortDir;
    refreshKey;
    fetchWindow(0);
    if (containerEl) containerEl.scrollTop = 0;
  });

  function onFilterInput() {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => fetchWindow(0), 140);
  }

  function onScroll() {
    if (!containerEl) return;
    const firstVis = Math.floor(containerEl.scrollTop / ROW_H);
    const targetOffset = Math.max(0, firstVis - 15);
    if (
      Math.abs(targetOffset - windowOffset) >= 18 &&
      (targetOffset + WINDOW_SIZE <= totalCount + 20 || windowOffset !== Math.max(0, totalCount - WINDOW_SIZE))
    ) {
      fetchWindow(targetOffset);
    }
  }

  function toggleSort(col: SortField) {
    if (sortBy === col) {
      sortDir = sortDir === "asc" ? "desc" : "asc";
    } else {
      sortBy = col;
      sortDir = col === "addedAt" ? "desc" : "asc";
    }
  }

  async function playFromRow(globalIdx: number, track: Track) {
    pendingPlayUri = track.uri;
    try {
      if (scope.kind === "playlist") {
        const uris = await api.getPlaylistTrackUris(scope.uri);
        if (uris.length > 0 && sortBy === "position" && !filter.trim()) {
          await sendCmd({
            type: "playContext",
            contextUri,
            trackUris: uris,
            startIndex: globalIdx,
          });
          return;
        }
      }
      const uris = rows.map((r) => r.uri);
      const localIdx = Math.max(0, globalIdx - windowOffset);
      await sendCmd({
        type: "playContext",
        contextUri,
        trackUris: uris,
        startIndex: localIdx,
      });
    } catch {
      await sendCmd({ type: "playTrack", trackUri: track.uri });
    } finally {
      setTimeout(() => {
        if (pendingPlayUri === track.uri) pendingPlayUri = null;
      }, 600);
    }
  }
</script>

<div class="flex flex-col flex-1 min-h-0">
  <!-- Inline Filter Toolbar -->
  <div class="flex items-center justify-between gap-3 px-4 md:px-6 pb-3">
    <div class="relative flex-1 md:flex-none md:w-72">
      <Search class="w-4 h-4 text-[#8c8c8c] absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
      <input
        type="text"
        bind:value={filter}
        oninput={onFilterInput}
        placeholder="Filter tracks, artists, albums…"
        class="w-full h-9 md:h-8 pl-9 pr-3 rounded-md bg-white/[0.08] text-sm text-white placeholder:text-[#8c8c8c] outline-none focus:bg-white/[0.12]"
      />
    </div>
    <div class="text-xs text-[#a7a7a7] shrink-0 tabular-nums">{totalCount.toLocaleString()} songs</div>
  </div>

  <!-- Column Header (Desktop only) -->
  <div class="hidden md:grid grid-cols-[44px_minmax(220px,2fr)_minmax(140px,1.2fr)_224px_64px] items-center gap-3 px-6 h-9 border-b border-white/[0.08] text-xs font-medium text-[#a7a7a7] uppercase tracking-wider shrink-0">
    <button onclick={() => toggleSort("position")} class="text-center hover:text-white cursor-pointer">#</button>
    <button onclick={() => toggleSort("title")} class="flex items-center gap-1 text-left hover:text-white cursor-pointer">
      Title
      {#if sortBy === "title"}
        {#if sortDir === "asc"}<ArrowUp class="w-3 h-3" />{:else}<ArrowDown class="w-3 h-3" />{/if}
      {/if}
    </button>
    <button onclick={() => toggleSort("album")} class="flex items-center gap-1 text-left hover:text-white cursor-pointer">
      Album
      {#if sortBy === "album"}
        {#if sortDir === "asc"}<ArrowUp class="w-3 h-3" />{:else}<ArrowDown class="w-3 h-3" />{/if}
      {/if}
    </button>
    <div></div>
    <button onclick={() => toggleSort("duration")} class="flex items-center justify-end gap-1 hover:text-white cursor-pointer">
      <Clock class="w-3.5 h-3.5" />
    </button>
  </div>

  <!-- SQLite-Windowed Virtual Scroll Area (handles 10,000+ rows at 60fps) -->
  <div bind:this={containerEl} onscroll={onScroll} class="flex-1 overflow-y-auto px-3 py-1">
    {#if totalCount === 0 && !loading}
      <div class="text-sm text-[#727272] text-center py-16">
        No tracks here yet. Sync Spotify or import a playlist to get started.
      </div>
    {:else}
      <div class="relative w-full" style="height: {totalCount * ROW_H}px;">
        <div
          class="absolute left-0 right-0"
          style="transform: translateY({windowOffset * ROW_H}px);"
        >
          {#each rows as t, idx (t.uri + ":" + (windowOffset + idx))}
            <div
              role="row"
              tabindex="0"
              ondblclick={() => playFromRow(windowOffset + idx, t)}
              onmouseenter={() => scheduleHoverPreResolve(t.uri)}
              onmouseleave={cancelHoverPreResolve}
              onkeydown={(e) => {
                if (e.key === "Enter") playFromRow(windowOffset + idx, t);
              }}
              class="group flex md:grid md:grid-cols-[44px_minmax(220px,2fr)_minmax(140px,1.2fr)_224px_64px] items-center gap-3 px-4 md:px-3 rounded-md hover:bg-white/[0.08] transition-colors"
              style="height: {ROW_H}px;"
            >
              <!-- Desktop index / play -->
              <button
                onclick={() => playFromRow(windowOffset + idx, t)}
                class="hidden md:flex items-center justify-center text-sm text-[#a7a7a7] cursor-pointer"
              >
                {#if pendingPlayUri === t.uri || (player.snapshot.currentTrack?.uri === t.uri && player.snapshot.status === "buffering")}
                  <span class="w-3.5 h-3.5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full animate-spin"></span>
                {:else}
                  <span class="group-hover:hidden {player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954] font-semibold' : ''}">
                    {windowOffset + idx + 1}
                  </span>
                  <Play class="w-4 h-4 fill-white text-white hidden group-hover:block" />
                {/if}
              </button>

              <button
                onclick={() => playFromRow(windowOffset + idx, t)}
                class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
              >
                <CachedImage src={t.artworkUrl} alt={t.title} rounded="rounded-[4px]" className="w-12 h-12 md:w-10 md:h-10 shrink-0" />
                <div class="min-w-0 flex-1">
                  <div class="text-[15px] md:text-sm font-medium truncate flex items-center gap-1.5 {player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">
                    <span class="truncate">{t.title}</span>
                    {#if t.explicit}
                      <span class="text-[9px] font-bold px-1 rounded bg-white/20 text-black leading-tight shrink-0">E</span>
                    {/if}
                    {#if t.isPinnedAudio}
                      <Pin class="w-3 h-3 text-[#1db954] shrink-0" />
                    {/if}
                  </div>
                  <div class="text-[13px] md:text-xs text-[#b3b3b3] md:text-[#a7a7a7] truncate">{t.artistsDisplay}</div>
                </div>
              </button>

              <!-- Mobile single ⋮ menu button -->
              <button
                onclick={() => (ui.actionSheetTrack = t)}
                class="flex md:hidden w-10 h-10 -mr-2 items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer"
                aria-label="More options"
              >
                <MoreVertical class="w-5 h-5" />
              </button>

              <div class="hidden md:block text-xs text-[#a7a7a7] truncate">{t.albumName}</div>

              <div class="hidden md:flex items-center justify-end gap-1 opacity-0 group-hover:opacity-100 transition-opacity">
                <button
                  onclick={() => toggleLike(t.uri)}
                  class="p-1 text-[#b3b3b3] hover:text-white cursor-pointer"
                  title={library.likedUris.has(t.uri) ? "Unlike" : "Like"}
                >
                  <Heart class="w-4 h-4 {library.likedUris.has(t.uri) ? 'text-[#1db954] fill-[#1db954]' : ''}" />
                </button>
                <button
                  onclick={() => {
                    sendCmd({ type: "enqueueNext", trackUri: t.uri });
                    pushToast(`Playing "${t.title}" next`);
                  }}
                  class="p-1 text-[#b3b3b3] hover:text-white cursor-pointer"
                  title="Play next"
                >
                  <ListPlus class="w-4 h-4" />
                </button>
                <button
                  onclick={() => {
                    sendCmd({ type: "enqueueEnd", trackUri: t.uri });
                    pushToast(`Added "${t.title}" to end of queue`);
                  }}
                  class="p-1 text-[#b3b3b3] hover:text-white cursor-pointer"
                  title="Add to end of queue"
                >
                  <ListEnd class="w-4 h-4" />
                </button>
                <button
                  onclick={async () => {
                    try {
                      const n = await api.startRadio(t.uri, true);
                      pushToast(`Started radio (${n} tracks queued)`);
                    } catch (e: any) {
                      pushToast(e?.message ?? "Radio failed", "error");
                    }
                  }}
                  class="p-1 text-[#b3b3b3] hover:text-[#1db954] cursor-pointer"
                  title="Start Radio / Up Next"
                >
                  <Radio class="w-4 h-4" />
                </button>
                <button
                  onclick={async () => {
                    try {
                      await api.downloadTrack(t.uri);
                      pushToast(`Pinned "${t.title}" offline`);
                      fetchWindow(windowOffset);
                    } catch (e: any) {
                      pushToast(e?.message ?? "Download failed", "error");
                    }
                  }}
                  class="p-1 {t.isPinnedAudio ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-[#1db954]'} cursor-pointer"
                  title={t.isPinnedAudio ? "Downloaded offline" : "Download offline"}
                >
                  <Download class="w-4 h-4" />
                </button>
                <button
                  onclick={() => (ui.fixMatchTrack = t)}
                  class="p-1 text-[#b3b3b3] hover:text-[#1db954] cursor-pointer"
                  title="Rematch / Pick alternate audio source"
                >
                  <Wand2 class="w-4 h-4" />
                </button>
                <button
                  onclick={async () => {
                    try {
                      await api.banItem("track", t.uri, `${t.title} — ${t.artistsDisplay}`);
                      pushToast(`Banned "${t.title}" (Universal Trashbin)`);
                    } catch (e: any) {
                      pushToast(e?.message ?? "Failed to ban track", "error");
                    }
                  }}
                  class="p-1 text-[#b3b3b3] hover:text-red-400 cursor-pointer"
                  title="Ban track globally (Trashbin)"
                >
                  <Ban class="w-3.5 h-3.5" />
                </button>
              </div>

              <div class="hidden md:block text-xs font-mono text-[#a7a7a7] text-right tabular-nums">
                {formatDuration(t.durationMs)}
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</div>
