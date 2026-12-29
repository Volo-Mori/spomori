<script lang="ts">
  import {
    BadgeCheck,
    Check,
    ChevronDown,
    Heart,
    ListMusic,
    Maximize2,
    Moon,
    MoreVertical,
    Pause,
    Play,
    Repeat,
    Repeat1,
    Shuffle,
    SkipBack,
    SkipForward,
    SlidersHorizontal,
  } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, toggleLike } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { navigate } from "../../lib/stores/router.svelte";
  import { ui } from "../../lib/stores/ui.svelte";
  import { formatDuration, type LyricsDoc } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let {
    open,
    onclose,
    onopenTuner,
    onopenSleep,
    onopenQueue,
    onopenLyrics,
  }: {
    open: boolean;
    onclose: () => void;
    onopenTuner: () => void;
    onopenSleep: () => void;
    onopenQueue: () => void;
    onopenLyrics: (doc: LyricsDoc | null, accent: string) => void;
  } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let duration = $derived(Math.max(snap.durationMs, 1));
  let seeking = $state(false);
  let previewMs = $state(0);
  let pos = $derived(seeking ? previewMs : snap.positionMs);
  let pct = $derived(Math.min(100, Math.max(0, (pos / duration) * 100)));

  function commitSeek() {
    if (!seeking) return;
    seeking = false;
    void sendCmd({ type: "seek", positionMs: Math.floor(previewMs) });
  }

  $effect(() => {
    const _u = track?.uri;
    if (_u) seeking = false;
  });
  let accent = $derived(track?.accentHex || "#333344");
  let lyrics = $state<LyricsDoc | null>(null);
  let lyricsUri = "";
  let artSwipeX = 0;
  let dragStartY = 0;
  let sheetY = $state(0);
  let artX = $state(0);

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  // Strictly bind lyrics to active trackUri (zero stale lyrics bleed!)
  $effect(() => {
    const uri = track?.uri ?? "";
    if (!open || !uri) return;
    if (uri === lyricsUri) return;
    lyricsUri = uri;
    lyrics = null;
    api.getLyrics(uri).then((r) => {
      if (track?.uri === uri) lyrics = r;
    }).catch(() => {});
  });

  let activeIdx = $derived.by(() => {
    if (!lyrics?.lines?.length) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (lyrics.lines[i].timeMs <= pos) idx = i;
      else break;
    }
    return idx;
  });

  let visibleLyrics = $derived.by(() => {
    if (!lyrics?.lines?.length) return [];
    const start = Math.max(0, activeIdx - 1);
    return lyrics.lines.slice(start, Math.max(start + 6, activeIdx + 5)).map((line, i) => ({
      text: line.text || "♪",
      timeMs: line.timeMs,
      idx: start + i,
    }));
  });

  function openArtist() {
    if (!track) return;
    const u = track.artists?.[0]?.uri || `name:${track.artistsDisplay}`;
    onclose();
    navigate({ view: "artist", uri: u });
  }
</script>

