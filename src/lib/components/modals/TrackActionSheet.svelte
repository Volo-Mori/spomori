<script lang="ts">
  import { Ban, Download, Heart, ListEnd, ListPlus, Wand2 } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { sendCmd } from "../../stores/player.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import CachedImage from "../common/CachedImage.svelte";

  let t = $derived(ui.actionSheetTrack);
  let liked = $derived(t ? library.likedUris.has(t.uri) : false);
  function close() { ui.actionSheetTrack = null; }
</script>

{#if t}
  <div class="fixed inset-0 z-[60] flex items-end bg-black/60" onclick={close} role="presentation">
    <div
      class="w-full rounded-t-2xl bg-[#282828] text-white px-4 pt-2.5"
      style="padding-bottom: max(1.25rem, calc(env(safe-area-inset-bottom) + 0.75rem));"
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => { if (e.key === "Escape") close(); }}
      role="dialog"
      tabindex="-1"
      aria-label="Track options"
    >
      <div class="w-10 h-1 rounded-full bg-white/30 mx-auto mb-4"></div>
      <div class="flex items-center gap-3 pb-3 mb-2 border-b border-white/10">
        <CachedImage src={t.artworkUrl} alt={t.title} className="w-12 h-12 rounded-[4px] shrink-0" />
        <div class="min-w-0">
          <div class="text-[15px] font-semibold truncate">{t.title}</div>
          <div class="text-[13px] text-[#b3b3b3] truncate">{t.artistsDisplay}</div>
        </div>
      </div>

      <button onclick={() => { toggleLike(t.uri); close(); }} class="w-full h-12 flex items-center gap-4 text-[15px] cursor-pointer">
        <Heart class="w-5 h-5 {liked ? 'text-[#1db954] fill-[#1db954]' : 'text-[#b3b3b3]'}" />
        <span>{liked ? "Remove from Liked Songs" : "Like"}</span>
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
    </div>
  </div>
{/if}
