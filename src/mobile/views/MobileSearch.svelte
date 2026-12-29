<script lang="ts">
  import { Ban, MoreVertical, Search, User, X } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { navigate } from "../../lib/stores/router.svelte";
  import { ui } from "../../lib/stores/ui.svelte";
  import type { SearchResults } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";
  import SwipeTrackRow from "../components/SwipeTrackRow.svelte";

  let { initialQuery = "" }: { initialQuery?: string } = $props();
  let query = $state("");
  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let recents = $state<string[]>([]);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let initial = $derived((library.auth.userName?.trim()?.[0] ?? "").toUpperCase());

  $effect(() => {
    try { recents = JSON.parse(localStorage.getItem("spomori:recent-searches") || "[]"); } catch { recents = []; }
  });

  function pushRecent(q: string) {
    const clean = q.trim();
    if (!clean) return;
    const next = [clean, ...recents.filter((x) => x.toLowerCase() !== clean.toLowerCase())].slice(0, 6);
    recents = next;
    try { localStorage.setItem("spomori:recent-searches", JSON.stringify(next)); } catch {}
  }

  function removeRecent(q: string) {
    recents = recents.filter((x) => x !== q);
    try { localStorage.setItem("spomori:recent-searches", JSON.stringify(recents)); } catch {}
  }

  const CATEGORIES = [
    { name: "Music", color: "#dc148c" },
    { name: "Phonk", color: "#006450" },
    { name: "Hip-Hop", color: "#bc5900" },
    { name: "Pop", color: "#8d67ab" },
    { name: "Indie", color: "#e91429" },
    { name: "Lo-Fi", color: "#477d95" },
    { name: "Bollywood", color: "#e13300" },
    { name: "Workout", color: "#148a08" },
  ];

  $effect(() => {
    if (initialQuery && !query) {
      query = initialQuery;
      void runSearch(initialQuery);
    }
  });

  async function runSearch(q: string) {
    const trimmed = q.trim();
    if (!trimmed) { results = null; return; }
    loading = true;
    try {
      results = await api.searchCatalog(trimmed, 20);
    } catch {
      results = null;
    } finally {
      loading = false;
    }
  }

  function onInput() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => void runSearch(query), 220);
  }
</script>

