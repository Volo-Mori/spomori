<script lang="ts">
  import type { Snippet } from "svelte";
  import { ListPlus, Trash2 } from "lucide-svelte";
  import { sendCmd } from "../../lib/stores/player.svelte";
  import { pushToast } from "../../lib/stores/ui.svelte";

  let {
    trackUri,
    trackTitle,
    onRemove,
    children,
  }: {
    trackUri: string;
    trackTitle: string;
    onRemove?: () => void;
    children: Snippet;
  } = $props();

  let startX = 0;
  let startY = 0;
  let dx = $state(0);
  let dragging = $state(false);
  let lockedAxis = false;
  let armed = false;

  const QUEUE_THRESHOLD = 64;
  const REMOVE_THRESHOLD = 72;

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  function onTouchStart(e: TouchEvent) {
    const t = e.touches[0];
    if (!t) return;
    startX = t.clientX;
    startY = t.clientY;
    lockedAxis = false;
    armed = false;
    dragging = false;
  }

  function onTouchMove(e: TouchEvent) {
    const t = e.touches[0];
    if (!t) return;
    const rawDx = t.clientX - startX;
    const rawDy = t.clientY - startY;
    if (!lockedAxis) {
      if (Math.abs(rawDy) > 10 && Math.abs(rawDy) >= Math.abs(rawDx)) return;
      if (Math.abs(rawDx) > 10 && Math.abs(rawDx) > Math.abs(rawDy) * 1.4) {
        if (rawDx < 0 && !onRemove) return;
        lockedAxis = true;
        dragging = true;
      } else {
        return;
      }
    }
    if (rawDx > 0) {
      e.preventDefault();
      dx = Math.min(96, rawDx * 0.85);
      if (dx >= QUEUE_THRESHOLD && !armed) { armed = true; haptic(); }
      else if (dx < QUEUE_THRESHOLD) armed = false;
    } else if (rawDx < 0 && onRemove) {
      e.preventDefault();
      dx = Math.max(-108, rawDx * 0.85);
      if (-dx >= REMOVE_THRESHOLD && !armed) { armed = true; haptic(); }
      else if (-dx < REMOVE_THRESHOLD) armed = false;
    } else {
      dx = 0;
    }
  }

  function onTouchEnd() {
    if (lockedAxis && dx >= QUEUE_THRESHOLD) {
      void sendCmd({ type: "enqueueNext", trackUri });
      pushToast(`Added "${trackTitle}" to queue`);
    } else if (lockedAxis && onRemove && -dx >= REMOVE_THRESHOLD) {
      onRemove();
    }
    dx = 0;
    dragging = false;
    lockedAxis = false;
    armed = false;
  }
</script>

<div class="relative overflow-hidden">
  {#if dx > 2}
    <div
      class="absolute inset-y-0 left-0 flex items-center pl-4 text-black transition-opacity"
      style="width: {Math.max(dx + 16, 72)}px; background-color: #1db954; opacity: {Math.min(1, dx / QUEUE_THRESHOLD)};"
      aria-hidden="true"
    >
      <ListPlus class="w-5 h-5 {dx >= QUEUE_THRESHOLD ? 'scale-110' : 'scale-95'} transition-transform" />
    </div>
  {:else if dx < -2 && onRemove}
    <div
      class="absolute inset-y-0 right-0 flex items-center justify-end pr-4 text-white transition-opacity"
      style="width: {Math.max(-dx + 16, 76)}px; background-color: #e53935; opacity: {Math.min(1, -dx / REMOVE_THRESHOLD)};"
      aria-hidden="true"
    >
      <Trash2 class="w-5 h-5 {-dx >= REMOVE_THRESHOLD ? 'scale-110' : 'scale-95'} transition-transform" />
    </div>
  {/if}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="relative bg-[#121212] {dragging ? '' : 'transition-transform duration-200 ease-out'}"
    style="transform: translate3d({dx}px, 0, 0);"
    ontouchstart={onTouchStart}
    ontouchmove={onTouchMove}
    ontouchend={onTouchEnd}
    ontouchcancel={onTouchEnd}
  >
    {@render children()}
  </div>
</div>
