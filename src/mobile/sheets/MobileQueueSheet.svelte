<script lang="ts">
  import { X } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { sendCmd } from "../../lib/stores/player.svelte";
  import type { QueueView } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let { open, onclose }: { open: boolean; onclose: () => void } = $props();
  let queue = $state<QueueView | null>(null);

  $effect(() => {
    if (!open) return;
    api.getQueueTracks().then((q) => (queue = q)).catch(() => {});
  });

  let upcoming = $derived.by(() => {
    if (!queue) return [];
    const start = queue.currentIndex + 1;
    return queue.entries.slice(start, start + 25).map((entry, i) => ({
      entry,
      index: start + i,
      track: queue!.tracks[entry.trackUri],
    })).filter((x) => Boolean(x.track));
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={onclose}>
    <div class="w-full max-h-[75vh] rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white flex flex-col shadow-2xl" onclick={(e) => e.stopPropagation()}>
      <div class="shrink-0 px-4 pt-2.5 pb-2 flex items-center justify-between border-b border-white/10">
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto absolute left-1/2 -translate-x-1/2 top-2"></div>
        <h3 class="text-[16px] font-bold pt-2">Queue</h3>
        <button onclick={onclose} class="w-8 h-8 flex items-center justify-center text-[#b3b3b3] cursor-pointer pt-2" aria-label="Close"><X class="w-5 h-5" /></button>
      </div>
      <div class="flex-1 min-h-0 overflow-y-auto px-4 py-2 space-y-2">
        {#each upcoming as item (item.entry.uid)}
          <button onclick={() => { void sendCmd({ type: "jumpToQueueIndex", index: item.index }); onclose(); }} class="w-full flex items-center gap-3 text-left py-1 cursor-pointer">
            <SafeArt src={item.track.artworkUrl} videoId={item.track.matchedVideoId} alt={item.track.title} className="w-11 h-11" />
            <div class="min-w-0">
              <div class="text-[14px] font-medium truncate">{item.track.title}</div>
              <div class="text-[12px] text-[#b3b3b3] truncate">{item.track.artistsDisplay}</div>
            </div>
          </button>
        {:else}
          <div class="py-8 text-center text-sm text-[#b3b3b3]">Queue is empty.</div>
        {/each}
      </div>
      <div class="shrink-0 bg-[#1E1E1E]" style="height: max(56px, calc(env(safe-area-inset-bottom) + 8px), calc(var(--safe-bottom, 48px) + 8px));"></div>
    </div>
  </div>
{/if}
