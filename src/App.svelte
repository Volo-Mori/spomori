<script lang="ts">
  import { onMount } from "svelte";
  import { Home, Search, Heart, BarChart3 } from "lucide-svelte";
  import CachedImage from "./lib/components/common/CachedImage.svelte";
  import ToastHost from "./lib/components/common/ToastHost.svelte";
  import PlayerBar from "./lib/components/layout/PlayerBar.svelte";
  import MobilePlayerBar from "./lib/components/layout/MobilePlayerBar.svelte";
  import RightDrawer from "./lib/components/layout/RightDrawer.svelte";
  import Sidebar from "./lib/components/layout/Sidebar.svelte";
  import TopBar from "./lib/components/layout/TopBar.svelte";
  import BookmarksPanel from "./lib/components/modals/BookmarksPanel.svelte";
  import CinemaOverlay from "./lib/components/modals/CinemaOverlay.svelte";
  import EqPanel from "./lib/components/modals/EqPanel.svelte";
  import FixMatchModal from "./lib/components/modals/FixMatchModal.svelte";
  import ImporterModal from "./lib/components/modals/ImporterModal.svelte";
  import MobileNowPlaying from "./lib/components/modals/MobileNowPlaying.svelte";
  import QuickJumpModal from "./lib/components/modals/QuickJumpModal.svelte";
  import ShortcutsModal from "./lib/components/modals/ShortcutsModal.svelte";
  import TrackActionSheet from "./lib/components/modals/TrackActionSheet.svelte";
  import { api } from "./lib/ipc";
  import { initLibraryStore, library, syncSpotify } from "./lib/stores/library.svelte";
  import { initPlayerStore, player, sendCmd } from "./lib/stores/player.svelte";
  import { canGoBack, currentRoute, goBack, navigate } from "./lib/stores/router.svelte";
  import { initUiEvents, pushToast, ui } from "./lib/stores/ui.svelte";
  import AlbumView from "./lib/views/AlbumView.svelte";
  import ArtistView from "./lib/views/ArtistView.svelte";
  import HomeView from "./lib/views/HomeView.svelte";
  import MiniPlayer from "./lib/views/MiniPlayer.svelte";
  import PlaylistView from "./lib/views/PlaylistView.svelte";
  import SearchView from "./lib/views/SearchView.svelte";
  import SettingsView from "./lib/views/SettingsView.svelte";
  import WrappedView from "./lib/views/WrappedView.svelte";

  const isMiniWindow =
    typeof window !== "undefined" &&
    ((window as unknown as { __SPOMORI_WINDOW__?: string }).__SPOMORI_WINDOW__ === "mini" ||
      window.location.hash === "#mini" ||
      new URLSearchParams(window.location.search).get("window") === "mini");
  let route = $derived(currentRoute());
  let cinemaOpen = $state(false);
  let bookmarksOpen = $state(false);
  let shortcutsOpen = $state(false);
  let mobilePlayerOpen = $state(false);

  let lastMetaKey = "";
  $effect(() => {
    const t = player.snapshot.currentTrack;
    const playing = player.snapshot.status === "playing";
    const key = t ? `${t.uri}:${playing}` : "";
    if (!t || key === lastMetaKey) return;
    lastMetaKey = key;
    const bridge = (window as unknown as {
      SpomoriAndroid?: { updateMediaMetadata?: (title: string, artist: string, isPlaying: boolean) => void };
    }).SpomoriAndroid;
    bridge?.updateMediaMetadata?.(t.title, t.artistsDisplay, playing);
  });

  onMount(() => {
    initPlayerStore();
    initLibraryStore();
    initUiEvents();

    (window as unknown as { __handleAndroidBack?: () => boolean }).__handleAndroidBack = () => {
      if (ui.actionSheetTrack) { ui.actionSheetTrack = null; return true; }
      if (ui.eqOpen) { ui.eqOpen = false; return true; }
      if (ui.quickJumpOpen) { ui.quickJumpOpen = false; return true; }
      if (ui.importerOpen) { ui.importerOpen = false; return true; }
      if (ui.fixMatchTrack) { ui.fixMatchTrack = null; return true; }
      if (bookmarksOpen) { bookmarksOpen = false; return true; }
      if (shortcutsOpen) { shortcutsOpen = false; return true; }
      if (cinemaOpen) { cinemaOpen = false; return true; }
      if (mobilePlayerOpen) { mobilePlayerOpen = false; return true; }
      if (canGoBack()) { goBack(); return true; }
      if (currentRoute().view !== "home") { navigate({ view: "home" }); return true; }
      return false;
    };

    (window as unknown as { __onAndroidSpotifyCookie?: (spDc: string) => void }).__onAndroidSpotifyCookie =
      async (spDc: string) => {
        if (!spDc?.trim()) return;
        try {
          const st = await api.loginSpotifyManual(spDc.trim());
          library.auth = st;
          pushToast("Spotify connected");
          const stats = await syncSpotify();
          pushToast(`Synced ${stats.likedTracks} liked songs & ${stats.playlists} playlists`);
        } catch (e: unknown) {
          const msg = e instanceof Error ? e.message : "Failed to save Spotify session";
          pushToast(msg, "error");
        }
      };

    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        ui.quickJumpOpen = !ui.quickJumpOpen;
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        bookmarksOpen = !bookmarksOpen;
        return;
      }
      if (e.altKey && e.shiftKey && e.key.toLowerCase() === "m") {
        e.preventDefault();
        api.toggleMiniPlayer().catch(() => {});
        return;
      }
      if (e.key === "Escape") {
        ui.quickJumpOpen = false;
        ui.eqOpen = false;
        ui.importerOpen = false;
        ui.fixMatchTrack = null;
        cinemaOpen = false;
        bookmarksOpen = false;
        shortcutsOpen = false;
        mobilePlayerOpen = false;
        return;
      }
      if (!inInput && e.key === "?") {
        e.preventDefault();
        shortcutsOpen = !shortcutsOpen;
        return;
      }
      if (!inInput && e.key.toLowerCase() === "m" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        sendCmd({ type: "setMute", muted: !player.snapshot.muted });
        return;
      }
      if (!inInput && (e.key === "ArrowLeft" || e.key === "ArrowRight") && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        const delta = e.key === "ArrowRight" ? 5000 : -5000;
        sendCmd({ type: "seek", positionMs: Math.max(0, player.snapshot.positionMs + delta) });
        return;
      }
      if (!inInput && e.key.toLowerCase() === "f" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        cinemaOpen = !cinemaOpen;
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

{#if isMiniWindow}
  <MiniPlayer />
{:else}
<div class="h-screen w-screen bg-black text-white flex flex-col overflow-hidden" style="padding-top: max(env(safe-area-inset-top), var(--safe-top, 0px));">
  <!-- Main Three-Pane Workspace -->
  <div class="flex-1 min-h-0 flex gap-0 md:gap-2 p-0 md:p-2 md:pb-0">
    <Sidebar />

    <main class="flex-1 min-w-0 min-h-0 bg-[#121212] rounded-none md:rounded-lg flex flex-col overflow-hidden">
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
        {:else if route.view === "wrapped"}
          <div class="h-full overflow-y-auto">
            <WrappedView />
          </div>
        {:else if route.view === "settings"}
          <SettingsView />
        {/if}
      </div>
    </main>

    <RightDrawer />
  </div>

  <!-- Persistent Bottom Now Playing Bar (Desktop) -->
  <PlayerBar />

  <!-- Floating Mini-Player Bar (Mobile < 768px) -->
  <MobilePlayerBar onexpand={() => (mobilePlayerOpen = true)} />

  <!-- Mobile Bottom Navigation Bar (< 768px, safe-area inset aware, >= 44px touch targets) -->
  <nav
    class="flex md:hidden items-center justify-around bg-[#0b0b0e] border-t border-white/[0.08] px-2 pt-1.5"
    style="padding-bottom: max(0.375rem, env(safe-area-inset-bottom), var(--safe-bottom, 0px));"
    aria-label="Mobile Navigation"
  >
    <button
      onclick={() => navigate({ view: "home" })}
      class="flex min-h-[44px] min-w-[56px] flex-col items-center justify-center gap-0.5 text-[10px] font-medium {route.view === 'home' ? 'text-white' : 'text-white/55'}"
    >
      <Home class="w-5 h-5" />
      <span>Home</span>
    </button>
    <button
      onclick={() => navigate({ view: "search" })}
      class="flex min-h-[44px] min-w-[56px] flex-col items-center justify-center gap-0.5 text-[10px] font-medium {route.view === 'search' ? 'text-white' : 'text-white/55'}"
    >
      <Search class="w-5 h-5" />
      <span>Search</span>
    </button>
    <button
      onclick={() => navigate({ view: "liked" })}
      class="flex min-h-[44px] min-w-[56px] flex-col items-center justify-center gap-0.5 text-[10px] font-medium {route.view === 'liked' ? 'text-white' : 'text-white/55'}"
    >
      <Heart class="w-5 h-5" />
      <span>Library</span>
    </button>
    <button
      onclick={() => navigate({ view: "wrapped" })}
      class="flex min-h-[44px] min-w-[56px] flex-col items-center justify-center gap-0.5 text-[10px] font-medium {route.view === 'wrapped' ? 'text-white' : 'text-white/55'}"
    >
      <BarChart3 class="w-5 h-5" />
      <span>Wrapped</span>
    </button>
  </nav>

  <!-- Modals & Toasts -->
  <QuickJumpModal />
  <FixMatchModal />
  <ImporterModal />
  <EqPanel />
  <CinemaOverlay open={cinemaOpen} onclose={() => (cinemaOpen = false)} />
  <MobileNowPlaying
    open={mobilePlayerOpen}
    onclose={() => (mobilePlayerOpen = false)}
    onopenCinema={() => (cinemaOpen = true)}
  />
  <BookmarksPanel open={bookmarksOpen} onclose={() => (bookmarksOpen = false)} />
  <ShortcutsModal open={shortcutsOpen} onclose={() => (shortcutsOpen = false)} />
  <TrackActionSheet />
  <ToastHost />
</div>
{/if}
