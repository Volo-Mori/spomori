<script lang="ts">
  import { Heart, MoreVertical, Play, Search, User, Wand2 } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, toggleLike } from "../stores/library.svelte";
  import { sendCmd } from "../stores/player.svelte";
  import { navigate } from "../stores/router.svelte";
  import { pushToast, ui } from "../stores/ui.svelte";
  import { formatDuration, type SearchResults } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
  import ShelfRow from "../components/library/ShelfRow.svelte";

  let { initialQuery = "" }: { initialQuery?: string } = $props();

  let query = $state("");
  let tab = $state<"all" | "tracks" | "albums" | "artists" | "playlists">("all");
  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let timer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    if (initialQuery && initialQuery !== query) {
      query = initialQuery;
      runSearch(initialQuery);
    }
  });

  async function runSearch(q: string) {
    if (!q.trim()) {
      results = null;
      return;
    }
    loading = true;
    try {
      results = await api.searchCatalog(q.trim(), 20);
    } catch (e: any) {
      results = null;
      pushToast(e?.message ?? "Search failed", "warn");
    } finally {
      loading = false;
    }
  }

  function onInput() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => runSearch(query), 220);
  }
</script>

<div class="p-4 md:p-6 pb-32 md:pb-6 overflow-y-auto overflow-x-hidden h-full">
  <div class="flex md:hidden items-center gap-2.5 mb-3">
    <button onclick={() => navigate({ view: "settings" })} class="w-8 h-8 rounded-full bg-[#1db954] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer" aria-label="Settings">
      {#if library.auth.avatarUrl}
        <img src={library.auth.avatarUrl} alt="" class="w-full h-full object-cover" />
      {:else if library.auth.userName?.trim()}
        {library.auth.userName.trim()[0].toUpperCase()}
      {:else}
        <User class="w-4 h-4" />
      {/if}
    </button>
    <h1 class="text-2xl font-extrabold text-white tracking-tight">Search</h1>
  </div>
  <div class="sticky top-0 z-10 flex items-center gap-3 mb-5 pb-1 bg-[#121212]">
    <div class="relative flex-1 max-w-lg">
      <Search class="w-4 h-4 text-[#121212] md:text-[#a7a7a7] absolute left-4 top-1/2 -translate-y-1/2" />
      <input
        bind:value={query}
        oninput={onInput}
        placeholder="What do you want to listen to?"
        class="w-full h-11 pl-11 pr-9 rounded-md md:rounded-full bg-white md:bg-[#242424] text-sm font-medium md:font-normal text-black md:text-white placeholder:text-[#535353] md:placeholder:text-[#8c8c8c] outline-none focus:ring-2 focus:ring-white/30"
      />
      {#if query}
        <button
          onclick={() => { query = ""; results = null; }}
          class="absolute right-3 top-1/2 -translate-y-1/2 text-black/60 md:text-white/60 text-sm font-bold cursor-pointer"
          aria-label="Clear search"
        >
          ×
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
    <div class="flex gap-2 mb-6">
      {#each [
        { id: "all", label: "All" },
        { id: "tracks", label: "Songs" },
        { id: "albums", label: "Albums" },
        { id: "artists", label: "Artists" },
        { id: "playlists", label: "Playlists" },
      ] as t}
        <button
          onclick={() => (tab = t.id as typeof tab)}
          class="px-3.5 py-1.5 rounded-full text-xs font-semibold cursor-pointer
            {tab === t.id ? 'bg-white text-black' : 'bg-[#242424] text-[#e0e0e0] hover:bg-[#303030]'}"
        >
          {t.label}
        </button>
      {/each}
    </div>

    {#if (tab === "all" || tab === "tracks") && results.tracks.length > 0}
      <section class="mb-8">
        <h2 class="text-xl font-bold text-white mb-3">Songs</h2>
        <div class="space-y-0.5">
          {#each tab === "all" ? results.tracks.slice(0, 6) : results.tracks as t, idx (t.uri)}
            <div
              role="row"
              tabindex="0"
              ondblclick={() =>
                sendCmd({
                  type: "playContext",
                  contextUri: `search:${query}`,
                  trackUris: results!.tracks.map((x) => x.uri),
                  startIndex: idx,
                })}
              class="group flex items-center gap-3 px-3 py-2 rounded-md hover:bg-white/[0.08]"
            >
              <button
                onclick={() => sendCmd({ type: "playTrack", trackUri: t.uri })}
                class="relative w-12 h-12 md:w-10 md:h-10 shrink-0 cursor-pointer"
              >
                <CachedImage src={t.artworkUrl} alt={t.title} rounded="rounded-[4px]" className="w-12 h-12 md:w-10 md:h-10" />
                <div class="hidden md:flex absolute inset-0 bg-black/50 opacity-0 group-hover:opacity-100 rounded-md items-center justify-center">
                  <Play class="w-4 h-4 fill-white text-white" />
                </div>
              </button>
              <button
                onclick={() => sendCmd({ type: "playTrack", trackUri: t.uri })}
                class="min-w-0 flex-1 text-left cursor-pointer"
              >
                <div class="text-[15px] md:text-sm font-medium text-white truncate">{t.title}</div>
                <div class="text-[13px] md:text-xs text-[#b3b3b3] md:text-[#a7a7a7] truncate">{t.artistsDisplay}</div>
              </button>
              <button onclick={() => (ui.actionSheetTrack = t)} class="flex md:hidden w-10 h-10 items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More options">
                <MoreVertical class="w-5 h-5" />
              </button>
              <button onclick={() => toggleLike(t.uri)} class="hidden md:block p-1.5 text-[#b3b3b3] hover:text-white cursor-pointer">
                <Heart class="w-4 h-4 {library.likedUris.has(t.uri) ? 'text-[#1db954] fill-[#1db954]' : ''}" />
              </button>
              <button
                onclick={() => (ui.fixMatchTrack = t)}
                class="hidden md:block p-1.5 text-[#b3b3b3] hover:text-[#1db954] opacity-0 group-hover:opacity-100 cursor-pointer"
                title="Fix audio match"
              >
                <Wand2 class="w-4 h-4" />
              </button>
              <span class="hidden md:inline text-xs font-mono text-[#a7a7a7] w-11 text-right tabular-nums">
                {formatDuration(t.durationMs)}
              </span>
            </div>
          {/each}
        </div>
      </section>
    {/if}

    {#if (tab === "all" || tab === "albums") && results.albums.length > 0}
      <ShelfRow title="Albums" items={results.albums} />
    {/if}
    {#if (tab === "all" || tab === "artists") && results.artists.length > 0}
      <ShelfRow title="Artists" items={results.artists} />
    {/if}
    {#if (tab === "all" || tab === "playlists") && results.playlists.length > 0}
      <ShelfRow title="Playlists" items={results.playlists} />
    {/if}
  {:else if loading}
    <div class="text-sm text-[#a7a7a7] py-12 text-center">Searching…</div>
  {:else}
    <h2 class="text-base font-bold text-white mb-3">Browse all</h2>
    <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-3 pb-4">
      {#each [
        { name: "Pop", color: "#e13300" },
        { name: "Hip-Hop", color: "#dc148c" },
        { name: "Phonk", color: "#477d95" },
        { name: "Indie", color: "#e91429" },
        { name: "Electronic", color: "#1e3264" },
        { name: "Lo-Fi", color: "#8d67ab" },
        { name: "Workout", color: "#148a08" },
        { name: "Bollywood", color: "#bc5900" },
      ] as genre}
        <button
          onclick={() => { query = genre.name; runSearch(genre.name); }}
          class="h-[88px] rounded-lg p-3.5 text-left font-bold text-white text-[15px] relative overflow-hidden active:scale-95 transition-transform cursor-pointer"
          style="background-color: {genre.color};"
        >
          <span class="relative z-10">{genre.name}</span>
          <span class="absolute -right-2 -bottom-2 w-14 h-14 rounded-md bg-white/20 rotate-[24deg] shadow-lg"></span>
        </button>
      {/each}
    </div>
  {/if}
</div>
