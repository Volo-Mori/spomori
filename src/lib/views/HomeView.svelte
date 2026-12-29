<script lang="ts">
  import { Heart, Play, RefreshCw, Search, User } from "lucide-svelte";
  import { api } from "../ipc";
  import { library } from "../stores/library.svelte";
  import { navigate } from "../stores/router.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import type { HomeShelf } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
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

  let quickPlaylists = $derived(library.playlists.slice(0, 7));
  let userInitial = $derived((library.auth.userName?.trim()?.[0] ?? "").toUpperCase());

  const moodChips = [
    { name: "Phonk", color: "#477d95" },
    { name: "Hip-Hop", color: "#dc148c" },
    { name: "Lo-Fi", color: "#8d67ab" },
    { name: "Bollywood", color: "#bc5900" },
    { name: "Pop", color: "#e13300" },
    { name: "Workout", color: "#148a08" },
    { name: "Indie", color: "#e91429" },
  ];
</script>

<div class="py-3 pb-32 md:p-6 overflow-y-auto overflow-x-hidden h-full">
  <!-- Mobile 1:1 Spotify header -->
  <div class="flex md:hidden items-center gap-2 px-4 pb-3">
    <button
      onclick={() => navigate({ view: "settings" })}
      class="w-8 h-8 rounded-full bg-[#1db954] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer"
      aria-label="Profile and Settings"
    >
      {#if library.auth.avatarUrl}
        <img src={library.auth.avatarUrl} alt="" decoding="async" class="w-full h-full object-cover" />
      {:else if userInitial}
        {userInitial}
      {:else}
        <User class="w-4 h-4" />
      {/if}
    </button>
    <div class="no-scrollbar flex gap-2 overflow-x-auto">
      <button onclick={() => navigate({ view: "home" })} class="h-8 px-4 rounded-full bg-[#1db954] text-black text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer">All</button>
      <button onclick={() => navigate({ view: "search" })} class="h-8 px-4 rounded-full bg-[#2a2a2a] text-white text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer">Music</button>
      <button onclick={() => navigate({ view: "liked" })} class="h-8 px-4 rounded-full bg-[#2a2a2a] text-white text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer">Liked</button>
    </div>
  </div>

  <!-- Desktop header -->
  <div class="hidden md:flex items-center justify-between mb-4">
    <h1 class="text-3xl font-extrabold text-white tracking-[-0.03em]">{greeting}</h1>
    <button onclick={load} class="p-2 rounded-full text-[#a7a7a7] hover:text-white hover:bg-white/10 cursor-pointer" title="Refresh Home">
      <RefreshCw class="w-4 h-4 {loading ? 'animate-spin' : ''}" />
    </button>
  </div>

  <!-- Desktop 6-card Spotify Quick-Pick Grid -->
  <div class="hidden md:grid grid-cols-2 lg:grid-cols-3 gap-2.5 mb-7">
    <button
      onclick={() => navigate({ view: "liked" })}
      class="group h-14 bg-white/[0.07] hover:bg-white/[0.15] rounded-[4px] flex items-center gap-3 pr-3 overflow-hidden text-left transition-colors cursor-pointer"
    >
      <div class="w-14 h-14 bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] flex items-center justify-center shrink-0">
        <Heart class="w-5 h-5 text-white fill-white" />
      </div>
      <span class="text-sm font-bold text-white truncate flex-1">Liked Songs</span>
      <span class="w-9 h-9 rounded-full bg-[#1db954] text-black flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity shadow-lg shrink-0">
        <Play class="w-4 h-4 fill-black ml-0.5" />
      </span>
    </button>
    {#each quickPlaylists.slice(0, 5) as pl (pl.uri)}
      <button
        onclick={() => navigate({ view: "playlist", uri: pl.uri })}
        class="group h-14 bg-white/[0.07] hover:bg-white/[0.15] rounded-[4px] flex items-center gap-3 pr-3 overflow-hidden text-left transition-colors cursor-pointer"
      >
        <CachedImage src={pl.artworkUrl} alt={pl.name} rounded="rounded-none" className="w-14 h-14 shrink-0" />
        <span class="text-sm font-bold text-white truncate flex-1">{pl.name}</span>
        <span class="w-9 h-9 rounded-full bg-[#1db954] text-black flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity shadow-lg shrink-0">
          <Play class="w-4 h-4 fill-black ml-0.5" />
        </span>
      </button>
    {/each}
  </div>

  <!-- 2-column 8-card Spotify Quick-Pick Grid (mobile) -->
  <div class="grid grid-cols-2 gap-2 px-4 mb-6 md:hidden">
    <button
      onclick={() => navigate({ view: "liked" })}
      class="h-[54px] rounded-[8px] bg-white/[0.055] border border-white/[0.07] flex items-center gap-2.5 pr-2 overflow-hidden text-left active:scale-[0.97] transition-transform duration-100 cursor-pointer"
    >
      <div class="w-[54px] h-[54px] bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] flex items-center justify-center shrink-0">
        <Heart class="w-5 h-5 text-white fill-white" />
      </div>
      <span class="text-[13px] font-bold text-white leading-tight line-clamp-2">Liked Songs</span>
    </button>

    {#if quickPlaylists.length > 0}
      {#each quickPlaylists as pl (pl.uri)}
        <button
          onclick={() => navigate({ view: "playlist", uri: pl.uri })}
          class="h-[54px] rounded-[8px] bg-white/[0.055] border border-white/[0.07] flex items-center gap-2.5 pr-2 overflow-hidden text-left active:scale-[0.97] transition-transform duration-100 cursor-pointer"
        >
          <CachedImage src={pl.artworkUrl} alt={pl.name} rounded="rounded-none" className="w-[54px] h-[54px] shrink-0" />
          <span class="text-[13px] font-bold text-white leading-tight line-clamp-2">{pl.name}</span>
        </button>
      {/each}
    {:else}
      {#each moodChips.slice(0, 5) as chip}
        <button
          onclick={() => navigate({ view: "search", query: chip.name })}
          class="h-[54px] rounded-[4px] bg-[#282828]/90 flex items-center gap-2.5 pr-2 overflow-hidden text-left active:scale-[0.98] transition-transform cursor-pointer"
        >
          <div class="w-[54px] h-[54px] flex items-center justify-center shrink-0 text-white font-black text-base" style="background-color: {chip.color};">
            {chip.name[0]}
          </div>
          <span class="text-[13px] font-bold text-white leading-tight line-clamp-2">{chip.name} Mix</span>
        </button>
      {/each}
    {/if}
  </div>

  <!-- Compact Spotify Connect Banner (if not authenticated) -->
  {#if !library.auth.authenticated}
    <div class="mx-4 md:mx-0 rounded-xl bg-[#181818] border border-white/[0.06] p-4 md:p-6 mb-6 flex flex-wrap items-center justify-between gap-3">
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
