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
  let bg = $derived(track?.accentHex ? `${track.accentHex}` : "#282828");
  let swipeX = 0;

  function haptic(kind = "light") {
    try { (window as any).SpomoriAndroid?.haptic?.(kind); } catch {}
  }

  function onTouchStart(e: TouchEvent) { swipeX = e.touches[0]?.clientX ?? 0; }
  function onTouchEnd(e: TouchEvent) {
    const dx = (e.changedTouches[0]?.clientX ?? 0) - swipeX;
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
    class="flex md:hidden items-center gap-2.5 mx-2 mb-1.5 h-[56px] px-2.5 rounded-[8px] border-t border-white/[0.08] relative overflow-hidden shrink-0 transition-[background-color,background-image,transform] duration-400 active:scale-[0.985]"
    style="background-color: #282828; background-image: linear-gradient(90deg, {bg}66, {bg}44);"
    ontouchstart={onTouchStart}
    ontouchend={onTouchEnd}
  >
    <button onclick={onexpand} class="flex items-center gap-2.5 min-w-0 flex-1 text-left cursor-pointer" aria-label="Open Now Playing">
      <CachedImage src={track.artworkUrl} alt={track.title} rounded="rounded-[4px]" className="w-10 h-10 shrink-0" />
      <div class="min-w-0 flex-1">
        <div class="text-[13px] font-semibold text-white truncate leading-tight">
          {track.title}<span class="text-white/60 font-normal"> · {track.artistsDisplay}</span>
        </div>
        {#if snap.audioCodec}
          <div class="text-[10px] font-semibold text-[#1db954] tracking-wide truncate mt-0.5 uppercase tabular-nums">{snap.audioCodec}</div>
        {/if}
      </div>
    </button>

    <div class="flex items-center gap-1 shrink-0">
      <button onclick={() => toggleLike(track.uri)} class="w-9 h-9 flex items-center justify-center cursor-pointer" aria-label="Like">
        {#if isLiked}
          <span class="w-5 h-5 rounded-full bg-[#1db954] flex items-center justify-center"><Check class="w-3.5 h-3.5 text-black stroke-[3]" /></span>
        {:else}
          <Heart class="w-5 h-5 text-white/85" />
        {/if}
      </button>
      <button onclick={() => sendCmd({ type: "togglePlayPause" })} class="w-9 h-9 flex items-center justify-center text-white cursor-pointer" aria-label={isPlaying ? "Pause" : "Play"}>
        {#if isPlaying}<Pause class="w-6 h-6 fill-white" />{:else}<Play class="w-6 h-6 fill-white" />{/if}
      </button>
    </div>

    <div class="absolute bottom-0 left-2 right-2 h-[2px] bg-white/20 rounded-full overflow-hidden pointer-events-none">
      <div class="h-full rounded-full {isPlaying ? 'bg-[#1db954]' : 'bg-white'} transition-[width] duration-200" style="width: {pct}%;"></div>
    </div>
  </div>
{/if}
