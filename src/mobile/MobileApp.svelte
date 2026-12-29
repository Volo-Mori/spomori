<script lang="ts">
  import { onMount } from "svelte";
  import ToastHost from "../lib/components/common/ToastHost.svelte";
  import { api } from "../lib/ipc";
  import { initLibraryStore, library, syncSpotify } from "../lib/stores/library.svelte";
  import { initPlayerStore, player, sendCmd } from "../lib/stores/player.svelte";
  import { canGoBack, currentRoute, goBack, navigate } from "../lib/stores/router.svelte";
  import { initUiEvents, pushToast, ui } from "../lib/stores/ui.svelte";
  import type { LyricsDoc } from "../lib/types";
  import MobileBottomNav from "./components/MobileBottomNav.svelte";
  import MobileMiniPlayer from "./components/MobileMiniPlayer.svelte";
  import MobileNowPlaying from "./sheets/MobileNowPlaying.svelte";
  import MobileQueueSheet from "./sheets/MobileQueueSheet.svelte";
  import MobileSleepSheet from "./sheets/MobileSleepSheet.svelte";
  import MobileTrackMenu from "./sheets/MobileTrackMenu.svelte";
  import MobileTunerSheet from "./sheets/MobileTunerSheet.svelte";
  import MobileAlbum from "./views/MobileAlbum.svelte";
  import MobileArtist from "./views/MobileArtist.svelte";
  import MobileHome from "./views/MobileHome.svelte";
  import MobileLibrary from "./views/MobileLibrary.svelte";
  import MobilePlaylist from "./views/MobilePlaylist.svelte";
  import MobileSearch from "./views/MobileSearch.svelte";
  import MobileSettings from "./views/MobileSettings.svelte";
  import MobileWrapped from "./views/MobileWrapped.svelte";

  if (typeof localStorage !== "undefined") {
    const savedTheme = localStorage.getItem("spomori:theme");
    if (savedTheme === "amoled") document.documentElement.dataset.theme = "amoled";
  }

  let route = $derived(currentRoute());
  let nowPlayingOpen = $state(false);
  let sleepOpen = $state(false);
  let queueOpen = $state(false);
  let lyricsOpen = $state(false);
  let lyricsDoc = $state<LyricsDoc | null>(null);
  let lyricsAccent = $state("#2d2d3a");

  let lastMetaKey = "";
  let lastMetaMs = 0;
  $effect(() => {
    const t = player.snapshot.currentTrack;
    const playing = player.snapshot.status === "playing";
    const pos = Math.floor(player.snapshot.positionMs);
    const key = t ? `${t.uri}:${playing}` : "";
    const now = Date.now();
    if (!t || (key === lastMetaKey && now - lastMetaMs < 4000)) return;
    lastMetaKey = key;
    lastMetaMs = now;
    const b = (window as unknown as {
      SpomoriAndroid?: {
        updateMediaMetadata?: (ti: string, ar: string, al: string, art: string, dur: number, pos: number, pl: boolean) => void;
      };
    }).SpomoriAndroid;
    b?.updateMediaMetadata?.(t.title, t.artistsDisplay, t.albumName ?? "", t.artworkUrl ?? "", Math.floor(player.snapshot.durationMs), pos, playing);
  });

  onMount(() => {
    void initPlayerStore();
    void initLibraryStore();
    void initUiEvents();

    (window as unknown as { __onAndroidMediaCmd?: (cmd: string, posMs: number) => void }).__onAndroidMediaCmd =
      (cmd: string, posMs: number) => {
        if (cmd === "play") void sendCmd({ type: "play" });
        else if (cmd === "pause") void sendCmd({ type: "pause" });
        else if (cmd === "toggle") void sendCmd({ type: "togglePlayPause" });
        else if (cmd === "next") void sendCmd({ type: "next" });
        else if (cmd === "previous") void sendCmd({ type: "previous" });
        else if (cmd === "seek") void sendCmd({ type: "seek", positionMs: Math.max(0, Math.floor(posMs)) });
      };

    const handleBack = () => {
      if (ui.fixMatchTrack) { ui.fixMatchTrack = null; return true; }
      if (ui.addToPlaylistTrack) { ui.addToPlaylistTrack = null; return true; }
      if (ui.eqOpen) { ui.eqOpen = false; return true; }
      if (sleepOpen) { sleepOpen = false; return true; }
      if (queueOpen) { queueOpen = false; return true; }
      if (lyricsOpen) { lyricsOpen = false; return true; }
      if (ui.actionSheetTrack) { ui.actionSheetTrack = null; ui.actionSheetContext = null; return true; }
      if (nowPlayingOpen) { nowPlayingOpen = false; return true; }
      if (canGoBack()) { goBack(); return true; }
      if (currentRoute().view !== "home") { navigate({ view: "home" }); return true; }
      return false;
    };
    const w = window as unknown as {
      __handleAndroidBack?: () => boolean;
      __spomoriHandleBack?: () => boolean;
      __onAndroidShareLink?: (url: string) => void;
    };
    w.__handleAndroidBack = handleBack;
    w.__spomoriHandleBack = handleBack;
    w.__onAndroidShareLink = async (url: string) => {
      if (!url?.trim()) return;
      try {
        const title = await api.playSharedUrl(url.trim());
        pushToast(`Playing "${title}"`);
        nowPlayingOpen = true;
      } catch {
        pushToast("Unsupported shared link", "error");
      }
    };

    (window as unknown as { __onAndroidSpotifyCookie?: (spDc: string) => void }).__onAndroidSpotifyCookie =
      async (spDc: string) => {
        if (!spDc?.trim()) return;
        try {
          library.auth = await api.loginSpotifyManual(spDc.trim());
          pushToast("Spotify connected");
          const stats = await syncSpotify();
          pushToast(`Synced ${stats.likedTracks} liked songs & ${stats.playlists} playlists`);
        } catch {
          pushToast("Failed to save Spotify session", "error");
        }
      };

    const syncOnResume = () => {
      if (document.visibilityState === "visible") {
        api.getPlaybackSnapshot().then((s) => (player.snapshot = s)).catch(() => {});
      }
    };
    document.addEventListener("visibilitychange", syncOnResume);
    return () => document.removeEventListener("visibilitychange", syncOnResume);
  });
