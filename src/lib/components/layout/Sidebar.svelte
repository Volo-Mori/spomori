<script lang="ts">
  import {
    BarChart3,
    Clock,
    Disc3,
    Download,
    Heart,
    Home,
    PanelLeftClose,
    PanelLeftOpen,
    Plus,
    Search,
    Settings,
    Upload,
    Users,
  } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library, refreshLibrary } from "../../stores/library.svelte";
  import { currentRoute, navigate } from "../../stores/router.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import CachedImage from "../common/CachedImage.svelte";

  let route = $derived(currentRoute());
  let collapsed = $derived(ui.sidebarCollapsed);

  async function createPlaylist() {
    try {
      const n = library.playlists.length + 1;
      const pl = await api.createLocalPlaylist(`My Playlist #${n}`);
      await refreshLibrary();
      navigate({ view: "playlist", uri: pl.uri });
      pushToast(`Created "${pl.name}"`);
    } catch (e: any) {
      pushToast(e?.message ?? "Failed to create playlist", "error");
    }
  }
</script>

<aside
  class="hidden md:flex flex-col gap-2 shrink-0 h-full transition-[width] duration-150 {collapsed
    ? 'w-[72px]'
    : 'w-[260px]'}"
>
  <!-- Primary Nav Card -->
  <nav class="bg-[#121212] rounded-lg p-2 flex flex-col gap-1">
    <button
      onclick={() => navigate({ view: "home" })}
      class="flex items-center gap-3.5 px-3 py-2.5 rounded-md text-sm font-semibold transition-colors cursor-pointer
        {route.view === 'home' ? 'text-white bg-[#242424]' : 'text-[#b3b3b3] hover:text-white'}"
      title="Home"
    >
      <Home class="w-5 h-5 shrink-0" />
      {#if !collapsed}<span>Home</span>{/if}
    </button>
    <button
      onclick={() => navigate({ view: "search" })}
      class="flex items-center gap-3.5 px-3 py-2.5 rounded-md text-sm font-semibold transition-colors cursor-pointer
        {route.view === 'search' ? 'text-white bg-[#242424]' : 'text-[#b3b3b3] hover:text-white'}"
      title="Search"
    >
      <Search class="w-5 h-5 shrink-0" />
      {#if !collapsed}<span>Search</span>{/if}
    </button>
    <button
      onclick={() => navigate({ view: "wrapped" })}
      class="flex items-center gap-3.5 px-3 py-2.5 rounded-md text-sm font-semibold transition-colors cursor-pointer
        {route.view === 'wrapped' ? 'text-white bg-[#242424]' : 'text-[#b3b3b3] hover:text-white'}"
      title="Wrapped Anytime"
    >
      <BarChart3 class="w-5 h-5 shrink-0" />
      {#if !collapsed}<span>Wrapped</span>{/if}
    </button>
  </nav>

  <!-- Library Card -->
  <div class="bg-[#121212] rounded-lg flex-1 min-h-0 flex flex-col overflow-hidden">
    <div class="flex items-center justify-between px-3 py-2.5 border-b border-white/[0.06]">
      <button
        onclick={() => (ui.sidebarCollapsed = !ui.sidebarCollapsed)}
        class="flex items-center gap-2 text-sm font-semibold text-[#b3b3b3] hover:text-white cursor-pointer"
        title={collapsed ? "Expand Library" : "Collapse Library"}
      >
        {#if collapsed}
          <PanelLeftOpen class="w-5 h-5" />
        {:else}
          <PanelLeftClose class="w-5 h-5" />
          <span>Your Library</span>
        {/if}
      </button>
      {#if !collapsed}
        <div class="flex items-center gap-1">
          <button
            onclick={() => (ui.importerOpen = true)}
            class="p-1.5 rounded-full text-[#b3b3b3] hover:text-white hover:bg-[#242424] cursor-pointer"
            title="Import playlists (CSV / GDPR ZIP / URL)"
          >
            <Upload class="w-4 h-4" />
          </button>
          <button
            onclick={createPlaylist}
            class="p-1.5 rounded-full text-[#b3b3b3] hover:text-white hover:bg-[#242424] cursor-pointer"
            title="Create playlist"
          >
            <Plus class="w-4 h-4" />
          </button>
        </div>
      {/if}
    </div>

    <div class="flex-1 overflow-y-auto px-2 py-2 flex flex-col gap-0.5">
      <!-- Liked Songs -->
      <button
        onclick={() => navigate({ view: "liked" })}
        class="flex items-center gap-3 p-2 rounded-md text-left transition-colors cursor-pointer
          {route.view === 'liked' ? 'bg-[#282828] text-white' : 'hover:bg-[#1f1f1f] text-[#eaeaea]'}"
        title="Liked Songs"
      >
        <div class="w-10 h-10 rounded-md shrink-0 bg-[#1db954]/20 border border-[#1db954]/30 flex items-center justify-center">
          <Heart class="w-4 h-4 text-[#1db954] fill-[#1db954]" />
        </div>
        {#if !collapsed}
          <div class="min-w-0">
            <div class="text-sm font-medium truncate">Liked Songs</div>
            <div class="text-xs text-[#a7a7a7] truncate">{library.likedUris.size.toLocaleString()} songs</div>
          </div>
        {/if}
      </button>

      <!-- Downloads / Pinned Offline -->
      <button
        onclick={() => navigate({ view: "downloads" })}
        class="flex items-center gap-3 p-2 rounded-md text-left transition-colors cursor-pointer
          {route.view === 'downloads' ? 'bg-[#282828] text-white' : 'hover:bg-[#1f1f1f] text-[#eaeaea]'}"
        title="Downloads"
      >
        <div class="w-10 h-10 rounded-md shrink-0 bg-[#1f2933] flex items-center justify-center">
          <Download class="w-4 h-4 text-[#1db954]" />
        </div>
        {#if !collapsed}
          <div class="min-w-0">
            <div class="text-sm font-medium truncate">Downloads</div>
            <div class="text-xs text-[#a7a7a7] truncate">Pinned offline</div>
          </div>
        {/if}
      </button>

      <!-- Recently Played -->
      <button
        onclick={() => navigate({ view: "history" })}
        class="flex items-center gap-3 p-2 rounded-md text-left transition-colors cursor-pointer
          {route.view === 'history' ? 'bg-[#282828] text-white' : 'hover:bg-[#1f1f1f] text-[#eaeaea]'}"
        title="Recently Played"
      >
        <div class="w-10 h-10 rounded-md shrink-0 bg-[#222222] flex items-center justify-center">
          <Clock class="w-4 h-4 text-[#b3b3b3]" />
        </div>
        {#if !collapsed}
          <div class="min-w-0">
            <div class="text-sm font-medium truncate">Recently Played</div>
            <div class="text-xs text-[#a7a7a7] truncate">History</div>
          </div>
        {/if}
      </button>

      {#if !collapsed}
        <div class="flex gap-1.5 px-1 py-2">
          <button
            onclick={() => navigate({ view: "albums" })}
            class="flex items-center gap-1.5 px-2.5 py-1 rounded-full text-xs font-medium cursor-pointer transition-colors
              {route.view === 'albums' ? 'bg-white text-black' : 'bg-[#232323] text-[#e0e0e0] hover:bg-[#2f2f2f]'}"
          >
            <Disc3 class="w-3.5 h-3.5" /> Albums
          </button>
          <button
            onclick={() => navigate({ view: "artists" })}
            class="flex items-center gap-1.5 px-2.5 py-1 rounded-full text-xs font-medium cursor-pointer transition-colors
              {route.view === 'artists' ? 'bg-white text-black' : 'bg-[#232323] text-[#e0e0e0] hover:bg-[#2f2f2f]'}"
          >
            <Users class="w-3.5 h-3.5" /> Artists
          </button>
        </div>
      {/if}

      <div class="h-px bg-white/[0.06] my-1 mx-2"></div>

      <!-- Playlists -->
      {#each library.playlists as pl (pl.uri)}
        <button
          onclick={() => navigate({ view: "playlist", uri: pl.uri })}
          class="flex items-center gap-3 p-2 rounded-md text-left transition-colors cursor-pointer
            {route.view === 'playlist' && route.uri === pl.uri ? 'bg-[#282828] text-white' : 'hover:bg-[#1f1f1f] text-[#eaeaea]'}"
          title={pl.name}
        >
          <CachedImage src={pl.artworkUrl} alt={pl.name} className="w-10 h-10" />
          {#if !collapsed}
            <div class="min-w-0">
              <div class="text-sm font-medium truncate">{pl.name}</div>
              <div class="text-xs text-[#a7a7a7] truncate">
                {pl.ownerName || "Playlist"}{pl.trackCount > 0 ? ` · ${pl.trackCount}` : ""}
              </div>
            </div>
          {/if}
        </button>
      {/each}
    </div>

    <div class="p-2 border-t border-white/[0.06]">
      <button
        onclick={() => navigate({ view: "settings" })}
        class="w-full flex items-center gap-3 px-2.5 py-2 rounded-md text-sm font-medium cursor-pointer transition-colors
          {route.view === 'settings' ? 'bg-[#282828] text-white' : 'text-[#b3b3b3] hover:text-white hover:bg-[#1f1f1f]'}"
        title="Settings"
      >
        <Settings class="w-4 h-4 shrink-0" />
        {#if !collapsed}<span>Settings</span>{/if}
      </button>
    </div>
  </div>
</aside>
