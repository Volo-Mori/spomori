<script lang="ts">
  import {
    ArrowDown,
    ArrowLeft,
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

  let scope = $derived<TrackScope>(fixedScope ?? { kind: "playlist", uri: uri ?? "" });
  let contextUri = $derived(uri ?? fixedScope?.kind ?? "library");
  let title = $derived(fixedTitle ?? summary?.name ?? "Playlist");
  let accent = $derived(fixedScope?.kind === "liked" ? "#4B39A8" : (summary?.accentHex ?? "#1e3a5f"));
  let dlProg = $derived(uri ? library.playlistDownloads[uri] : undefined);
  let isDlAll = $derived(Boolean(dlProg?.active || (uri && library.savingPlaylists.has(uri))));
  let dlPct = $derived(dlProg && dlProg.total > 0 ? Math.min(100, Math.round((dlProg.completed / dlProg.total) * 100)) : 0);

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
      void loadRecs(false);
    } else {
      summary = null;
    }
    void loadAllTracks(reqScope, "");
  });

  let filterTimer: ReturnType<typeof setTimeout> | null = null;
  function onFilterInput() {
    if (filterTimer) clearTimeout(filterTimer);
    filterTimer = setTimeout(() => void loadAllTracks(scope, filter), 140);
  }

  async function playFrom(idx: number) {
    if (tracks.length === 0) return;
    await sendCmd({
      type: "playContext",
      contextUri,
      trackUris: tracks.map((t) => t.uri),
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
  <div
    class="h-full overflow-y-auto overflow-x-hidden"
    onscroll={(e) => (scrolled = (e.currentTarget as HTMLElement).scrollTop > 160)}
    style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"
  >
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
        <div class="w-9 h-9 shrink-0"></div>
      </div>

      <h1 class="text-[26px] font-bold tracking-[-0.02em] mt-3 truncate">{title}</h1>
      <div class="text-[13px] text-[#d4d4d4] tabular-nums mt-0.5">{totalCount} songs</div>

      <div class="flex items-center justify-between mt-3">
        <div class="flex items-center gap-2">
          <button
            onclick={() => (filterOpen = !filterOpen)}
            class="h-8 px-3 rounded-full text-xs font-semibold flex items-center gap-1.5 cursor-pointer {filterOpen ? 'bg-[#1db954] text-black' : 'bg-[#2a2a2a] text-white'}"
          >
            <Search class="w-3.5 h-3.5" /> Filter
          </button>
          {#if uri && !fixedScope}
            <button
              onclick={() => void downloadAll()}
              class="h-8 px-3 rounded-full text-xs font-semibold flex items-center gap-1.5 cursor-pointer {isDlAll ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2a2a2a] text-white'}"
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
        {#each tracks as t, idx (t.uri + ":" + idx)}
          <SwipeTrackRow trackUri={t.uri} trackTitle={t.title}>
            <div class="h-[60px] flex items-center gap-3">
              <button onclick={() => void playFrom(idx)} class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer active:scale-[0.99] transition-transform">
                <SafeArt src={t.artworkUrl} videoId={t.matchedVideoId} alt={t.title} className="w-[48px] h-[48px]" />
                <div class="min-w-0 flex-1">
                  <div class="text-[15px] font-medium truncate flex items-center gap-1.5 {player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">
                    {#if player.snapshot.currentTrack?.uri === t.uri}
                      <span class="eq-bars {player.snapshot.status === 'playing' ? '' : 'paused'}" aria-hidden="true"><span></span><span></span><span></span></span>
                    {/if}
                    <span class="truncate">{t.title}</span>
                  </div>
                  <div class="text-[13px] text-[#b3b3b3] truncate flex items-center gap-1.5 mt-0.5">
                    {#if library.downloadingUris.has(t.uri)}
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
              <button onclick={() => (ui.actionSheetTrack = t)} class="w-10 h-10 -mr-2 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More">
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
</div>
