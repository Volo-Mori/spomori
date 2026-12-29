<script lang="ts">
  import type { Snippet } from "svelte";
  import { ListPlus } from "lucide-svelte";
  import { sendCmd } from "../../lib/stores/player.svelte";
  import { pushToast } from "../../lib/stores/ui.svelte";

  let { trackUri, trackTitle, children }: { trackUri: string; trackTitle: string; children: Snippet } = $props();

  let startX = 0;
  let startY = 0;
  let dx = $state(0);
  let dragging = $state(false);
  let lockedHorizontal = false;
  let armed = false;

  const THRESHOLD = 64;

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  function onTouchStart(e: TouchEvent) {
    const t = e.touches[0];
    if (!t) return;
    startX = t.clientX;
    startY = t.clientY;
    lockedHorizontal = false;
    armed = false;
    dragging = false;
  }

  function onTouchMove(e: TouchEvent) {
    const t = e.touches[0];
    if (!t) return;
    const rawDx = t.clientX - startX;
    const rawDy = t.clientY - startY;
    if (!lockedHorizontal) {
      if (Math.abs(rawDy) > 10 && Math.abs(rawDy) >= Math.abs(rawDx)) return;
      if (rawDx > 10 && rawDx > Math.abs(rawDy) * 1.4) {
        lockedHorizontal = true;
        dragging = true;
      } else {
        return;
      }
    }
    if (rawDx > 0) {
      e.preventDefault();
      dx = Math.min(96, rawDx * 0.85);
      if (dx >= THRESHOLD && !armed) {
        armed = true;
        haptic();
      } else if (dx < THRESHOLD) {
        armed = false;
      }
    } else {
      dx = 0;
    }
  }

  function onTouchEnd() {
    if (lockedHorizontal && dx >= THRESHOLD) {
      void sendCmd({ type: "enqueueNext", trackUri });
      pushToast(`Added "${trackTitle}" to queue`);
    }
    dx = 0;
    dragging = false;
    lockedHorizontal = false;
    armed = false;
  }
</script>

<div class="relative overflow-hidden">
  {#if dx > 2}
    <div
      class="absolute inset-y-0 left-0 flex items-center pl-4 text-black transition-opacity"
      style="width: {Math.max(dx + 16, 72)}px; background-color: #1db954; opacity: {Math.min(1, dx / THRESHOLD)};"
      aria-hidden="true"
    >
      <ListPlus class="w-5 h-5 {dx >= THRESHOLD ? 'scale-110' : 'scale-95'} transition-transform" />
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
