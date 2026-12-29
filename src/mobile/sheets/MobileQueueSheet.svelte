<script lang="ts">
  import { GripVertical, Trash2, X } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { sendCmd } from "../../lib/stores/player.svelte";
  import type { QueueView } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let { open, onclose }: { open: boolean; onclose: () => void } = $props();
  let queue = $state<QueueView | null>(null);
  let dragFromPos = $state<number | null>(null);
  let dragTargetPos = $state<number | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);

  async function refresh() {
    try { queue = await api.getQueueTracks(); } catch {}
  }

  $effect(() => {
    if (!open) return;
    void refresh();
  });

  let upcoming = $derived.by(() => {
    if (!queue) return [];
    const start = queue.currentIndex + 1;
    return queue.entries.slice(start, start + 30).map((entry, i) => ({
      entry,
      pos: i,
      index: start + i,
      track: queue!.tracks[entry.trackUri],
    })).filter((x) => Boolean(x.track));
  });

  function onGripDown(e: PointerEvent, pos: number) {
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragFromPos = pos;
    dragTargetPos = pos;
  }

  function onGripMove(e: PointerEvent) {
    if (dragFromPos === null || !listEl) return;
    e.preventDefault();
    const rows = listEl.querySelectorAll<HTMLElement>("[data-qpos]");
    let best = dragFromPos;
    let bestDist = Infinity;
    for (const r of rows) {
      const rect = r.getBoundingClientRect();
      const dist = Math.abs(e.clientY - (rect.top + rect.height / 2));
      const p = Number(r.dataset.qpos ?? 0);
      if (dist < bestDist) {
        bestDist = dist;
        best = p;
      }
    }
    dragTargetPos = best;
  }

  async function onGripUp() {
    if (dragFromPos !== null && dragTargetPos !== null && dragFromPos !== dragTargetPos && queue) {
      const base = queue.currentIndex + 1;
      await sendCmd({
        type: "reorderQueue",
        fromIndex: base + dragFromPos,
        toIndex: base + dragTargetPos,
      });
      await refresh();
    }
    dragFromPos = null;
    dragTargetPos = null;
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={onclose}>
    <div class="w-full max-h-[75vh] rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white flex flex-col shadow-2xl relative" onclick={(e) => e.stopPropagation()}>
      <div class="shrink-0 px-4 pt-2.5 pb-2 flex items-center justify-between border-b border-white/10">
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto absolute left-1/2 -translate-x-1/2 top-2"></div>
        <h3 class="text-[16px] font-bold pt-2">Queue</h3>
        <div class="flex items-center gap-1 pt-2">
          {#if upcoming.length > 0}
            <button onclick={async () => { await sendCmd({ type: "clearUpNext" }); await refresh(); }} class="h-8 px-2.5 rounded-full bg-white/10 text-[11px] font-semibold flex items-center gap-1 cursor-pointer" aria-label="Clear queue">
              <Trash2 class="w-3.5 h-3.5" /> Clear
            </button>
          {/if}
          <button onclick={onclose} class="w-8 h-8 flex items-center justify-center text-[#b3b3b3] cursor-pointer" aria-label="Close"><X class="w-5 h-5" /></button>
        </div>
      </div>
      <div bind:this={listEl} class="flex-1 min-h-0 overflow-y-auto px-4 py-2 space-y-1.5">
        {#each upcoming as item (item.entry.uid)}
          <div
            data-qpos={item.pos}
            class="w-full flex items-center gap-2 py-1 rounded-[8px] transition-colors {dragFromPos === item.pos ? 'bg-white/10' : dragTargetPos === item.pos && dragFromPos !== null ? 'border-t-2 border-[#1db954]' : ''}"
          >
            <button
              type="button"
              class="w-7 h-10 flex items-center justify-center text-white/45 shrink-0 cursor-grab active:cursor-grabbing"
              style="touch-action: none;"
              onpointerdown={(e) => onGripDown(e, item.pos)}
              onpointermove={onGripMove}
              onpointerup={onGripUp}
              onpointercancel={onGripUp}
              aria-label="Drag to reorder"
            >
              <GripVertical class="w-4 h-4" />
            </button>
            <button onclick={() => { void sendCmd({ type: "jumpToQueueIndex", index: item.index }); onclose(); }} class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer">
              <SafeArt src={item.track.artworkUrl} videoId={item.track.matchedVideoId} alt={item.track.title} className="w-11 h-11" />
              <div class="min-w-0">
                <div class="text-[14px] font-medium truncate">{item.track.title}</div>
                <div class="text-[12px] text-[#b3b3b3] truncate">{item.track.artistsDisplay}</div>
              </div>
            </button>
            <button onclick={async () => { await sendCmd({ type: "removeQueueItem", uid: item.entry.uid }); await refresh(); }} class="w-8 h-8 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="Remove from queue">
              <X class="w-4 h-4" />
            </button>
          </div>
        {:else}
          <div class="py-8 text-center text-sm text-[#b3b3b3]">Queue is empty.</div>
        {/each}
      </div>
      <div class="shrink-0 bg-[#1E1E1E]" style="height: max(56px, calc(env(safe-area-inset-bottom) + 8px), calc(var(--safe-bottom, 48px) + 8px));"></div>
    </div>
  </div>
{/if}
