<script lang="ts">
  import {
    Heart,
    ListMusic,
    MicVocal,
    Pause,
    Play,
    Repeat,
    Repeat1,
    Shuffle,
    SkipBack,
    SkipForward,
    SlidersHorizontal,
    Volume2,
    VolumeX,
    Wand2,
  } from "lucide-svelte";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { ui } from "../../stores/ui.svelte";
  import { formatDuration } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let isBuffering = $derived(snap.status === "buffering");

  let seeking = $state(false);
  let seekPreviewMs = $state(0);

  let displayPos = $derived(seeking ? seekPreviewMs : snap.positionMs);
  let duration = $derived(Math.max(snap.durationMs, 1));
  let pct = $derived(Math.min(100, Math.max(0, (displayPos / duration) * 100)));

  function cycleRepeat() {
    const next =
      snap.repeatMode === "off" ? "all" : snap.repeatMode === "all" ? "one" : "off";
    sendCmd({ type: "setRepeat", mode: next });
  }

  function commitSeek() {
    seeking = false;
    sendCmd({ type: "seek", positionMs: Math.floor(seekPreviewMs) });
  }
</script>

<footer class="h-[80px] bg-black px-4 flex items-center justify-between gap-4 border-t border-white/[0.06] shrink-0">
  <!-- Left: Now Playing Meta -->
  <div class="flex items-center gap-3 w-[30%] min-w-[200px]">
    {#if track}
      <CachedImage src={track.artworkUrl} alt={track.title} className="w-14 h-14" />
      <div class="min-w-0 flex-1">
        <div class="text-sm font-semibold text-white truncate">{track.title}</div>
        <div class="text-xs text-[#b3b3b3] truncate">{track.artistsDisplay}</div>
        {#if snap.audioCodec}
          <div class="text-[10px] text-[#727272] truncate mt-0.5">{snap.audioCodec}</div>
        {/if}
      </div>
      <button
        onclick={() => track && toggleLike(track.uri)}
        class="p-1.5 text-[#b3b3b3] hover:text-white cursor-pointer"
        title={isLiked ? "Remove from Liked Songs" : "Save to Liked Songs"}
      >
        <Heart class="w-4 h-4 {isLiked ? 'text-[#1db954] fill-[#1db954]' : ''}" />
      </button>
      <button
        onclick={() => (ui.fixMatchTrack = track)}
        class="p-1.5 text-[#b3b3b3] hover:text-[#1db954] cursor-pointer"
        title="Rematch / Pick Alternate Audio Source"
      >
        <Wand2 class="w-4 h-4" />
      </button>
    {:else}
      <div class="text-xs text-[#727272]">Nothing playing</div>
    {/if}
  </div>

  <!-- Center: Transport + Scrub -->
  <div class="flex flex-col items-center gap-1.5 w-[40%] max-w-[620px]">
    <div class="flex items-center gap-5">
      <button
        onclick={() => sendCmd({ type: "setShuffle", enabled: !snap.shuffle })}
        class="cursor-pointer transition-colors {snap.shuffle ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
        title="Shuffle"
      >
        <Shuffle class="w-4 h-4" />
      </button>
      <button
        onclick={() => sendCmd({ type: "previous" })}
        class="text-[#b3b3b3] hover:text-white cursor-pointer"
        title="Previous"
      >
        <SkipBack class="w-5 h-5 fill-current" />
      </button>
      <button
        onclick={() => sendCmd({ type: "togglePlayPause" })}
        class="w-9 h-9 rounded-full bg-white text-black flex items-center justify-center hover:scale-105 transition-transform cursor-pointer"
        title={isPlaying ? "Pause (Space)" : "Play (Space)"}
      >
        {#if isBuffering}
          <span class="w-4 h-4 border-2 border-black/30 border-t-black rounded-full animate-spin"></span>
        {:else if isPlaying}
          <Pause class="w-4 h-4 fill-black" />
        {:else}
          <Play class="w-4 h-4 fill-black ml-0.5" />
        {/if}
      </button>
      <button
        onclick={() => sendCmd({ type: "next" })}
        class="text-[#b3b3b3] hover:text-white cursor-pointer"
        title="Next"
      >
        <SkipForward class="w-5 h-5 fill-current" />
      </button>
      <button
        onclick={cycleRepeat}
        class="cursor-pointer transition-colors {snap.repeatMode !== 'off' ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
        title="Repeat: {snap.repeatMode}"
      >
        {#if snap.repeatMode === "one"}
          <Repeat1 class="w-4 h-4" />
        {:else}
          <Repeat class="w-4 h-4" />
        {/if}
      </button>
    </div>

    <div class="w-full flex items-center gap-2.5 text-[11px] font-mono text-[#a7a7a7]">
      <span class="w-9 text-right">{formatDuration(displayPos)}</span>
      <input
        type="range"
        min="0"
        max={duration}
        value={displayPos}
        oninput={(e) => {
          seeking = true;
          seekPreviewMs = Number((e.currentTarget as HTMLInputElement).value);
        }}
        onchange={commitSeek}
        class="sp-range flex-1"
        style="background: linear-gradient(to right, #1db954 0%, #1db954 {pct}%, rgba(255,255,255,0.2) {pct}%, rgba(255,255,255,0.2) 100%);"
      />
      <span class="w-9">{formatDuration(snap.durationMs)}</span>
    </div>
  </div>

  <!-- Right: Lyrics, Queue, EQ, Volume -->
  <div class="flex items-center justify-end gap-2.5 w-[30%] min-w-[200px]">
    <button
      onclick={() => (ui.drawer = ui.drawer === "lyrics" ? "closed" : "lyrics")}
      class="p-1.5 cursor-pointer {ui.drawer === 'lyrics' ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
      title="Synced Lyrics"
    >
      <MicVocal class="w-4 h-4" />
    </button>
    <button
      onclick={() => (ui.drawer = ui.drawer === "queue" ? "closed" : "queue")}
      class="p-1.5 cursor-pointer {ui.drawer === 'queue' ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
      title="Queue"
    >
      <ListMusic class="w-4 h-4" />
    </button>
    <button
      onclick={() => (ui.eqOpen = !ui.eqOpen)}
      class="p-1.5 cursor-pointer {snap.eq.enabled || ui.eqOpen ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
      title="10-Band Equalizer"
    >
      <SlidersHorizontal class="w-4 h-4" />
    </button>
    <button
      onclick={() => sendCmd({ type: "setMute", muted: !snap.muted })}
      class="p-1.5 text-[#b3b3b3] hover:text-white cursor-pointer"
      title={snap.muted ? "Unmute" : "Mute"}
    >
      {#if snap.muted || snap.volume <= 0.001}
        <VolumeX class="w-4 h-4" />
      {:else}
        <Volume2 class="w-4 h-4" />
      {/if}
    </button>
    <input
      type="range"
      min="0"
      max="1"
      step="0.01"
      value={snap.muted ? 0 : snap.volume}
      oninput={(e) => {
        const v = Number((e.currentTarget as HTMLInputElement).value);
        sendCmd({ type: "setMute", muted: false });
        sendCmd({ type: "setVolume", volume: v });
      }}
      class="sp-range w-24"
      style="background: linear-gradient(to right, #ffffff 0%, #ffffff {(snap.muted ? 0 : snap.volume) * 100}%, rgba(255,255,255,0.2) {(snap.muted ? 0 : snap.volume) * 100}%, rgba(255,255,255,0.2) 100%);"
    />
  </div>
</footer>