</script>

<div class="h-screen w-screen bg-[#121212] text-white flex flex-col overflow-hidden" style="padding-top: max(env(safe-area-inset-top), var(--safe-top, 0px));">
  <main class="flex-1 min-h-0 overflow-hidden relative">
    {#if route.view === "home"}
      <MobileHome />
    {:else if route.view === "search"}
      <MobileSearch initialQuery={route.query ?? ""} />
    {:else if route.view === "library"}
      <MobileLibrary />
    {:else if route.view === "liked"}
      <MobilePlaylist fixedTitle="Liked Songs" fixedScope={{ kind: "liked" }} />
    {:else if route.view === "downloads"}
      <MobilePlaylist fixedTitle="Downloads" fixedScope={{ kind: "downloads" }} />
    {:else if route.view === "history"}
      {#await import("./views/MobileHistory.svelte") then { default: MobileHistory }}
        <MobileHistory />
      {/await}
    {:else if route.view === "playlist"}
      <MobilePlaylist uri={route.uri} />
    {:else if route.view === "artist"}
      <MobileArtist uri={route.uri} />
    {:else if route.view === "album"}
      <MobileAlbum uri={route.uri} />
    {:else if route.view === "wrapped"}
      <MobileWrapped />
    {:else if route.view === "settings"}
      <MobileSettings />
    {:else}
      <MobileHome />
    {/if}
  </main>

  <!-- 1:1 Spotify Mini-Player + Bottom Nav with dark fade -->
  <div class="fixed left-0 right-0 bottom-0 z-30 pt-6 pointer-events-none flex flex-col" style="background: linear-gradient(to top, #000000 58%, rgba(0,0,0,0.88) 78%, transparent);">
    <div class="pointer-events-auto">
      <MobileMiniPlayer onexpand={() => (nowPlayingOpen = true)} />
    </div>
    <div class="pointer-events-auto">
      <MobileBottomNav {route} onnav={navigate} />
    </div>
  </div>

  <MobileNowPlaying
    open={nowPlayingOpen}
    onclose={() => (nowPlayingOpen = false)}
    onopenTuner={() => (ui.eqOpen = true)}
    onopenSleep={() => (sleepOpen = true)}
    onopenQueue={() => (queueOpen = true)}
    onopenLyrics={(doc, acc) => { lyricsDoc = doc; lyricsAccent = acc; lyricsOpen = true; }}
  />
  {#if lyricsOpen}
    {#await import("./sheets/MobileLyricsSheet.svelte") then { default: MobileLyricsSheet }}
      <MobileLyricsSheet open={lyricsOpen} lyrics={lyricsDoc} accent={lyricsAccent} onclose={() => (lyricsOpen = false)} />
    {/await}
  {/if}
  <MobileTunerSheet open={ui.eqOpen} onclose={() => (ui.eqOpen = false)} />
  <MobileSleepSheet open={sleepOpen} onclose={() => (sleepOpen = false)} />
  <MobileQueueSheet open={queueOpen} onclose={() => (queueOpen = false)} />
  <MobileTrackMenu />
  {#if ui.addToPlaylistTrack}
    {#await import("./sheets/MobileAddToPlaylistSheet.svelte") then { default: MobileAddToPlaylistSheet }}
      <MobileAddToPlaylistSheet />
    {/await}
  {/if}
  {#if ui.fixMatchTrack}
    {#await import("../lib/components/modals/FixMatchModal.svelte") then { default: FixMatchModal }}
      <FixMatchModal />
    {/await}
  {/if}
  <ToastHost />
</div>
