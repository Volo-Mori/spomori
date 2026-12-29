<script lang="ts">
  import { ArrowDown, Ban, Download, Heart, ListEnd, ListPlus, Plus, User, Wand2 } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { downloadTrackOffline, library, refreshLibrary, removeDownloadedTrack, toggleLike } from "../../lib/stores/library.svelte";
  import { sendCmd } from "../../lib/stores/player.svelte";
  import { navigate } from "../../lib/stores/router.svelte";
  import { pushToast, ui } from "../../lib/stores/ui.svelte";
  import SafeArt from "../components/SafeArt.svelte";

  let t = $derived(ui.actionSheetTrack);
  let liked = $derived(t ? library.likedUris.has(t.uri) : false);
  let isDl = $derived(t ? library.downloadingUris.has(t.uri) : false);
  let isDone = $derived(t ? (t.isPinnedAudio || library.downloadedUris.has(t.uri)) : false);
  let picking = $state(false);
  let newName = $state("");

  function close() { picking = false; newName = ""; ui.actionSheetTrack = null; }
</script>

{#if t}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={close}>
    <div class="w-full max-h-[82vh] rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white flex flex-col shadow-2xl" onclick={(e) => e.stopPropagation()}>
      <div class="shrink-0 px-4 pt-2.5 pb-3 border-b border-white/10">
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto mb-3"></div>
        <div class="flex items-center gap-3">
          <SafeArt src={t.artworkUrl} videoId={t.matchedVideoId} alt={t.title} className="w-12 h-12" />
          <div class="min-w-0">
            <div class="text-[15px] font-semibold truncate">{t.title}</div>
            <div class="text-[13px] text-[#b3b3b3] truncate">{t.artistsDisplay}</div>
          </div>
        </div>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto px-4 py-1">
        {#if picking}
          <div class="flex gap-2 py-2">
            <input bind:value={newName} placeholder="New playlist name…" class="min-w-0 flex-1 h-10 px-3 rounded-[6px] bg-white/10 text-sm outline-none" />
            <button onclick={async () => { const cur = ui.actionSheetTrack; const nm = newName.trim(); if (!cur || !nm) return; close(); const pl = await api.createLocalPlaylist(nm); await api.addTracksToPlaylist(pl.uri, [cur.uri]); await refreshLibrary(); pushToast(`Added to ${pl.name}`); }} class="h-10 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Create</button>
          </div>
          {#each library.playlists as pl (pl.uri)}
            <button onclick={async () => { const cur = ui.actionSheetTrack; if (!cur) return; close(); await api.addTracksToPlaylist(pl.uri, [cur.uri]); await refreshLibrary(); pushToast(`Added to ${pl.name}`); }} class="w-full h-12 flex items-center gap-3 text-left cursor-pointer">
              <SafeArt src={pl.artworkUrl} alt={pl.name} className="w-10 h-10" />
              <span class="text-[14px] font-medium truncate">{pl.name}</span>
            </button>
          {/each}
        {:else}
          <button onclick={() => { const u = t!.uri; close(); void toggleLike(u); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer"><Heart class="w-5 h-5 {liked ? 'text-[#1db954] fill-[#1db954]' : 'text-[#b3b3b3]'}" /><span>{liked ? "Remove from Liked Songs" : "Like"}</span></button>
          <button onclick={() => (picking = true)} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer"><Plus class="w-5 h-5 text-[#b3b3b3]" /><span>Add to playlist</span></button>
          <button onclick={() => { const cur = t!; close(); void sendCmd({ type: "enqueueEnd", trackUri: cur.uri }); pushToast(`Added "${cur.title}" to queue`); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer"><ListEnd class="w-5 h-5 text-[#b3b3b3]" /><span>Add to Queue</span></button>
          <button onclick={() => { const cur = t!; close(); void sendCmd({ type: "enqueueNext", trackUri: cur.uri }); pushToast(`Playing "${cur.title}" next`); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer"><ListPlus class="w-5 h-5 text-[#b3b3b3]" /><span>Play Next</span></button>
          <button onclick={() => { const cur = t!; const done = isDone; close(); if (done) void removeDownloadedTrack(cur.uri, cur.title); else void downloadTrackOffline(cur.uri, cur.title); }} disabled={isDl} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
            {#if isDl}<span class="w-5 h-5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full animate-spin"></span><span>Downloading…</span>
            {:else if isDone}<span class="w-5 h-5 rounded-full bg-[#1db954] text-black flex items-center justify-center"><ArrowDown class="w-3.5 h-3.5 stroke-[2.5]" /></span><span>Remove offline download</span>
            {:else}<Download class="w-5 h-5 text-[#b3b3b3]" /><span>Download offline</span>{/if}
          </button>
          <button onclick={() => { const u = t!.artists?.[0]?.uri || `name:${t!.artistsDisplay}`; close(); navigate({ view: "artist", uri: u }); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer"><User class="w-5 h-5 text-[#b3b3b3]" /><span>Go to Artist</span></button>
          <button onclick={() => { const cur = t!; close(); ui.fixMatchTrack = cur; }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer"><Wand2 class="w-5 h-5 text-[#b3b3b3]" /><span>Fix Match</span></button>
          <button onclick={() => { const cur = t!; close(); void api.banItem("track", cur.uri, `${cur.title} — ${cur.artistsDisplay}`).then(() => pushToast(`Banned "${cur.title}"`)); }} class="w-full h-12 flex items-center gap-4 text-[15px] text-red-400 cursor-pointer"><Ban class="w-5 h-5" /><span>Hide / Ban to Trashbin</span></button>
        {/if}
      </div>
      <div class="shrink-0 bg-[#1E1E1E]" style="height: max(56px, calc(env(safe-area-inset-bottom) + 8px), calc(var(--safe-bottom, 48px) + 8px));"></div>
    </div>
  </div>
{/if}
