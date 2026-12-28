<script lang="ts">
  import { Ban, Download, Heart, ListEnd, ListPlus, Plus, Wand2 } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library, refreshLibrary, toggleLike } from "../../stores/library.svelte";
  import { sendCmd } from "../../stores/player.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import CachedImage from "../common/CachedImage.svelte";

  let t = $derived(ui.actionSheetTrack);
  let liked = $derived(t ? library.likedUris.has(t.uri) : false);
  let picking = $state(false);
  let newName = $state("");

  function close() { picking = false; newName = ""; ui.actionSheetTrack = null; }

  async function addTo(uri: string, name: string) {
    if (!t) return;
    try {
      await api.addTracksToPlaylist(uri, [t.uri]);
      await refreshLibrary();
      pushToast(`Added to ${name}`);
      close();
    } catch (e: any) {
      pushToast(e?.message ?? "Could not add track", "error");
    }
  }

  async function createAndAdd() {
    const name = newName.trim();
    if (!name || !t) return;
    try {
      const pl = await api.createLocalPlaylist(name);
      await api.addTracksToPlaylist(pl.uri, [t.uri]);
      await refreshLibrary();
      pushToast(`Added to ${pl.name}`);
      close();
    } catch (e: any) {
      pushToast(e?.message ?? "Create failed", "error");
    }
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
                <div class="text-[12px] text-[#b3b3b3]">{pl.trackCount} songs</div>
              </div>
            </button>
          {/each}
        </div>
      {:else}
        <button onclick={() => { toggleLike(t.uri); close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Heart class="w-5 h-5 {liked ? 'text-[#1db954] fill-[#1db954]' : 'text-[#b3b3b3]'}" />
          <span>{liked ? "Remove from Liked Songs" : "Like"}</span>
        </button>
        <button onclick={() => (picking = true)} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Plus class="w-5 h-5 text-[#b3b3b3]" />
          <span>Add to playlist</span>
        </button>
        <button onclick={() => { sendCmd({ type: "enqueueEnd", trackUri: t.uri }); pushToast(`Added "${t.title}" to queue`); close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <ListEnd class="w-5 h-5 text-[#b3b3b3]" />
          <span>Add to Queue</span>
        </button>
        <button onclick={() => { sendCmd({ type: "enqueueNext", trackUri: t.uri }); pushToast(`Playing "${t.title}" next`); close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <ListPlus class="w-5 h-5 text-[#b3b3b3]" />
          <span>Play Next</span>
        </button>
        <button onclick={async () => { try { await api.downloadTrack(t.uri); pushToast(`Pinned "${t.title}" offline`); } catch (e: any) { pushToast(e?.message ?? "Download failed", "error"); } close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Download class="w-5 h-5 {t.isPinnedAudio ? 'text-[#1db954]' : 'text-[#b3b3b3]'}" />
          <span>{t.isPinnedAudio ? "Downloaded Offline" : "Download / Pin Offline"}</span>
        </button>
        <button onclick={() => { ui.fixMatchTrack = t; close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
          <Wand2 class="w-5 h-5 text-[#b3b3b3]" />
          <span>Fix Match</span>
        </button>
        <button onclick={async () => { try { await api.banItem("track", t.uri, `${t.title} — ${t.artistsDisplay}`); pushToast(`Banned "${t.title}"`); } catch {} close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] text-red-400 cursor-pointer">
          <Ban class="w-5 h-5" />
          <span>Hide / Ban to Trashbin</span>
        </button>
      {/if}
    </div>
  </div>
{/if}
