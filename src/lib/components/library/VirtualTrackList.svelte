<script lang="ts">
  import { ArrowDown, ArrowUp, Clock, Heart, MoreVertical, Play, Search } from "lucide-svelte";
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
    mobileFilterOpen = false,
    scrollParentEl = null,
  }: {
    scope: TrackScope;
    contextUri: string;
    refreshKey?: number;
    mobileFilterOpen?: boolean;
    scrollParentEl?: HTMLElement | null;
  } = $props();

  const ROW_H = 56;
  const WINDOW_SIZE = 80;

  let containerEl = $state<HTMLDivElement | null>(null);
  let filter = $state("");
  let pendingPlayUri = $state<string | null>(null);
  const PREFETCH_COOLDOWN_MS = 10_000;
  let hoverTimer: ReturnType<typeof setTimeout> | null = null;
  let preResolving = false;
  let lastPrefetchedUri = "";
  let lastPrefetchedAt = 0;

  function triggerInstantPrefetch(uri: string) {
    cancelHoverPreResolve();
    if (uri.startsWith("local://") || preResolving) return;
    const now = Date.now();
    if (uri === lastPrefetchedUri && now - lastPrefetchedAt < PREFETCH_COOLDOWN_MS) return;
    preResolving = true;
    lastPrefetchedUri = uri;
    lastPrefetchedAt = now;
    api.preResolveTrack(uri).catch(() => {}).finally(() => {
      preResolving = false;
    });
  }

  function scheduleHoverPreResolve(uri: string) {
    cancelHoverPreResolve();
    if (uri.startsWith("local://") || preResolving) return;
    hoverTimer = setTimeout(() => triggerInstantPrefetch(uri), 80);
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
  let fetchSeq = 0;

  async function fetchWindow(offset: number) {
    const seq = ++fetchSeq;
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
      if (seq !== fetchSeq) return;
      totalCount = page.totalCount;
      windowOffset = page.offset;
      rows = page.items;
    } catch (e: any) {
      if (seq === fetchSeq) pushToast(e?.message ?? "Failed to load tracks", "error");
    } finally {
      if (seq === fetchSeq) loading = false;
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
    return () => {
      if (debounceTimer) clearTimeout(debounceTimer);
      if (hoverTimer) clearTimeout(hoverTimer);
    };
  });

  function onFilterInput() {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => fetchWindow(0), 140);
  }

  let rafId = 0;
  function updateWindowFromScroll() {
    const outer = scrollParentEl;
    let relScroll = 0;
    if (outer && containerEl && getComputedStyle(containerEl).overflowY !== "auto") {
      const parentRect = outer.getBoundingClientRect();
      const listRect = containerEl.getBoundingClientRect();
      const listTopInScroll = listRect.top - parentRect.top + outer.scrollTop;
      relScroll = Math.max(0, outer.scrollTop - listTopInScroll);
    } else if (containerEl) {
      relScroll = containerEl.scrollTop;
    } else {
      return;
    }
    const firstVis = Math.floor(relScroll / ROW_H);
    const maxOffset = Math.max(0, totalCount - WINDOW_SIZE);
    const targetOffset = Math.min(maxOffset, Math.max(0, firstVis - 18));
    if (Math.abs(targetOffset - windowOffset) >= 18 || (targetOffset === maxOffset && windowOffset !== maxOffset) || (targetOffset === 0 && windowOffset !== 0)) {
      fetchWindow(targetOffset);
    }
  }

  function onScroll() {
    if (rafId) return;
    rafId = requestAnimationFrame(() => {
      rafId = 0;
      updateWindowFromScroll();
    });
  }

  $effect(() => {
    const outer = scrollParentEl;
    if (!outer) return;
    outer.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      outer.removeEventListener("scroll", onScroll);
      if (rafId) { cancelAnimationFrame(rafId); rafId = 0; }
    };
  });

  function toggleSort(col: SortField) {
    if (sortBy === col) {
      sortDir = sortDir === "asc" ? "desc" : "asc";
    } else {
      sortBy = col;
      sortDir = col === "addedAt" ? "desc" : "asc";
    }
  }

  async function playFromRow(globalIdx: number, track: Track) {
    const reqUri = track.uri;
    const reqCtx = contextUri;
    const fallbackUris = rows.map((r) => r.uri);
    const localIdx = Math.max(0, globalIdx - windowOffset);
    pendingPlayUri = reqUri;
    try {
      if (scope.kind === "playlist") {
        const uris = await api.getPlaylistTrackUris(scope.uri);
        if (uris.length > 0 && sortBy === "position" && !filter.trim()) {
          await sendCmd({
            type: "playContext",
            contextUri: reqCtx,
            trackUris: uris,
            startIndex: globalIdx,
          });
          return;
        }
      }
      await sendCmd({
        type: "playContext",
        contextUri: reqCtx,
        trackUris: fallbackUris,
        startIndex: localIdx,
      });
    } catch {
      await sendCmd({ type: "playTrack", trackUri: reqUri });
    } finally {
      setTimeout(() => {
        if (pendingPlayUri === reqUri) pendingPlayUri = null;
      }, 600);
    }
  }
