<script lang="ts">
  import { ArrowDown, Ban, Download, Heart, ListEnd, ListPlus, Plus, User, Wand2 } from "lucide-svelte";
  import { navigate } from "../../stores/router.svelte";
  import { api } from "../../ipc";
  import {
    downloadTrackOffline,
    library,
    refreshLibrary,
    removeDownloadedTrack,
    toggleLike,
  } from "../../stores/library.svelte";
  import { sendCmd } from "../../stores/player.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import CachedImage from "../common/CachedImage.svelte";

  let t = $derived(ui.actionSheetTrack);
  let liked = $derived(t ? library.likedUris.has(t.uri) : false);
  let isDownloading = $derived(t ? library.downloadingUris.has(t.uri) : false);
  let isDownloaded = $derived(t ? (t.isPinnedAudio || library.downloadedUris.has(t.uri)) : false);
  let picking = $state(false);
  let newName = $state("");

  function close() {
    picking = false;
    newName = "";
    ui.actionSheetTrack = null;
  }

  async function addTo(uri: string, name: string) {
    const target = ui.actionSheetTrack;
    if (!target) return;
    close();
    try {
      await api.addTracksToPlaylist(uri, [target.uri]);
      await refreshLibrary();
      pushToast(`Added to ${name}`);
    } catch (e: any) {
      pushToast(e?.message ?? "Could not add track", "error");
    }
  }

  async function createAndAdd() {
    const name = newName.trim();
    const target = ui.actionSheetTrack;
    if (!name || !target) return;
    close();
    try {
      const pl = await api.createLocalPlaylist(name);
      await api.addTracksToPlaylist(pl.uri, [target.uri]);
      await refreshLibrary();
      pushToast(`Added to ${pl.name}`);
    } catch (e: any) {
      pushToast(e?.message ?? "Create failed", "error");
    }
  }

  function onDownloadTap() {
    const target = ui.actionSheetTrack;
    if (!target || library.downloadingUris.has(target.uri)) return;
    const { uri, title, isPinnedAudio } = target;
    const downloaded = isPinnedAudio || library.downloadedUris.has(uri);
    close(); // 0 ms instant close before async work!
    if (downloaded) {
      void removeDownloadedTrack(uri, title);
    } else {
      void downloadTrackOffline(uri, title);
    }
  }

  function onLike() {
    const target = ui.actionSheetTrack;
    if (!target) return;
    const uri = target.uri;
    close();
    void toggleLike(uri);
  }

  function onEnqueueEnd() {
    const target = ui.actionSheetTrack;
    if (!target) return;
    const { uri, title } = target;
    close();
    void sendCmd({ type: "enqueueEnd", trackUri: uri });
    pushToast(`Added "${title}" to queue`);
  }

  function onEnqueueNext() {
    const target = ui.actionSheetTrack;
    if (!target) return;
    const { uri, title } = target;
    close();
    void sendCmd({ type: "enqueueNext", trackUri: uri });
    pushToast(`Playing "${title}" next`);
  }

  function onFixMatch() {
    const target = ui.actionSheetTrack;
    if (!target) return;
    close();
    ui.fixMatchTrack = target;
  }

  function onGoToArtist() {
    const target = ui.actionSheetTrack;
    if (!target) return;
    const artistUri = target.artists?.[0]?.uri || `name:${target.artistsDisplay}`;
    close();
    navigate({ view: "artist", uri: artistUri });
  }

  function onBan() {
    const target = ui.actionSheetTrack;
    if (!target) return;
    const { uri, title, artistsDisplay } = target;
    close();
    void api
      .banItem("track", uri, `${title} — ${artistsDisplay}`)
      .then(() => pushToast(`Banned "${title}"`))
      .catch(() => {});
  }
</script>

