<script lang="ts">
  import { onMount } from "svelte";
  import CachedImage from "./lib/components/common/CachedImage.svelte";
  import ToastHost from "./lib/components/common/ToastHost.svelte";
  import PlayerBar from "./lib/components/layout/PlayerBar.svelte";
  import RightDrawer from "./lib/components/layout/RightDrawer.svelte";
  import Sidebar from "./lib/components/layout/Sidebar.svelte";
  import TopBar from "./lib/components/layout/TopBar.svelte";
  import EqPanel from "./lib/components/modals/EqPanel.svelte";
  import FixMatchModal from "./lib/components/modals/FixMatchModal.svelte";
  import ImporterModal from "./lib/components/modals/ImporterModal.svelte";
  import QuickJumpModal from "./lib/components/modals/QuickJumpModal.svelte";
  import { initLibraryStore, library } from "./lib/stores/library.svelte";
  import { initPlayerStore, sendCmd } from "./lib/stores/player.svelte";
  import { currentRoute, navigate } from "./lib/stores/router.svelte";
  import { initUiEvents, ui } from "./lib/stores/ui.svelte";
  import AlbumView from "./lib/views/AlbumView.svelte";
  import ArtistView from "./lib/views/ArtistView.svelte";
  import HomeView from "./lib/views/HomeView.svelte";
  import PlaylistView from "./lib/views/PlaylistView.svelte";
  import SearchView from "./lib/views/SearchView.svelte";
  import SettingsView from "./lib/views/SettingsView.svelte";

  let route = $derived(currentRoute());

  onMount(() => {
    initPlayerStore();
    initLibraryStore();
    initUiEvents();

    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        ui.quickJumpOpen = !ui.quickJumpOpen;
        return;
      }
      if (e.key === "Escape") {
        ui.quickJumpOpen = false;
        ui.eqOpen = false;
        ui.importerOpen = false;
        ui.fixMatchTrack = null;
        return;
      }
      if (!inInput && e.code === "Space") {
        e.preventDefault();
        sendCmd({ type: "togglePlayPause" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
</script>

<div class="h-screen w-screen bg-black text-white flex flex-col overflow-hidden">
  <!-- Main Three-Pane Workspace -->
  <div class="flex-1 min-h-0 flex gap-2 p-2 pb-0">
    <Sidebar />

    <main class="flex-1 min-w-0 min-h-0 bg-[#121212] rounded-lg flex flex-col overflow-hidden">
      <TopBar />
      <div class="flex-1 min-h-0 overflow-hidden">
        {#if route.view === "home"}
          <HomeView />
        {:else if route.view === "search"}
          <SearchView initialQuery={route.query ?? ""} />
        {:else if route.view === "liked"}
          <PlaylistView fixedTitle="Liked Songs" fixedScope={{ kind: "liked" }} />
        {:else if route.view === "downloads"}
          <PlaylistView fixedTitle="Downloads" fixedScope={{ kind: "downloads" }} />
        {:else if route.view === "history"}
          <PlaylistView fixedTitle="Recently Played" fixedScope={{ kind: "history" }} />
        {:else if route.view === "albums"}
          <div class="p-6 overflow-y-auto h-full">
            <h1 class="text-2xl font-bold mb-4">Saved Albums</h1>
            <div class="grid grid-cols-[repeat(auto-fill,minmax(168px,1fr))] gap-4">
              {#each library.savedAlbums as al (al.uri)}
                <button
                  onclick={() => navigate({ view: "album", uri: al.uri })}
                  class="p-3 rounded-lg bg-[#181818] hover:bg-[#242424] text-left cursor-pointer"
                >
                  <CachedImage src={al.artworkUrl} alt={al.name} className="w-full aspect-square mb-2.5" />
                  <div class="text-sm font-semibold truncate">{al.name}</div>
                  <div class="text-xs text-[#a7a7a7] truncate">{al.artistsDisplay}</div>
                </button>
              {/each}
            </div>
          </div>
        {:else if route.view === "artists"}
          <div class="p-6 overflow-y-auto h-full">
            <h1 class="text-2xl font-bold mb-4">Followed Artists</h1>
            <div class="grid grid-cols-[repeat(auto-fill,minmax(168px,1fr))] gap-4">
              {#each library.followedArtists as ar (ar.uri)}
                <button
                  onclick={() => navigate({ view: "artist", uri: ar.uri })}
                  class="p-3 rounded-lg bg-[#181818] hover:bg-[#242424] text-left cursor-pointer"
                >
                  <CachedImage src={ar.artworkUrl} alt={ar.name} rounded="rounded-full" className="w-full aspect-square mb-2.5" />
                  <div class="text-sm font-semibold truncate text-center">{ar.name}</div>
                </button>
              {/each}
            </div>
          </div>
        {:else if route.view === "playlist"}
          <PlaylistView uri={route.uri} />
        {:else if route.view === "album"}
          <AlbumView uri={route.uri} />
        {:else if route.view === "artist"}
          <ArtistView uri={route.uri} />
        {:else if route.view === "settings"}
          <SettingsView />
        {/if}
      </div>
    </main>

    <RightDrawer />
  </div>

  <!-- Persistent Bottom Now Playing Bar -->
  <PlayerBar />

  <!-- Modals & Toasts -->
  <QuickJumpModal />
  <FixMatchModal />
  <ImporterModal />
  <EqPanel />
  <ToastHost />
</div>