</script>

<div class="flex flex-col flex-1 min-h-0">
  <!-- Inline Filter Toolbar (always shown on desktop; toggled via Filter pill on mobile) -->
  <div class="{mobileFilterOpen ? 'flex' : 'hidden md:flex'} items-center justify-between gap-3 px-4 md:px-6 pb-3">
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
  <div class="hidden md:grid grid-cols-[44px_minmax(220px,2fr)_minmax(140px,1.2fr)_116px] items-center gap-3 px-6 h-9 border-b border-white/[0.08] text-xs font-medium text-[#a7a7a7] uppercase tracking-wider shrink-0">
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
    <button onclick={() => toggleSort("duration")} class="flex items-center justify-end gap-1 hover:text-white cursor-pointer pr-7">
      <Clock class="w-3.5 h-3.5" />
    </button>
  </div>

  <!-- SQLite-Windowed Virtual Scroll Area (handles 10,000+ rows at 60fps) -->
  <div bind:this={containerEl} onscroll={onScroll} class="md:flex-1 md:overflow-y-auto px-3 py-1">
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
              oncontextmenu={(e) => { e.preventDefault(); ui.actionSheetTrack = t; }}
              onpointerdown={() => triggerInstantPrefetch(t.uri)}
              onmouseenter={() => scheduleHoverPreResolve(t.uri)}
              onmouseleave={cancelHoverPreResolve}
              onkeydown={(e) => {
                if (e.key === "Enter") playFromRow(windowOffset + idx, t);
              }}
              class="row-contain group flex md:grid md:grid-cols-[44px_minmax(220px,2fr)_minmax(140px,1.2fr)_116px] items-center gap-3 px-4 md:px-3 rounded-[8px] hover:bg-white/[0.06] active:scale-[0.988] transition-[background-color,transform] duration-100"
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
                    {#if player.snapshot.currentTrack?.uri === t.uri}
                      <span class="eq-bars {player.snapshot.status === 'playing' ? '' : 'paused'}" aria-hidden="true"><span></span><span></span><span></span></span>
                    {/if}
                    <span class="truncate">{t.title}</span>
                    {#if t.explicit}
                      <span class="text-[9px] font-bold px-1 rounded bg-white/20 text-black leading-tight shrink-0">E</span>
                    {/if}
                  </div>
                  <div class="text-[13px] md:text-xs text-[#b3b3b3] md:text-[#a7a7a7] truncate flex items-center gap-1.5">
                    {#if library.downloadingUris.has(t.uri)}
                      <span class="w-3.5 h-3.5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full animate-spin shrink-0"></span>
                    {:else if t.isPinnedAudio || library.downloadedUris.has(t.uri)}
                      <span class="w-3.5 h-3.5 rounded-full bg-[#1db954] text-black flex items-center justify-center shrink-0">
                        <ArrowDown class="w-2.5 h-2.5 stroke-[3]" />
                      </span>
                    {/if}
                    <span class="truncate">{t.artistsDisplay}</span>
                  </div>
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

              <div class="hidden md:flex items-center justify-end gap-2">
                <button
                  onclick={() => toggleLike(t.uri)}
                  class="p-1 text-[#b3b3b3] hover:text-white cursor-pointer {library.likedUris.has(t.uri) ? 'opacity-100' : 'opacity-0 group-hover:opacity-100'}"
                  title={library.likedUris.has(t.uri) ? "Unlike" : "Like"}
                >
                  <Heart class="w-4 h-4 {library.likedUris.has(t.uri) ? 'text-[#1db954] fill-[#1db954]' : ''}" />
                </button>
                <span class="text-xs font-mono text-[#a7a7a7] w-10 text-right tabular-nums">
                  {formatDuration(t.durationMs)}
                </span>
                <button
                  onclick={() => (ui.actionSheetTrack = t)}
                  class="p-1 text-[#b3b3b3] hover:text-white opacity-0 group-hover:opacity-100 cursor-pointer"
                  title="More options"
                  aria-label="More options"
                >
                  <MoreVertical class="w-4 h-4" />
                </button>
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</div>
