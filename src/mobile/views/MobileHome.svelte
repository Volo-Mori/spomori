<script lang="ts">
  import { Clock, Heart, User } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, refreshLibrary } from "../../lib/stores/library.svelte";
  import { navigate } from "../../lib/stores/router.svelte";
  import { sendCmd } from "../../lib/stores/player.svelte";
  import type { HomeShelf, ShelfItem } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let shelves = $state<HomeShelf[]>([]);
  let quickPlaylists = $derived(library.playlists.slice(0, 7));
  let initial = $derived((library.auth.userName?.trim()?.[0] ?? "").toUpperCase());
  let pullY = $state(0);
  let refreshing = $state(false);
  let startY = 0;

  async function doRefresh() {
    refreshing = true;
    try {
      await refreshLibrary();
      shelves = await api.getHomeShelves();
    } catch {}
    refreshing = false;
    pullY = 0;
  }

  $effect(() => {
    library.auth.authenticated;
    api.getHomeShelves().then((s) => (shelves = s)).catch(() => (shelves = []));
  });

  function openItem(item: ShelfItem) {
    if (item.kind === "playlist") navigate({ view: "playlist", uri: item.uri });
    else if (item.kind === "album") navigate({ view: "album", uri: item.uri });
    else if (item.kind === "artist") navigate({ view: "artist", uri: item.uri });
    else void sendCmd({ type: "playTrack", trackUri: item.uri });
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="h-full overflow-y-auto overflow-x-hidden bg-[#121212] text-white"
  style="padding-bottom: calc(156px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"
  ontouchstart={(e) => { startY = (e.currentTarget as HTMLElement).scrollTop === 0 ? (e.touches[0]?.clientY ?? 0) : -1; }}
  ontouchmove={(e) => { if (startY > 0 && (e.currentTarget as HTMLElement).scrollTop === 0) { const dy = (e.touches[0]?.clientY ?? 0) - startY; if (dy > 0) pullY = Math.min(64, dy * 0.5); } }}
  ontouchend={() => { if (pullY >= 46 && !refreshing) { try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {} void doRefresh(); } else pullY = 0; startY = 0; }}
>
  {#if pullY > 8 || refreshing}
    <div class="flex justify-center items-center overflow-hidden" style="height: {refreshing ? 40 : pullY}px;">
      <span class="w-5 h-5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full {refreshing ? 'animate-spin' : ''}"></span>
    </div>
  {/if}
  <!-- Sticky-feel top filter row (1:1 Spotify 01-home.png) -->
  <div class="flex items-center justify-between gap-2 px-4 pt-3 pb-3">
    <div class="flex items-center gap-2 min-w-0">
      <button
        onclick={() => navigate({ view: "settings" })}
        class="w-8 h-8 rounded-full bg-[#e9148c] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer active:scale-95 transition-transform"
        aria-label="Profile and Settings"
      >
        {#if library.auth.avatarUrl}
          <img src={library.auth.avatarUrl} alt="" referrerpolicy="no-referrer" decoding="async" class="w-full h-full object-cover" />
        {:else if initial}
          {initial}
        {:else}
          <User class="w-4 h-4 text-white" />
        {/if}
      </button>
      <div class="no-scrollbar flex items-center gap-2 overflow-x-auto">
        <button onclick={() => navigate({ view: "home" })} class="h-8 px-4 rounded-full bg-[#1db954] text-black text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer">All</button>
        <button onclick={() => navigate({ view: "search" })} class="h-8 px-4 rounded-full bg-[#2a2a2a] text-white text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer">Music</button>
        <button onclick={() => navigate({ view: "liked" })} class="h-8 px-4 rounded-full bg-[#2a2a2a] text-white text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer">Liked</button>
      </div>
    </div>
    <button onclick={() => navigate({ view: "history" })} class="w-9 h-9 rounded-full flex items-center justify-center text-white/90 shrink-0 cursor-pointer" aria-label="Listening History">
      <Clock class="w-5 h-5" />
    </button>
  </div>

  <!-- Exact 1:1 Spotify 2-col 8-card quick-pick grid -->
  <div class="grid grid-cols-2 gap-2 px-4 mb-6">
    <button
      onclick={() => navigate({ view: "liked" })}
      class="h-[56px] rounded-[4px] bg-[#282828] flex items-center gap-2.5 pr-2 overflow-hidden text-left active:scale-[0.98] transition-transform cursor-pointer"
    >
      <div class="w-[56px] h-[56px] bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] flex items-center justify-center shrink-0">
        <Heart class="w-5 h-5 text-white fill-white" />
      </div>
      <span class="text-[13px] font-bold text-white leading-tight line-clamp-2">Liked Songs</span>
    </button>

    {#each quickPlaylists as pl (pl.uri)}
      <button
        onclick={() => navigate({ view: "playlist", uri: pl.uri })}
        class="h-[56px] rounded-[4px] bg-[#282828] flex items-center gap-2.5 pr-2 overflow-hidden text-left active:scale-[0.98] transition-transform cursor-pointer"
      >
        <SafeArt src={pl.artworkUrl} alt={pl.name} rounded="rounded-none" className="w-[56px] h-[56px]" />
        <span class="text-[13px] font-bold text-white leading-tight line-clamp-2">{pl.name}</span>
      </button>
    {/each}
  </div>

  <!-- Horizontal Shelves -->
  {#each shelves as shelf (shelf.id)}
    <section class="mb-6">
      <h2 class="text-[22px] font-bold text-white tracking-[-0.02em] px-4 mb-3">{shelf.title}</h2>
      <div class="no-scrollbar flex gap-3 overflow-x-auto px-4">
        {#each shelf.items as item (item.uri)}
          <button
            onclick={() => openItem(item)}
            class="w-[152px] shrink-0 text-left cursor-pointer active:scale-[0.98] transition-transform"
          >
            <SafeArt
              src={item.artworkUrl}
              alt={item.title}
              rounded={item.kind === "artist" ? "rounded-full" : "rounded-[6px]"}
              className="w-[152px] h-[152px] mb-2"
            />
            <div class="text-[13px] font-semibold text-white truncate {item.kind === 'artist' ? 'text-center' : ''}">{item.title}</div>
            {#if item.subtitle && item.kind !== "artist"}
              <div class="text-[12px] text-[#b3b3b3] truncate mt-0.5">{item.subtitle}</div>
            {/if}
          </button>
        {/each}
      </div>
    </section>
  {/each}

  {#if !library.auth.authenticated}
    <div class="mx-4 rounded-[12px] bg-[#1e1e1e] p-4 flex items-center justify-between gap-3">
      <div class="min-w-0">
        <div class="text-[14px] font-bold text-white">Connect Spotify</div>
        <div class="text-[12px] text-[#b3b3b3]">Sync your playlists & liked songs.</div>
      </div>
      <button onclick={() => navigate({ view: "settings" })} class="h-9 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Connect</button>
    </div>
  {/if}
</div>
