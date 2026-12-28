<script lang="ts">
  import { Heart, RefreshCw, Search, User } from "lucide-svelte";
  import { api } from "../ipc";
  import { library } from "../stores/library.svelte";
  import { navigate } from "../stores/router.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import type { HomeShelf } from "../types";
  import ShelfRow from "../components/library/ShelfRow.svelte";

  let shelves = $state<HomeShelf[]>([]);
  let loading = $state(true);

  async function load() {
    loading = true;
    try {
      shelves = await api.getHomeShelves();
    } catch (e: any) {
      shelves = [];
      pushToast(e?.message ?? "Failed to load Home feed", "warn");
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    library.auth.authenticated;
    load();
  });

  let greeting = $derived.by(() => {
    const h = new Date().getHours();
    if (h < 12) return "Good morning";
    if (h < 18) return "Good afternoon";
    return "Good evening";
  });

  const moodChips = [
    { name: "Phonk", color: "#477d95" },
    { name: "Hip-Hop", color: "#dc148c" },
    { name: "Lo-Fi", color: "#8d67ab" },
    { name: "Bollywood", color: "#bc5900" },
  ];
</script>

<div class="p-4 md:p-6 overflow-y-auto h-full">
  <!-- Mobile Spotify-style header -->
  <div class="flex md:hidden items-center gap-2.5 mb-4">
    <button
      onclick={() => navigate({ view: "settings" })}
      class="w-8 h-8 rounded-full bg-[#1db954] text-black flex items-center justify-center shrink-0 cursor-pointer"
      aria-label="Profile and Settings"
    >
      <User class="w-4 h-4" />
    </button>
    <div class="flex gap-2 overflow-x-auto">
      <button onclick={() => navigate({ view: "home" })} class="px-3.5 py-1.5 rounded-full bg-[#1db954] text-black text-xs font-semibold shrink-0 cursor-pointer">All</button>
      <button onclick={() => navigate({ view: "search" })} class="px-3.5 py-1.5 rounded-full bg-[#242424] text-white text-xs font-semibold shrink-0 cursor-pointer">Music</button>
      <button onclick={() => navigate({ view: "liked" })} class="px-3.5 py-1.5 rounded-full bg-[#242424] text-white text-xs font-semibold shrink-0 cursor-pointer">Liked</button>
    </div>
  </div>

  <!-- Desktop header -->
  <div class="hidden md:flex items-center justify-between mb-6">
    <h1 class="text-3xl font-extrabold text-white tracking-tight">{greeting}</h1>
    <button onclick={load} class="p-2 rounded-full text-[#a7a7a7] hover:text-white hover:bg-white/10 cursor-pointer" title="Refresh Home">
      <RefreshCw class="w-4 h-4 {loading ? 'animate-spin' : ''}" />
    </button>
  </div>

  <!-- 2-column compact Quick-Pick Grid -->
  <div class="grid grid-cols-2 gap-2 mb-5 md:hidden">
    <button
      onclick={() => navigate({ view: "liked" })}
      class="h-14 rounded-md bg-[#242424] flex items-center gap-2.5 overflow-hidden text-left active:scale-[0.98] transition-transform cursor-pointer"
    >
      <div class="w-14 h-14 bg-gradient-to-br from-[#1db954] to-[#0b3d20] flex items-center justify-center shrink-0">
        <Heart class="w-5 h-5 text-white fill-white" />
      </div>
      <span class="text-xs font-bold text-white pr-2 leading-tight line-clamp-2">Liked Songs</span>
    </button>
    {#each moodChips.slice(0, 3) as chip}
      <button
        onclick={() => navigate({ view: "search", query: chip.name })}
        class="h-14 rounded-md bg-[#242424] flex items-center gap-2.5 overflow-hidden text-left active:scale-[0.98] transition-transform cursor-pointer"
      >
        <div class="w-14 h-14 flex items-center justify-center shrink-0 text-white font-black text-base" style="background-color: {chip.color};">
          {chip.name[0]}
        </div>
        <span class="text-xs font-bold text-white pr-2 leading-tight line-clamp-2">{chip.name} Mix</span>
      </button>
    {/each}
  </div>

  <!-- Compact Spotify Connect Banner (if not authenticated) -->
  {#if !library.auth.authenticated}
    <div class="rounded-xl bg-[#181818] border border-white/[0.06] p-4 md:p-6 mb-5 flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0 flex-1">
        <h2 class="text-sm md:text-lg font-bold text-white">Connect Spotify to sync your library</h2>
        <p class="text-xs text-[#a7a7a7] mt-0.5">Or search and stream instantly via YouTube Music.</p>
      </div>
      <div class="flex gap-2 shrink-0">
        <button onclick={() => navigate({ view: "settings" })} class="h-9 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold cursor-pointer">
          Connect
        </button>
        <button onclick={() => navigate({ view: "search" })} class="h-9 px-4 rounded-full bg-[#2a2a2a] text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer">
          <Search class="w-3.5 h-3.5" /> Search
        </button>
      </div>
    </div>
  {/if}

  {#if shelves.length > 0}
    {#each shelves as shelf (shelf.id)}
      <ShelfRow title={shelf.title} items={shelf.items} />
    {/each}
  {/if}
</div>
