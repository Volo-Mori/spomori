<script lang="ts">
  import { ChevronDown, Heart, Pause, Play, Repeat, Repeat1, Shuffle, SkipBack, SkipForward, SlidersHorizontal, Sparkles } from "lucide-svelte";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { ui } from "../../stores/ui.svelte";
  import { formatDuration } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let { open = false, onclose, onopenCinema }: { open: boolean; onclose: () => void; onopenCinema: () => void } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let duration = $derived(Math.max(snap.durationMs, 1));
  let accent = $derived(track?.accentHex || "#1db954");
  let seeking = $state(false);
  let previewMs = $state(0);
  let pos = $derived(seeking ? previewMs : snap.positionMs);
  let pct = $derived(Math.min(100, Math.max(0, (pos / duration) * 100)));

  function cycleRepeat() {
    const next = snap.repeatMode === "off" ? "all" : snap.repeatMode === "all" ? "one" : "off";
    sendCmd({ type: "setRepeat", mode: next });
  }
</script>

{#if open && track}
  <div
    class="fixed inset-0 z-50 flex flex-col text-white px-5"
    style="padding-top: max(env(safe-area-inset-top), 14px); padding-bottom: max(2.25rem, calc(env(safe-area-inset-bottom) + 1.25rem)); background-color: #121212; background-image: linear-gradient(180deg, {accent}70 0%, #121212 62%, #09090b 100%);"
    role="dialog"
    tabindex="-1"
    aria-label="Now Playing"
  >
    <div class="flex items-center justify-between h-12 shrink-0">
      <button onclick={onclose} class="p-2 -ml-2 text-white/90 cursor-pointer" aria-label="Collapse">
        <ChevronDown class="w-7 h-7" />
      </button>
      <div class="text-center min-w-0">
        <div class="text-[10px] uppercase tracking-[0.18em] text-white/70">Playing Now</div>
        <div class="text-xs font-semibold truncate">{track.albumName || "Spomori"}</div>
      </div>
      <button onclick={() => { onclose(); onopenCinema(); }} class="p-2 -mr-2 text-white/90 cursor-pointer" aria-label="Cinema Mode">
        <Sparkles class="w-5 h-5" />
      </button>
    </div>

    <div class="flex-1 flex items-center justify-center py-4 min-h-0">
      <CachedImage src={track.artworkUrl} alt={track.title} className="w-full max-w-[340px] aspect-square rounded-xl shadow-2xl" />
    </div>

    <div class="flex items-center justify-between gap-3 mb-4">
      <div class="min-w-0 flex-1">
        <div class="text-2xl font-extrabold truncate tracking-tight">{track.title}</div>
        <div class="text-sm text-white/70 truncate mt-0.5">{track.artistsDisplay}</div>
        {#if snap.audioCodec}
          <span class="inline-block mt-1.5 text-[10px] font-semibold uppercase tracking-wider px-2 py-0.5 rounded-full bg-white/15 text-white/90">
            {snap.audioCodec}
          </span>
        {/if}
      </div>
      <button onclick={() => toggleLike(track.uri)} class="p-2 cursor-pointer" aria-label="Like">
        <Heart class="w-7 h-7 {isLiked ? 'text-[#1db954] fill-[#1db954]' : 'text-white/80'}" />
      </button>
    </div>

    <div class="mb-5">
      <input
        type="range"
        min="0"
        max={duration}
        value={pos}
        oninput={(e) => { seeking = true; previewMs = Number((e.currentTarget as HTMLInputElement).value); }}
        onchange={() => { seeking = false; sendCmd({ type: "seek", positionMs: Math.floor(previewMs) }); }}
        class="sp-range w-full"
        style="background: linear-gradient(to right, #fff 0%, #fff {pct}%, rgba(255,255,255,0.28) {pct}%, rgba(255,255,255,0.28) 100%);"
      />
      <div class="flex justify-between text-[11px] font-mono text-white/65 mt-1.5">
        <span>{formatDuration(pos)}</span>
        <span>{formatDuration(snap.durationMs)}</span>
      </div>
    </div>

    <div class="flex items-center justify-between mb-6 px-1">
      <button onclick={() => sendCmd({ type: "setShuffle", enabled: !snap.shuffle })} class="p-2 cursor-pointer {snap.shuffle ? 'text-[#1db954]' : 'text-white/75'}" aria-label="Shuffle">
        <Shuffle class="w-5 h-5" />
      </button>
      <button onclick={() => sendCmd({ type: "previous" })} class="p-2 text-white cursor-pointer" aria-label="Previous">
        <SkipBack class="w-8 h-8 fill-white" />
      </button>
      <button onclick={() => sendCmd({ type: "togglePlayPause" })} class="w-16 h-16 rounded-full bg-white text-black flex items-center justify-center shadow-xl active:scale-95 transition-transform cursor-pointer" aria-label={isPlaying ? "Pause" : "Play"}>
        {#if isPlaying}
          <Pause class="w-7 h-7 fill-black" />
        {:else}
          <Play class="w-7 h-7 fill-black ml-0.5" />
        {/if}
      </button>
      <button onclick={() => sendCmd({ type: "next" })} class="p-2 text-white cursor-pointer" aria-label="Next">
        <SkipForward class="w-8 h-8 fill-white" />
      </button>
      <button onclick={cycleRepeat} class="p-2 cursor-pointer {snap.repeatMode !== 'off' ? 'text-[#1db954]' : 'text-white/75'}" aria-label="Repeat">
        {#if snap.repeatMode === "one"}
          <Repeat1 class="w-5 h-5" />
        {:else}
          <Repeat class="w-5 h-5" />
        {/if}
      </button>
    </div>

    <div class="flex items-center justify-between px-2 text-xs text-white/75">
      <button onclick={() => { ui.eqOpen = true; }} class="flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-white/10 cursor-pointer">
        <SlidersHorizontal class="w-4 h-4" /> EQ / DSP
      </button>
      <button onclick={() => { onclose(); onopenCinema(); }} class="flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-white/10 cursor-pointer">
        Lyrics & FFT
      </button>
    </div>
  </div>
{/if}
