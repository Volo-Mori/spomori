<script lang="ts">
  import { Check, Heart, Pause, Play } from "lucide-svelte";
  import { library, toggleLike } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import SafeArt from "./SafeArt.svelte";

  let { onexpand }: { onexpand: () => void } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let pct = $derived(Math.min(100, Math.max(0, (snap.positionMs / Math.max(snap.durationMs, 1)) * 100)));
  let tint = $derived(track?.accentHex || "#333333");
  let swipeX = 0;
  let dragX = $state(0);

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  function onStart(e: TouchEvent) { swipeX = e.touches[0]?.clientX ?? 0; dragX = 0; }
  function onMove(e: TouchEvent) {
    const dx = (e.touches[0]?.clientX ?? 0) - swipeX;
    if (Math.abs(dx) > 10) dragX = Math.max(-72, Math.min(72, dx * 0.55));
  }
  function onEnd(e: TouchEvent) {
    const dx = (e.changedTouches[0]?.clientX ?? 0) - swipeX;
    dragX = 0;
    if (Math.abs(dx) > 52) {
      haptic();
      void sendCmd({ type: dx < 0 ? "next" : "previous" });
    }
  }
</script>

{#if track}
  <div
    role="region"
    aria-label="Mini player"
    class="mx-2 mb-1 h-[56px] px-2 rounded-[8px] flex items-center gap-2.5 relative overflow-hidden shadow-[0_8px_24px_rgba(0,0,0,0.55)]"
    style="background-color: #242424; background-image: linear-gradient(90deg, {tint}aa, {tint}77);"
    ontouchstart={onStart}
    ontouchmove={onMove}
    ontouchend={onEnd}
  >
    <button
      onclick={onexpand}
      class="flex items-center gap-2.5 min-w-0 flex-1 text-left cursor-pointer transition-transform duration-150"
      style="transform: translate3d({dragX}px, 0, 0);"
      aria-label="Open Now Playing"
    >
      <SafeArt src={track.artworkUrl} videoId={track.matchedVideoId} alt={track.title} rounded="rounded-[4px]" className="w-[40px] h-[40px]" />
      <div class="min-w-0 flex-1">
        <div class="text-[13px] font-semibold text-white truncate leading-tight">
          {track.title}<span class="text-white/70 font-normal"> · {track.artistsDisplay}</span>
        </div>
        {#if snap.audioCodec}
          <div class="text-[10px] font-semibold text-[#1db954] tracking-wide uppercase truncate mt-0.5 tabular-nums">{snap.audioCodec}</div>
        {/if}
      </div>
    </button>

    <div class="flex items-center gap-0.5 shrink-0">
      <button onclick={() => void toggleLike(track.uri)} class="w-10 h-10 flex items-center justify-center cursor-pointer active:scale-90 transition-transform" aria-label="Like">
        {#if isLiked}
          <span class="w-[22px] h-[22px] rounded-full bg-[#1db954] flex items-center justify-center"><Check class="w-3.5 h-3.5 text-black stroke-[3]" /></span>
        {:else}
          <Heart class="w-[22px] h-[22px] text-white/90" />
        {/if}
      </button>
      <button onclick={() => void sendCmd({ type: "togglePlayPause" })} class="w-10 h-10 flex items-center justify-center text-white cursor-pointer active:scale-90 transition-transform" aria-label={isPlaying ? "Pause" : "Play"}>
        {#if isPlaying}<Pause class="w-6 h-6 fill-white" />{:else}<Play class="w-6 h-6 fill-white" />{/if}
      </button>
    </div>

    <div class="absolute bottom-0 left-2 right-2 h-[2px] bg-white/25 rounded-full overflow-hidden pointer-events-none">
      <div class="h-full rounded-full {isPlaying ? 'bg-white' : 'bg-white/80'} transition-[width] duration-150" style="width: {pct}%;"></div>
    </div>
  </div>
{/if}
