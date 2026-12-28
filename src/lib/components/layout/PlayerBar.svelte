<script lang="ts">
  import {
    Heart,
    ListMusic,
    MicVocal,
    Moon,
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
  import { pushToast, ui } from "../../stores/ui.svelte";
  import { formatDuration } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let isBuffering = $derived(snap.status === "buffering");

  let seeking = $state(false);
  let seekPreviewMs = $state(0);
  let sleepOpen = $state(false);
  let customMinutes = $state("20");
  let editingVol = $state(false);
  let draftVol = $state("85");

  let displayPos = $derived(seeking ? seekPreviewMs : snap.positionMs);
  let duration = $derived(Math.max(snap.durationMs, 1));
  let pct = $derived(Math.min(100, Math.max(0, (displayPos / duration) * 100)));
  let loopAPct = $derived(snap.loopAMs !== null ? Math.min(100, (snap.loopAMs / duration) * 100) : null);
  let loopBPct = $derived(snap.loopBMs !== null ? Math.min(100, (snap.loopBMs / duration) * 100) : null);
  let volPct = $derived(Math.round((snap.muted ? 0 : snap.volume) * 100));

  function cycleRepeat() {
    const next =
      snap.repeatMode === "off" ? "all" : snap.repeatMode === "all" ? "one" : "off";
    sendCmd({ type: "setRepeat", mode: next });
  }

  function commitSeek() {
    seeking = false;
    sendCmd({ type: "seek", positionMs: Math.floor(seekPreviewMs) });
  }

  function commitVolInput() {
    editingVol = false;
    const n = Number(draftVol);
    if (Number.isFinite(n)) {
      const clamped = Math.max(0, Math.min(100, Math.round(n)));
      sendCmd({ type: "setMute", muted: clamped === 0 });
      sendCmd({ type: "setVolume", volume: clamped / 100 });
    }
  }

  function onVolWheel(e: WheelEvent) {
    e.preventDefault();
    const step = e.deltaY < 0 ? 0.01 : -0.01;
    const next = Math.max(0, Math.min(1, snap.volume + step));
    sendCmd({ type: "setMute", muted: false });
    sendCmd({ type: "setVolume", volume: Math.round(next * 100) / 100 });
  }

  function formatSleepRemaining(ms: number | null): string {
    if (ms === null) return "";
    const sec = Math.ceil(ms / 1000);
    const m = Math.floor(sec / 60);
    const s = sec % 60;
    return `${m}:${s.toString().padStart(2, "0")}`;
  }
</script>

<footer class="h-[68px] md:h-[80px] bg-black px-3 md:px-4 flex items-center justify-between gap-2 md:gap-4 border-t border-white/[0.06] shrink-0 relative">
  <!-- Mobile hairline progress bar -->
  <div class="md:hidden absolute top-0 left-0 right-0 h-[2px] bg-white/10 pointer-events-none">
    <div class="h-full bg-[#1db954]" style="width: {pct}%;"></div>
  </div>
  <!-- Left: Now Playing Meta -->
  <div class="flex items-center gap-2.5 md:gap-3 flex-1 md:flex-none md:w-[28%] min-w-0 md:min-w-[190px]">
    {#if track}
      <CachedImage src={track.artworkUrl} alt={track.title} className="w-14 h-14" />
      <div class="min-w-0 flex-1">
        <div class="text-sm font-semibold text-white truncate">{track.title}</div>
        <div class="text-xs text-[#b3b3b3] truncate">{track.artistsDisplay}</div>
        {#if snap.audioCodec}
          <div class="text-[10px] text-[#727272] truncate mt-0.5">
            {snap.audioCodec}
            {#if Math.abs(snap.dsp.speed - 1.0) > 0.01}
              · {snap.dsp.speed.toFixed(2)}x
            {/if}
            {#if snap.dsp.reverbWet > 0.01}
              · Reverb
            {/if}
          </div>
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

  <!-- Center: Transport + A-B Looper + Scrub -->
  <div class="flex flex-col items-center gap-1.5 w-[42%] max-w-[640px]">
    <div class="flex items-center gap-4">
      <button
        onclick={() => sendCmd({ type: "setShuffle", enabled: !snap.shuffle })}
        class="cursor-pointer transition-colors {snap.shuffle ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
        title="Fisher-Yates Shuffle"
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

      <!-- Compact A-B Section Looper -->
      <div class="flex items-center gap-0.5 ml-1 border-l border-white/10 pl-2">
        <button
          onclick={() => {
            sendCmd({ type: "setLoopA", ms: Math.floor(displayPos) });
            pushToast(`Loop A set at ${formatDuration(displayPos)}`);
          }}
          class="px-1.5 py-0.5 rounded text-[10px] font-bold cursor-pointer
            {snap.loopAMs !== null ? 'bg-[#1db954] text-black' : 'bg-[#202020] text-[#a7a7a7] hover:text-white'}"
          title="Set Loop A"
        >
          A
        </button>
        <button
          onclick={() => {
            sendCmd({ type: "setLoopB", ms: Math.floor(displayPos) });
            if (snap.loopAMs !== null && displayPos > snap.loopAMs) {
              pushToast(`Looping ${formatDuration(snap.loopAMs)} → ${formatDuration(displayPos)}`);
            }
          }}
          class="px-1.5 py-0.5 rounded text-[10px] font-bold cursor-pointer
            {snap.loopBMs !== null ? 'bg-[#1db954] text-black' : 'bg-[#202020] text-[#a7a7a7] hover:text-white'}"
          title="Set Loop B"
        >
          B
        </button>
        {#if snap.loopAMs !== null || snap.loopBMs !== null}
          <button
            onclick={() => sendCmd({ type: "clearLoop" })}
            class="px-1 py-0.5 rounded text-[10px] text-[#a7a7a7] hover:text-white cursor-pointer"
            title="Clear A-B Loop"
          >
            ×
          </button>
        {/if}
      </div>
    </div>

    <div class="w-full flex items-center gap-2.5 text-[11px] font-mono text-[#a7a7a7]">
      <span class="w-9 text-right">{formatDuration(displayPos)}</span>
      <div class="relative flex-1 flex items-center">
        {#if loopAPct !== null && loopBPct !== null && loopBPct > loopAPct}
          <div
            class="absolute h-1.5 rounded-full bg-[#1db954]/45 pointer-events-none z-10"
            style="left: {loopAPct}%; width: {loopBPct - loopAPct}%;"
          ></div>
        {/if}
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
          class="sp-range w-full relative z-20"
          style="background: linear-gradient(to right, #1db954 0%, #1db954 {pct}%, rgba(255,255,255,0.2) {pct}%, rgba(255,255,255,0.2) 100%);"
        />
      </div>
      <span class="w-9">{formatDuration(snap.durationMs)}</span>
    </div>
  </div>

  <!-- Right: Sleep Timer, Lyrics, Queue, DSP Studio, Exact Volume % -->
  <div class="flex items-center justify-end gap-2 w-[30%] min-w-[230px]">
    <div class="relative">
      <button
        onclick={() => (sleepOpen = !sleepOpen)}
        class="p-1.5 cursor-pointer flex items-center gap-1 {snap.sleepTimerActive ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
        title="Sleep Timer"
      >
        <Moon class="w-4 h-4" />
        {#if snap.sleepTimerActive}
          <span class="text-[10px] font-mono">
            {snap.sleepTimerEndOfTrack ? "EoT" : formatSleepRemaining(snap.sleepTimerRemainingMs)}
          </span>
        {/if}
      </button>

      {#if sleepOpen}
        <div class="absolute bottom-10 right-0 z-50 w-48 bg-[#181818] border border-white/10 rounded-lg shadow-2xl p-2 space-y-1 text-xs">
          <div class="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#727272]">Sleep Timer (5s fade)</div>
          {#each [15, 30, 45, 60] as m}
            <button
              onclick={() => {
                sendCmd({ type: "setSleepTimer", mode: { kind: "minutes", minutes: m } });
                sleepOpen = false;
                pushToast(`Sleep timer set for ${m}m`);
              }}
              class="w-full text-left px-2 py-1.5 rounded hover:bg-[#282828] text-white cursor-pointer"
            >
              {m} minutes
            </button>
          {/each}
          <button
            onclick={() => {
              sendCmd({ type: "setSleepTimer", mode: { kind: "endOfTrack" } });
              sleepOpen = false;
              pushToast("Will pause at end of track");
            }}
            class="w-full text-left px-2 py-1.5 rounded hover:bg-[#282828] text-white cursor-pointer"
          >
            End of current track
          </button>
          <div class="flex gap-1 pt-1 px-1">
            <input
              type="number"
              min="1"
              max="360"
              bind:value={customMinutes}
              class="w-14 h-7 px-1.5 rounded bg-[#242424] text-white outline-none text-xs"
            />
            <button
              onclick={() => {
                const m = Math.max(1, Math.min(360, Number(customMinutes) || 15));
                sendCmd({ type: "setSleepTimer", mode: { kind: "minutes", minutes: m } });
                sleepOpen = false;
                pushToast(`Sleep timer set for ${m}m`);
              }}
              class="flex-1 h-7 rounded bg-[#1db954] text-black font-bold cursor-pointer"
            >
              Set min
            </button>
          </div>
          {#if snap.sleepTimerActive}
            <button
              onclick={() => {
                sendCmd({ type: "setSleepTimer", mode: { kind: "off" } });
                sleepOpen = false;
              }}
              class="w-full text-left px-2 py-1.5 rounded hover:bg-[#2a1215] text-red-300 cursor-pointer"
            >
              Turn off
            </button>
          {/if}
        </div>
      {/if}
    </div>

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
      class="p-1.5 cursor-pointer {snap.eq.enabled || snap.dsp.preset !== 'normal' || ui.eqOpen ? 'text-[#1db954]' : 'text-[#b3b3b3] hover:text-white'}"
      title="DSP Studio & 10-Band EQ"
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
      onwheel={onVolWheel}
      oninput={(e) => {
        const v = Number((e.currentTarget as HTMLInputElement).value);
        sendCmd({ type: "setMute", muted: false });
        sendCmd({ type: "setVolume", volume: v });
      }}
      class="sp-range w-20"
      style="background: linear-gradient(to right, #ffffff 0%, #ffffff {volPct}%, rgba(255,255,255,0.2) {volPct}%, rgba(255,255,255,0.2) 100%);"
    />
    {#if editingVol}
      <input
        type="number"
        min="0"
        max="100"
        bind:value={draftVol}
        onblur={commitVolInput}
        onkeydown={(e) => {
          if (e.key === "Enter") commitVolInput();
          if (e.key === "Escape") editingVol = false;
        }}
        class="w-10 h-6 px-1 rounded bg-[#242424] text-[10px] font-mono text-white text-right outline-none"
      />
    {:else}
      <button
        onwheel={onVolWheel}
        onclick={() => {
          draftVol = String(volPct);
          editingVol = true;
        }}
        class="w-9 text-right text-[10px] font-mono text-[#a7a7a7] hover:text-white cursor-pointer"
        title="Click to type exact volume % or scroll wheel"
      >
        {volPct}%
      </button>
    {/if}
  </div>
</footer>
