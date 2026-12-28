<script lang="ts">
  import { Heart, Pause, Play } from "lucide-svelte";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import CachedImage from "../common/CachedImage.svelte";

  let { onexpand }: { onexpand: () => void } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let pct = $derived(Math.min(100, Math.max(0, (snap.positionMs / Math.max(snap.durationMs, 1)) * 100)));
  let bg = $derived(track?.accentHex ? `${track.accentHex}44` : "#242429");
</script>

{#if track}
  <div
    class="flex md:hidden items-center gap-2.5 mx-2 mb-1.5 h-14 px-2.5 rounded-lg relative overflow-hidden shrink-0 ring-1 ring-white/10"
    style="background-color: {bg};"
  >
    <button
      onclick={onexpand}
      class="flex items-center gap-2.5 min-w-0 flex-1 text-left cursor-pointer"
      aria-label="Open Now Playing"
    >
      <CachedImage src={track.artworkUrl} alt={track.title} className="w-10 h-10 rounded-md shrink-0" />
      <div class="min-w-0 flex-1">
        <div class="text-[13px] font-semibold text-white truncate leading-tight">{track.title}</div>
        <div class="text-[11px] text-white/70 truncate mt-0.5">{track.artistsDisplay}</div>
      </div>
    </button>

    <button
      onclick={() => toggleLike(track.uri)}
      class="p-2 text-white/80 cursor-pointer shrink-0"
      aria-label="Like"
    >
      <Heart class="w-5 h-5 {isLiked ? 'text-[#1db954] fill-[#1db954]' : ''}" />
    </button>

    <button
      onclick={() => sendCmd({ type: "togglePlayPause" })}
      class="p-2 text-white cursor-pointer shrink-0"
      aria-label={isPlaying ? "Pause" : "Play"}
    >
      {#if isPlaying}
        <Pause class="w-6 h-6 fill-white" />
      {:else}
        <Play class="w-6 h-6 fill-white" />
      {/if}
    </button>

    <div class="absolute bottom-0 left-2 right-2 h-[2px] bg-white/20 rounded-full overflow-hidden pointer-events-none">
      <div class="h-full bg-white" style="width: {pct}%;"></div>
    </div>
  </div>
{/if}