{#if t}
  <div class="fixed inset-0 z-[60] flex items-end md:items-center md:justify-center bg-black/60" onclick={close} role="presentation">
    <div
      class="w-full md:max-w-sm rounded-t-2xl md:rounded-2xl bg-[#282828] text-white px-4 pt-2.5 md:pb-4 max-h-[82vh] overflow-y-auto"
      style="padding-bottom: max(1.25rem, env(safe-area-inset-bottom), var(--safe-bottom, 0px));"
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => { if (e.key === "Escape") close(); }}
      role="dialog"
      tabindex="-1"
      aria-label="Track options"
    >
      <div class="w-10 h-1 rounded-full bg-white/30 mx-auto mb-4 md:hidden"></div>
      <div class="flex items-center gap-3 pb-3 mb-2 border-b border-white/10">
        <CachedImage src={t.artworkUrl} alt={t.title} className="w-12 h-12 rounded-[4px] shrink-0" />
        <div class="min-w-0">
          <div class="text-[15px] font-semibold truncate">{t.title}</div>
          <div class="text-[13px] text-[#b3b3b3] truncate">{t.artistsDisplay}</div>
        </div>
      </div>

      {#if picking}
        <div class="flex gap-2 mb-3">
          <input bind:value={newName} placeholder="New playlist name…" onkeydown={(e) => { if (e.key === "Enter") createAndAdd(); }} class="min-w-0 flex-1 h-10 px-3 rounded-md bg-white/10 text-sm text-white outline-none" />
          <button onclick={createAndAdd} class="h-10 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Create</button>
        </div>
        <div class="space-y-1">
          {#each library.playlists as pl (pl.uri)}
            <button onclick={() => addTo(pl.uri, pl.name)} class="w-full h-12 flex items-center gap-3 text-left cursor-pointer hover:bg-white/5 rounded-md px-1">
              <CachedImage src={pl.artworkUrl} alt={pl.name} rounded="rounded-[4px]" className="w-10 h-10 shrink-0" />
              <div class="min-w-0">
                <div class="text-[14px] font-medium truncate">{pl.name}</div>
                {#if pl.trackCount > 0}
                  <div class="text-[12px] text-[#b3b3b3]">{pl.trackCount} songs</div>
                {/if}
              </div>
            </button>
          {/each}
        </div>
      {:else}
        <button onclick={onLike} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Heart class="w-5 h-5 {liked ? 'text-[#1db954] fill-[#1db954]' : 'text-[#b3b3b3]'}" />
          <span>{liked ? "Remove from Liked Songs" : "Like"}</span>
        </button>
        <button onclick={() => (picking = true)} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Plus class="w-5 h-5 text-[#b3b3b3]" />
          <span>Add to playlist</span>
        </button>
        <button onclick={onEnqueueEnd} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <ListEnd class="w-5 h-5 text-[#b3b3b3]" />
          <span>Add to Queue</span>
        </button>
        <button onclick={onEnqueueNext} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <ListPlus class="w-5 h-5 text-[#b3b3b3]" />
          <span>Play Next</span>
        </button>
        <button onclick={onDownloadTap} disabled={isDownloading} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer disabled:opacity-60">
          {#if isDownloading}
            <span class="w-5 h-5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full animate-spin shrink-0"></span>
            <span>Downloading…</span>
          {:else if isDownloaded}
            <span class="w-5 h-5 rounded-full bg-[#1db954] text-black flex items-center justify-center shrink-0">
              <ArrowDown class="w-3.5 h-3.5 stroke-[2.5]" />
            </span>
            <span>Downloaded · Remove Offline</span>
          {:else}
            <Download class="w-5 h-5 text-[#b3b3b3]" />
            <span>Download / Pin Offline</span>
          {/if}
        </button>
        <button onclick={onFixMatch} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Wand2 class="w-5 h-5 text-[#b3b3b3]" />
          <span>Fix Match</span>
        </button>
        <button onclick={onGoToArtist} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <User class="w-5 h-5 text-[#b3b3b3]" />
          <span>Go to Artist</span>
        </button>
        <button onclick={onBan} class="w-full h-12 flex items-center gap-4 text-[15px] text-red-400 cursor-pointer">
          <Ban class="w-5 h-5" />
          <span>Hide / Ban to Trashbin</span>
        </button>
      {/if}
    </div>
  </div>
{/if}
