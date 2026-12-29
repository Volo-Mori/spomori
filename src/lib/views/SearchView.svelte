<script lang="ts">
  import { ArrowLeft, MoreVertical, Search, User, X } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, toggleLike } from "../stores/library.svelte";
  import { sendCmd } from "../stores/player.svelte";
  import { navigate } from "../stores/router.svelte";
  import { pushToast, ui } from "../stores/ui.svelte";
  import { formatDuration, type SearchResults, type Track } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
  import ShelfRow from "../components/library/ShelfRow.svelte";

  let { initialQuery = "" }: { initialQuery?: string } = $props();

  const RECENT_KEY = "spomori_recent_searches";
  let query = $state("");
  let active = $state(false);
  let tab = $state<"all" | "tracks" | "albums" | "artists" | "playlists">("all");
  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let recents = $state<Track[]>([]);
  let timer: ReturnType<typeof setTimeout> | null = null;

  try {
    const raw = localStorage.getItem(RECENT_KEY);
    if (raw) recents = JSON.parse(raw);
  } catch {}

  function saveRecent(t: Track) {
    recents = [t, ...recents.filter((x) => x.uri !== t.uri)].slice(0, 12);
    try { localStorage.setItem(RECENT_KEY, JSON.stringify(recents)); } catch {}
  }

  function removeRecent(uri: string) {
    recents = recents.filter((x) => x.uri !== uri);
    try { localStorage.setItem(RECENT_KEY, JSON.stringify(recents)); } catch {}
  }

  function clearRecents() {
    recents = [];
    try { localStorage.removeItem(RECENT_KEY); } catch {}
  }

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

  $effect(() => {
    if (initialQuery && initialQuery !== query) {
      query = initialQuery;
      active = true;
      runSearch(initialQuery);
    }
    return () => {
      cancelHoverPreResolve();
      if (timer) clearTimeout(timer);
    };
  });

  let searchSeq = 0;

  async function runSearch(q: string) {
    const trimmed = q.trim();
    if (!trimmed) {
      searchSeq += 1;
      results = null;
      return;
    }
    const seq = ++searchSeq;
    loading = true;
    try {
      const next = await api.searchCatalog(trimmed, 20);
      if (seq === searchSeq) results = next;
    } catch (e: any) {
      if (seq === searchSeq) {
        results = null;
        pushToast(e?.message ?? "Search failed", "warn");
      }
    } finally {
      if (seq === searchSeq) loading = false;
    }
  }

  function onInput() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => runSearch(query), 220);
  }

  const genres = [
    { name: "Pop", color: "#e13300" },
    { name: "Hip-Hop", color: "#dc148c" },
    { name: "Phonk", color: "#477d95" },
    { name: "Indie", color: "#e91429" },
    { name: "Electronic", color: "#1e3264" },
    { name: "Lo-Fi", color: "#8d67ab" },
    { name: "Workout", color: "#148a08" },
    { name: "Bollywood", color: "#bc5900" },
  ];

  // Use real synced cover artwork for Browse tiles so there are zero flat placeholder squares.
  let tileArt = $derived.by(() => {
    const pool = [
      ...library.playlists.map((p) => p.artworkUrl),
      ...library.savedAlbums.map((a) => a.artworkUrl),
      ...library.followedArtists.map((a) => a.artworkUrl),
    ].filter((u): u is string => Boolean(u));
    return pool;
  });
</script>

