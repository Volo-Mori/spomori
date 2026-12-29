<script lang="ts">
  import { Check, Heart, Pause, Play } from "lucide-svelte";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import CachedImage from "../common/CachedImage.svelte";

  let { onexpand }: { onexpand: () => void } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let pct = $derived(Math.min(100, Math.max(0, (snap.positionMs / Math.max(snap.durationMs, 1)) * 100)));
  let bg = $derived(track?.accentHex ? `${track.accentHex}` : "#1c1c22");
  let swipeX = 0;
  let dragX = $state(0);

  function haptic(kind = "light") {
    try { (window as any).SpomoriAndroid?.haptic?.(kind); } catch {}
  }

  function onTouchStart(e: TouchEvent) { swipeX = e.touches[0]?.clientX ?? 0; dragX = 0; }
  function onTouchMove(e: TouchEvent) {
    const dx = (e.touches[0]?.clientX ?? 0) - swipeX;
    if (Math.abs(dx) > 10) dragX = Math.max(-72, Math.min(72, dx * 0.55));
  }
  function onTouchEnd(e: TouchEvent) {
    const dx = (e.changedTouches[0]?.clientX ?? 0) - swipeX;
    dragX = 0;
    if (Math.abs(dx) > 50) {
      haptic("light");
      sendCmd({ type: dx < 0 ? "next" : "previous" });
    }
  }
</script>

{#if track}
  <div
    role="region"
    aria-label="Mini player"
    class="glass-surface flex md:hidden items-center gap-2.5 mx-2 mb-1.5 h-[58px] px-2.5 rounded-[12px] border border-white/[0.09] shadow-[0_8px_28px_rgba(0,0,0,0.55)] relative overflow-hidden shrink-0 transition-[background-color,background-image,transform] duration-400 active:scale-[0.985]"
    style="background-color: rgba(22, 22, 26, 0.78); background-image: linear-gradient(100deg, {bg}66, {bg}2e 65%, rgba(20,20,24,0.45));"
    ontouchstart={onTouchStart}
    ontouchmove={onTouchMove}
    ontouchend={onTouchEnd}
  >
    <button
      onclick={onexpand}
      class="flex items-center gap-2.5 min-w-0 flex-1 text-left cursor-pointer transition-transform duration-150"
      style="transform: translate3d({dragX}px, 0, 0);"
      aria-label="Open Now Playing"
    >
      <CachedImage src={track.artworkUrl} alt={track.title} rounded="rounded-[6px]" className="w-10 h-10 shrink-0 shadow-md" />
      <div class="min-w-0 flex-1">
        <div class="text-[13px] font-semibold tracking-[-0.01em] text-white truncate leading-tight">
          {track.title}<span class="text-white/60 font-normal"> · {track.artistsDisplay}</span>
        </div>
        {#if snap.audioCodec}
          <div class="text-[10px] font-semibold text-[#1db954] tracking-[0.06em] truncate mt-0.5 uppercase tabular-nums">{snap.audioCodec}</div>
        {/if}
      </div>
    </button>

    <div class="flex items-center gap-1 shrink-0">
      <button onclick={() => toggleLike(track.uri)} class="w-9 h-9 flex items-center justify-center cursor-pointer active:scale-90 transition-transform" aria-label="Like">
        {#if isLiked}
          <span class="w-5 h-5 rounded-full bg-[#1db954] flex items-center justify-center shadow-[0_0_10px_rgba(29,185,84,0.5)]"><Check class="w-3.5 h-3.5 text-black stroke-[3]" /></span>
        {:else}
          <Heart class="w-5 h-5 text-white/85" />
        {/if}
      </button>
      <button onclick={() => sendCmd({ type: "togglePlayPause" })} class="w-9 h-9 flex items-center justify-center text-white cursor-pointer active:scale-90 transition-transform" aria-label={isPlaying ? "Pause" : "Play"}>
        {#if isPlaying}<Pause class="w-6 h-6 fill-white" />{:else}<Play class="w-6 h-6 fill-white" />{/if}
      </button>
    </div>

    <div class="absolute bottom-0 left-2 right-2 h-[2.5px] bg-white/15 rounded-full overflow-hidden pointer-events-none">
      <div class="h-full rounded-full {isPlaying ? 'bg-[#1db954] shadow-[0_0_8px_rgba(29,185,84,0.85)]' : 'bg-white'} transition-[width] duration-200" style="width: {pct}%;"></div>
    </div>
  </div>
{/if}