{#if open && track}
  <div
    class="fixed inset-0 z-50 flex flex-col text-white overflow-hidden transition-transform {sheetY > 0 ? 'duration-0 rounded-t-[20px]' : 'duration-200'}"
    style="background-color: #121212; background-image: linear-gradient(180deg, {accent}dd 0%, #121212 72%); transform: translate3d(0, {sheetY}px, 0);"
    role="dialog"
    aria-label="Now Playing"
  >
    <div class="shrink-0" style="height: max(env(safe-area-inset-top), var(--safe-top, 0px), 12px);"></div>

    <div class="flex-1 min-h-0 overflow-y-auto overflow-x-hidden pb-6">
      <!-- Top Context Header (1:1 Spotify 06-now-playing.png) -->
      <div class="h-12 px-4 flex items-center justify-between">
        <button onclick={onclose} class="w-10 h-10 -ml-2 flex items-center justify-center cursor-pointer" aria-label="Collapse">
          <ChevronDown class="w-7 h-7" />
        </button>
        <div class="text-center min-w-0 px-2">
          <div class="text-[10px] uppercase tracking-widest text-white/75">{snap.contextUri?.startsWith("radio:") ? "Playing Radio from" : "Playing from"}</div>
          <div class="text-[12px] font-bold truncate">{snap.contextUri?.startsWith("radio:") ? snap.contextUri.slice(6) : (track.albumName || "Spomori")}</div>
        </div>
        <button onclick={() => (ui.actionSheetTrack = track)} class="w-10 h-10 -mr-2 flex items-center justify-center cursor-pointer" aria-label="Track options">
          <MoreVertical class="w-5 h-5" />
        </button>
      </div>

      <!-- Large crisp SafeArt (swipe L/R skip, swipe down collapse) -->
      <div
        role="region"
        aria-label="Album artwork"
        class="px-6 my-5"
        ontouchstart={(e) => { artSwipeX = e.touches[0]?.clientX ?? 0; dragStartY = e.touches[0]?.clientY ?? 0; }}
        ontouchmove={(e) => {
          const dx = (e.touches[0]?.clientX ?? 0) - artSwipeX;
          const dy = (e.touches[0]?.clientY ?? 0) - dragStartY;
          if (dy > 14 && dy > Math.abs(dx) * 1.2) { sheetY = Math.min(260, dy); artX = 0; }
          else if (Math.abs(dx) > 14 && Math.abs(dx) > Math.abs(dy)) { artX = Math.max(-90, Math.min(90, dx * 0.65)); sheetY = 0; }
        }}
        ontouchend={(e) => {
          const dx = (e.changedTouches[0]?.clientX ?? 0) - artSwipeX;
          const dy = (e.changedTouches[0]?.clientY ?? 0) - dragStartY;
          sheetY = 0; artX = 0;
          if (dy > 90 && Math.abs(dy) > Math.abs(dx) * 1.4) { haptic(); onclose(); }
          else if (Math.abs(dx) > 55) { haptic(); void sendCmd({ type: dx < 0 ? "next" : "previous" }); }
        }}
      >
        <div class="transition-transform duration-150" style="transform: translate3d({artX}px, 0, 0);">
          <SafeArt src={track.artworkUrl} videoId={track.matchedVideoId} alt={track.title} rounded="rounded-[10px]" className="w-full max-w-[356px] mx-auto aspect-square shadow-2xl" />
        </div>
      </div>

      <!-- Title / Clickable Artist / Green Check -->
      <div class="px-6 flex items-center justify-between gap-3">
        <div class="min-w-0 flex-1">
          <div class="text-[22px] font-bold truncate leading-tight">{track.title}</div>
          <button onclick={openArtist} class="text-[15px] text-white/75 truncate block max-w-full text-left mt-0.5 cursor-pointer">{track.artistsDisplay}</button>
        </div>
        <button onclick={() => void toggleLike(track.uri)} class="w-10 h-10 -mr-2 flex items-center justify-center shrink-0 cursor-pointer" aria-label="Like">
          {#if isLiked}
            <span class="w-7 h-7 rounded-full bg-[#1db954] flex items-center justify-center"><Check class="w-4 h-4 text-black stroke-[3]" /></span>
          {:else}
            <Heart class="w-7 h-7 text-white/85" />
          {/if}
        </button>
      </div>

      <!-- Scrubber -->
      <div class="px-6 mt-5">
        <input
          type="range"
          min="0"
          max={duration}
          value={pos}
          oninput={(e) => { seeking = true; previewMs = Number((e.currentTarget as HTMLInputElement).value); }}
          onchange={commitSeek}
          onpointerup={commitSeek}
          ontouchend={commitSeek}
          ontouchcancel={() => { seeking = false; }}
          onblur={() => { seeking = false; }}
          class="sp-range w-full"
          style="background: linear-gradient(to right, #fff 0%, #fff {pct}%, rgba(255,255,255,0.28) {pct}%, rgba(255,255,255,0.28) 100%);"
        />
        <div class="flex justify-between text-[11px] text-white/70 tabular-nums mt-1.5">
          <span>{formatDuration(pos)}</span>
          <span>{formatDuration(snap.durationMs)}</span>
        </div>
      </div>

      <!-- Transport Controls -->
      <div class="px-6 mt-4 flex items-center justify-between">
        <button onclick={() => { haptic(); void sendCmd({ type: "setShuffle", enabled: !snap.shuffle }); }} class="relative p-2 cursor-pointer active:scale-90 transition-transform {snap.shuffle ? 'text-[#1db954]' : 'text-white/85'}" aria-label="Shuffle">
          <Shuffle class="w-[22px] h-[22px]" />
          {#if snap.shuffle}<span class="w-1 h-1 rounded-full bg-[#1db954] absolute bottom-0.5 left-1/2 -translate-x-1/2"></span>{/if}
        </button>
        <button onclick={() => { haptic(); void sendCmd({ type: "previous" }); }} class="p-2 text-white cursor-pointer active:scale-90 transition-transform" aria-label="Previous"><SkipBack class="w-8 h-8 fill-white" /></button>
        <button onclick={() => { haptic(); void sendCmd({ type: "togglePlayPause" }); }} class="w-[64px] h-[64px] rounded-full bg-white text-black flex items-center justify-center shadow-xl active:scale-95 transition-transform cursor-pointer" aria-label={isPlaying ? "Pause" : "Play"}>
          {#if isPlaying}<Pause class="w-7 h-7 fill-black" />{:else}<Play class="w-7 h-7 fill-black ml-0.5" />{/if}
        </button>
        <button onclick={() => { haptic(); void sendCmd({ type: "next" }); }} class="p-2 text-white cursor-pointer active:scale-90 transition-transform" aria-label="Next"><SkipForward class="w-8 h-8 fill-white" /></button>
        <button onclick={() => { haptic(); void sendCmd({ type: "setRepeat", mode: snap.repeatMode === "off" ? "all" : snap.repeatMode === "all" ? "one" : "off" }); }} class="relative p-2 cursor-pointer active:scale-90 transition-transform {snap.repeatMode !== 'off' ? 'text-[#1db954]' : 'text-white/85'}" aria-label="Repeat ({snap.repeatMode})">
          {#if snap.repeatMode === "one"}<Repeat1 class="w-[22px] h-[22px]" />{:else}<Repeat class="w-[22px] h-[22px]" />{/if}
          {#if snap.repeatMode !== "off"}<span class="w-1 h-1 rounded-full bg-[#1db954] absolute bottom-0.5 left-1/2 -translate-x-1/2"></span>{/if}
        </button>
      </div>

      <!-- Bottom Utility Bar (Music Tuner, Sleep Timer, Queue) -->
      <div class="px-6 mt-4 flex items-center justify-between text-white/85">
        <div class="flex items-center gap-2">
          <button onclick={onopenTuner} class="w-10 h-10 -ml-2 flex items-center justify-center cursor-pointer {snap.dsp.preset !== 'normal' || snap.eq.enabled ? 'text-[#1db954]' : ''}" aria-label="Music Tuner">
            <SlidersHorizontal class="w-5 h-5" />
          </button>
          {#if snap.audioCodec}
            <span class="text-[10px] font-semibold uppercase tracking-wider text-white/65 tabular-nums">{snap.audioCodec}</span>
          {/if}
        </div>
        <div class="flex items-center gap-1">
          <button onclick={onopenSleep} class="w-10 h-10 flex items-center justify-center cursor-pointer {snap.sleepTimerActive ? 'text-[#1db954]' : ''}" aria-label="Sleep Timer"><Moon class="w-5 h-5" /></button>
          <button onclick={onopenQueue} class="w-10 h-10 -mr-2 flex items-center justify-center cursor-pointer" aria-label="Queue"><ListMusic class="w-5 h-5" /></button>
        </div>
      </div>

      <!-- Synced Lyrics Card (1:1 Spotify 06-now-playing.png) -->
      <div class="mx-4 mt-5 rounded-[14px] p-4" style="background-color: {accent};">
        <div class="flex items-center justify-between mb-3">
          <div class="text-[15px] font-bold">Lyrics</div>
          <button
            onclick={() => { haptic(); onopenLyrics(lyrics, accent); }}
            class="w-8 h-8 rounded-full bg-black/25 flex items-center justify-center cursor-pointer active:scale-95 transition-transform"
            aria-label="Expand Lyrics"
          >
            <Maximize2 class="w-4 h-4" />
          </button>
        </div>
        {#if visibleLyrics.length > 0}
          <div class="space-y-2.5 text-[18px] font-bold leading-snug">
            {#each visibleLyrics as line (line.idx)}
              <button onclick={() => { haptic(); void sendCmd({ type: "seek", positionMs: line.timeMs }); }} class="block w-full text-left cursor-pointer {line.idx === activeIdx ? 'text-white' : line.idx < activeIdx ? 'text-white/45' : 'text-white/70'}">
                {line.text}
              </button>
            {/each}
          </div>
        {:else}
          <div class="text-sm text-white/80">No synced lyrics yet for this track.</div>
        {/if}
      </div>

      <!-- About the artist Card (1:1 Spotify 06-now-playing-scrolled.png) -->
      <button onclick={openArtist} class="mx-4 mt-4 w-[calc(100%-2rem)] rounded-[14px] bg-[#1e1e1e] overflow-hidden text-left cursor-pointer">
        <div class="h-36 w-full relative overflow-hidden">
          <SafeArt src={track.artworkUrl} videoId={track.matchedVideoId} alt={track.artistsDisplay} rounded="rounded-none" className="w-full h-full" />
          <div class="absolute inset-0 bg-gradient-to-t from-[#1e1e1e] via-transparent to-black/35"></div>
          <span class="absolute top-3 left-3 text-[12px] font-bold text-white drop-shadow">About the artist</span>
        </div>
        <div class="px-4 py-3 flex items-center justify-between gap-2">
          <div class="min-w-0">
            <div class="flex items-center gap-1.5">
              <span class="text-[16px] font-bold truncate">{track.artistsDisplay}</span>
              <BadgeCheck class="w-4 h-4 text-[#1db954] shrink-0" />
            </div>
            <div class="text-[12px] text-[#b3b3b3]">Tap for full artist profile</div>
          </div>
          <span class="h-8 px-4 rounded-full border border-white/35 text-xs font-bold flex items-center shrink-0">View</span>
        </div>
      </button>
    </div>

    <div class="shrink-0 bg-[#121212]/90" style="height: max(env(safe-area-inset-bottom), var(--safe-bottom, 0px));"></div>
  </div>
{/if}