<div class="p-4 md:p-6 pb-32 md:pb-6 overflow-y-auto overflow-x-hidden h-full">
  {#if !active && !query}
    <div class="flex md:hidden items-center gap-2.5 mb-3">
      <button onclick={() => navigate({ view: "settings" })} class="w-8 h-8 rounded-full bg-[#1db954] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer" aria-label="Settings">
        {#if library.auth.avatarUrl}
          <img src={library.auth.avatarUrl} alt="" decoding="async" class="w-full h-full object-cover" />
        {:else if library.auth.userName?.trim()}
          {library.auth.userName.trim()[0].toUpperCase()}
        {:else}
          <User class="w-4 h-4" />
        {/if}
      </button>
      <h1 class="text-[24px] font-bold text-white tracking-tight">Search</h1>
    </div>
  {/if}

  <!-- Sticky Search Bar -->
  <div class="sticky top-0 z-10 flex items-center gap-2 mb-5 pb-1 bg-[#121212]">
    {#if active || query}
      <button onclick={() => { active = false; query = ""; results = null; }} class="md:hidden w-9 h-9 -ml-2 flex items-center justify-center text-white shrink-0 cursor-pointer" aria-label="Back">
        <ArrowLeft class="w-5 h-5" />
      </button>
    {/if}
    <div class="relative flex-1 max-w-lg">
      <Search class="w-4 h-4 text-[#121212] md:text-[#a7a7a7] absolute left-4 top-1/2 -translate-y-1/2" />
      <input
        bind:value={query}
        onfocus={() => (active = true)}
        oninput={onInput}
        placeholder="What do you want to listen to?"
        class="w-full h-12 md:h-11 pl-11 pr-9 rounded-[6px] md:rounded-full bg-white md:bg-[#242424] text-[15px] md:text-sm font-medium md:font-normal text-[#121212] md:text-white placeholder:text-[#535353] md:placeholder:text-[#8c8c8c] outline-none"
      />
      {#if query}
        <button onclick={() => { query = ""; results = null; }} class="absolute right-3 top-1/2 -translate-y-1/2 text-black/60 md:text-white/60 cursor-pointer" aria-label="Clear search">
          <X class="w-4 h-4" />
        </button>
      {/if}
    </div>
    {#if results}
      <span class="hidden sm:inline text-[11px] uppercase tracking-wider px-2.5 py-1 rounded-full bg-white/[0.08] text-[#b3b3b3]">
        {results.source}
      </span>
    {/if}
  </div>

  {#if results}
    <div class="no-scrollbar flex gap-2 mb-5 overflow-x-auto">
      {#each [["all", "All"], ["tracks", "Songs"], ["albums", "Albums"], ["artists", "Artists"], ["playlists", "Playlists"]] as [id, label]}
        <button
          onclick={() => (tab = id as typeof tab)}
          class="px-3.5 py-1.5 rounded-full text-xs font-semibold whitespace-nowrap shrink-0 cursor-pointer {tab === id ? 'bg-[#1db954] md:bg-white text-black' : 'bg-[#2a2a2a] text-white'}"
        >
          {label}
        </button>
      {/each}
    </div>

    {#if (tab === "all" || tab === "tracks") && results.tracks.length > 0}
      <section class="mb-7">
        <h2 class="text-lg font-bold text-white mb-2">Songs</h2>
        <div class="space-y-0.5">
          {#each tab === "all" ? results.tracks.slice(0, 6) : results.tracks as t, idx (t.uri)}
            <div role="row" tabindex="0" class="group flex items-center gap-3 py-2 md:px-3 rounded-md hover:bg-white/[0.08]">
              <button
                onpointerdown={() => triggerInstantPrefetch(t.uri)}
                onmouseenter={() => scheduleHoverPreResolve(t.uri)}
                onmouseleave={cancelHoverPreResolve}
                onclick={() => { saveRecent(t); sendCmd({ type: "playContext", contextUri: `search:${query}`, trackUris: results!.tracks.map((x) => x.uri), startIndex: idx }); }}
                class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
              >
                <CachedImage src={t.artworkUrl} alt={t.title} rounded="rounded-[4px]" className="w-12 h-12 md:w-10 md:h-10 shrink-0" />
                <div class="min-w-0 flex-1">
                  <div class="text-[15px] md:text-sm font-medium text-white truncate">{t.title}</div>
                  <div class="text-[13px] md:text-xs text-[#b3b3b3] truncate">{t.artistsDisplay}</div>
                </div>
              </button>
              <button onclick={() => (ui.actionSheetTrack = t)} class="w-10 h-10 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More options">
                <MoreVertical class="w-5 h-5" />
              </button>
              <button onclick={() => toggleLike(t.uri)} class="hidden md:block text-xs text-[#b3b3b3] hover:text-white cursor-pointer tabular-nums w-11 text-right">
                {formatDuration(t.durationMs)}
              </button>
            </div>
          {/each}
        </div>
      </section>
    {/if}

    {#if (tab === "all" || tab === "albums") && results.albums.length > 0}<ShelfRow title="Albums" items={results.albums} />{/if}
    {#if (tab === "all" || tab === "artists") && results.artists.length > 0}<ShelfRow title="Artists" items={results.artists} />{/if}
    {#if (tab === "all" || tab === "playlists") && results.playlists.length > 0}<ShelfRow title="Playlists" items={results.playlists} />{/if}
  {:else if loading}
    <div class="text-sm text-[#a7a7a7] py-12 text-center">Searching…</div>
  {:else if active && recents.length > 0}
    <div class="space-y-1">
      <div class="text-sm font-bold text-white mb-2">Recent searches</div>
      {#each recents as r (r.uri)}
        <div class="flex items-center gap-3 py-1.5">
          <button
            onpointerdown={() => triggerInstantPrefetch(r.uri)}
            onmouseenter={() => scheduleHoverPreResolve(r.uri)}
            onmouseleave={cancelHoverPreResolve}
            onclick={() => sendCmd({ type: "playTrack", trackUri: r.uri })}
            class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
          >
            <CachedImage src={r.artworkUrl} alt={r.title} rounded="rounded-[4px]" className="w-12 h-12 shrink-0" />
            <div class="min-w-0">
              <div class="text-[15px] font-medium text-white truncate">{r.title}</div>
              <div class="text-[13px] text-[#b3b3b3] truncate">Song · {r.artistsDisplay}</div>
            </div>
          </button>
          <button onclick={() => removeRecent(r.uri)} class="w-9 h-9 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="Remove">
            <X class="w-4 h-4" />
          </button>
        </div>
      {/each}
      <div class="pt-3 flex justify-center">
        <button onclick={clearRecents} class="h-8 px-4 rounded-full border border-white/25 text-xs font-semibold text-white cursor-pointer">Clear recent searches</button>
      </div>
    </div>
  {:else}
    <h2 class="text-base font-bold text-white mb-3">Start browsing</h2>
    <div class="grid grid-cols-2 gap-3 mb-6">
      {#each genres.slice(0, 4) as genre, i}
        <button
          onclick={() => { query = genre.name; active = true; runSearch(genre.name); }}
          class="h-[68px] rounded-lg p-3 text-left font-bold text-white text-[14px] relative overflow-hidden active:scale-95 transition-transform cursor-pointer"
          style="background-color: {genre.color};"
        >
          <span class="relative z-10 block max-w-[62%] leading-tight">{genre.name}</span>
          {#if tileArt[i % Math.max(tileArt.length, 1)]}
            <img src={tileArt[i % tileArt.length]} alt="" loading="lazy" decoding="async" class="w-14 h-14 object-cover rounded-[4px] absolute -right-2 -bottom-2 rotate-[25deg] shadow-[0_4px_12px_rgba(0,0,0,0.45)]" />
          {/if}
        </button>
      {/each}
    </div>

    <h2 class="text-base font-bold text-white mb-3">Browse all</h2>
    <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-3 pb-4">
      {#each genres as genre, i}
        <button
          onclick={() => { query = genre.name; active = true; runSearch(genre.name); }}
          class="h-[96px] rounded-lg p-3.5 text-left font-bold text-white text-[15px] relative overflow-hidden active:scale-95 transition-transform cursor-pointer"
          style="background-color: {genre.color};"
        >
          <span class="relative z-10 block max-w-[62%] leading-tight">{genre.name}</span>
          {#if tileArt[(i + 2) % Math.max(tileArt.length, 1)]}
            <img src={tileArt[(i + 2) % tileArt.length]} alt="" loading="lazy" decoding="async" class="w-[68px] h-[68px] object-cover rounded-[4px] absolute -right-3 -bottom-2 rotate-[25deg] shadow-[0_4px_12px_rgba(0,0,0,0.45)]" />
          {/if}
        </button>
      {/each}
    </div>
  {/if}
</div>