<div class="h-full overflow-y-auto overflow-x-hidden bg-[#121212] text-white" style="padding-bottom: calc(156px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
  <div class="px-4 pt-3 pb-3 flex items-center gap-3">
    <button
      onclick={() => navigate({ view: "settings" })}
      class="w-8 h-8 rounded-full bg-[#e9148c] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer"
      aria-label="Settings"
    >
      {#if library.auth.avatarUrl}
        <img src={library.auth.avatarUrl} alt="" referrerpolicy="no-referrer" decoding="async" class="w-full h-full object-cover" />
      {:else if initial}{initial}{:else}<User class="w-4 h-4 text-white" />{/if}
    </button>
    <h1 class="text-[24px] font-bold tracking-[-0.02em]">Search</h1>
  </div>

  <!-- Exact 1:1 Spotify white search bar pill -->
  <div class="px-4 mb-5 sticky top-0 z-20 py-1.5 bg-[#121212]">
    <div class="relative flex items-center h-[48px] rounded-[6px] bg-white text-[#121212] px-3 gap-2.5">
      <Search class="w-5 h-5 text-[#121212] shrink-0" />
      <input
        type="text"
        bind:value={query}
        oninput={onInput}
        placeholder="What do you want to listen to?"
        class="min-w-0 flex-1 bg-transparent text-[15px] font-medium text-[#121212] placeholder:text-[#535353] outline-none"
      />
      {#if query}
        <button onclick={() => { query = ""; results = null; }} class="p-1 text-[#535353] cursor-pointer" aria-label="Clear">
          <X class="w-5 h-5" />
        </button>
      {/if}
    </div>
  </div>

  {#if loading}
    <div class="px-4 py-8 text-sm text-[#b3b3b3]">Searching…</div>
  {:else if results}
    {#if results.artists.length > 0}
      <section class="px-4 mb-5">
        <h2 class="text-[17px] font-bold mb-2">Artists</h2>
        {#each results.artists.slice(0, 3) as ar (ar.uri)}
          <button
            onclick={() => navigate({ view: "artist", uri: ar.uri })}
            class="w-full h-[64px] flex items-center gap-3 text-left active:scale-[0.99] transition-transform cursor-pointer"
          >
            <SafeArt src={ar.artworkUrl} alt={ar.title} rounded="rounded-full" className="w-12 h-12" />
            <div class="min-w-0 flex-1">
              <div class="text-[15px] font-semibold truncate">{ar.title}</div>
              <div class="text-[13px] text-[#b3b3b3]">Artist</div>
            </div>
          </button>
        {/each}
      </section>
    {/if}

    {#if results.tracks.length > 0}
      <section class="px-4 mb-5">
        <h2 class="text-[17px] font-bold mb-2">Songs</h2>
        {#each results.tracks as t (t.uri)}
          <SwipeTrackRow trackUri={t.uri} trackTitle={t.title}>
            <div class="h-[60px] flex items-center gap-3 {library.hiddenUris.has(t.uri) ? 'opacity-40' : ''}">
              <button
                onclick={() => { if (library.hiddenUris.has(t.uri)) { ui.actionSheetContext = null; ui.actionSheetTrack = t; return; } pushRecent(query); (document.activeElement as HTMLElement | null)?.blur?.(); void sendCmd({ type: "playTrack", trackUri: t.uri }); }}
                class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
              >
                <SafeArt src={t.artworkUrl} videoId={t.matchedVideoId} alt={t.title} className="w-12 h-12" />
                <div class="min-w-0 flex-1">
                  <div class="text-[15px] font-medium truncate flex items-center gap-1.5 {library.hiddenUris.has(t.uri) ? 'text-[#b3b3b3]' : player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">
                    {#if player.snapshot.currentTrack?.uri === t.uri && !library.hiddenUris.has(t.uri)}
                      <span class="eq-bars {player.snapshot.status === 'playing' ? '' : 'paused'}" aria-hidden="true"><span></span><span></span><span></span></span>
                    {/if}
                    <span class="truncate">{t.title}</span>
                  </div>
                  <div class="text-[13px] text-[#b3b3b3] truncate flex items-center gap-1.5">
                    {#if library.hiddenUris.has(t.uri)}<span class="inline-flex items-center gap-0.5 text-[10px] font-bold text-rose-400 shrink-0"><Ban class="w-3 h-3" /> Hidden</span>{/if}
                    <span class="truncate">{t.artistsDisplay}</span>
                  </div>
                </div>
              </button>
              <button onclick={() => { ui.actionSheetContext = null; ui.actionSheetTrack = t; }} class="w-10 h-10 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More">
                <MoreVertical class="w-5 h-5" />
              </button>
            </div>
          </SwipeTrackRow>
        {/each}
      </section>
    {/if}
  {:else}
    {#if recents.length > 0}
      <div class="px-4 mb-5">
        <h2 class="text-[17px] font-bold mb-2">Recent searches</h2>
        {#each recents as r (r)}
          <div class="h-10 flex items-center justify-between gap-2">
            <button onclick={() => { query = r; void runSearch(r); }} class="text-[14px] text-[#d4d4d4] truncate flex-1 text-left cursor-pointer">{r}</button>
            <button onclick={() => removeRecent(r)} class="w-8 h-8 flex items-center justify-center text-[#b3b3b3] cursor-pointer" aria-label="Remove"><X class="w-4 h-4" /></button>
          </div>
        {/each}
      </div>
    {/if}
    <!-- 1:1 Spotify Browse all 2-col colored cards -->
    <div class="px-4">
      <h2 class="text-[17px] font-bold mb-3">Browse all</h2>
      <div class="grid grid-cols-2 gap-3">
        {#each CATEGORIES as cat}
          <button
            onclick={() => { query = cat.name; void runSearch(cat.name); }}
            class="h-[96px] rounded-[6px] p-3 text-left relative overflow-hidden active:scale-[0.98] transition-transform cursor-pointer"
            style="background-color: {cat.color};"
          >
            <span class="text-[16px] font-bold text-white leading-tight">{cat.name}</span>
            <div class="w-[62px] h-[62px] rounded-[6px] bg-black/25 shadow-lg absolute -right-2 -bottom-2 rotate-[22deg]"></div>
          </button>
        {/each}
      </div>
    </div>
  {/if}
</div>
