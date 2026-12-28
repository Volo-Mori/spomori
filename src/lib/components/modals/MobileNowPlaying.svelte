<script lang="ts">
  import { ChevronDown, Heart, ListMusic, Maximize2, MoreVertical, Pause, Play, Repeat, Repeat1, Shuffle, SkipBack, SkipForward, SlidersHorizontal } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { ui } from "../../stores/ui.svelte";
  import { formatDuration, type LyricsDoc, type QueueView } from "../../types";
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
  let lyrics = $state<LyricsDoc | null>(null);
  let queueView = $state<QueueView | null>(null);
  let queueOpen = $state(false);
  let artSwipeX = 0;

  $effect(() => {
    const uri = track?.uri;
    if (!open || !uri) return;
    lyrics = null;
    api.getLyrics(uri).then((r) => (lyrics = r)).catch(() => {});
  });

  $effect(() => {
    if (!open || !queueOpen) return;
    api.getQueueTracks().then((q) => (queueView = q)).catch(() => {});
  });

  let upcomingTracks = $derived.by(() => {
    if (!queueView) return [];
    const start = queueView.currentIndex + 1;
    return queueView.entries
      .slice(start, start + 12)
      .map((entry, i) => ({ entry, index: start + i, track: queueView!.tracks[entry.trackUri] }))
      .filter((x) => Boolean(x.track));
  });

  function cycleRepeat() {
    const next = snap.repeatMode === "off" ? "all" : snap.repeatMode === "all" ? "one" : "off";
    sendCmd({ type: "setRepeat", mode: next });
  }

  let activeIdx = $derived.by(() => {
    if (!lyrics?.lines?.length) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (lyrics.lines[i].timeMs <= pos) idx = i;
      else break;
    }
    return idx;
  });
</script>

{#if open && track}
  <div
    class="fixed inset-0 z-50 overflow-y-auto overflow-x-hidden text-white"
    style="padding-top: max(env(safe-area-inset-top), 14px); padding-bottom: max(env(safe-area-inset-bottom), 20px); background-color: #121212; background-image: linear-gradient(180deg, {accent}88 0%, #121212 82%);"
    role="dialog"
    tabindex="-1"
    aria-label="Now Playing"
  >
    <div class="h-12 px-4 flex items-center justify-between">
      <button onclick={onclose} class="w-10 h-10 -ml-2 flex items-center justify-center text-white/90 cursor-pointer" aria-label="Collapse">
        <ChevronDown class="w-7 h-7" />
      </button>
      <div class="text-center min-w-0 px-2">
        <div class="text-[10px] uppercase tracking-widest text-white/70">Playing from</div>
        <div class="text-[12px] font-bold truncate">{track.albumName || "Spomori"}</div>
      </div>
      <button onclick={() => (ui.actionSheetTrack = track)} class="w-10 h-10 -mr-2 flex items-center justify-center text-white/90 cursor-pointer" aria-label="Track options">
        <MoreVertical class="w-5 h-5" />
      </button>
    </div>

    <div
      role="region"
      aria-label="Album artwork"
      class="px-6 my-5"
      ontouchstart={(e) => (artSwipeX = e.touches[0]?.clientX ?? 0)}
      ontouchend={(e) => {
        const dx = (e.changedTouches[0]?.clientX ?? 0) - artSwipeX;
        if (Math.abs(dx) > 55) sendCmd({ type: dx < 0 ? "next" : "previous" });
      }}
    >
      <CachedImage src={track.artworkUrl} alt={track.title} rounded="rounded-[8px]" className="w-full max-w-[360px] mx-auto aspect-square shadow-2xl" />
    </div>

    <div class="px-6 flex items-center justify-between gap-3">
      <div class="min-w-0 flex-1">
        <div class="text-[22px] font-bold truncate leading-tight">{track.title}</div>
        <div class="text-[15px] text-white/75 truncate mt-0.5">{track.artistsDisplay}</div>
      </div>
      <button onclick={() => toggleLike(track.uri)} class="w-10 h-10 -mr-2 flex items-center justify-center shrink-0 cursor-pointer" aria-label="Like">
        <Heart class="w-7 h-7 {isLiked ? 'text-[#1db954] fill-[#1db954]' : 'text-white/85'}" />
      </button>
    </div>

    <div class="px-6 mt-5">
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
      <div class="flex justify-between text-[11px] text-white/65 tabular-nums mt-1.5">
        <span>{formatDuration(pos)}</span>
        <span>{formatDuration(snap.durationMs)}</span>
      </div>
    </div>

    <div class="px-6 mt-4 flex items-center justify-between">
      <button onclick={() => sendCmd({ type: "setShuffle", enabled: !snap.shuffle })} class="p-2 cursor-pointer {snap.shuffle ? 'text-[#1db954]' : 'text-white/80'}" aria-label="Shuffle">
        <Shuffle class="w-[22px] h-[22px]" />
      </button>
      <button onclick={() => sendCmd({ type: "previous" })} class="p-2 text-white cursor-pointer" aria-label="Previous">
        <SkipBack class="w-8 h-8 fill-white" />
      </button>
      <button onclick={() => sendCmd({ type: "togglePlayPause" })} class="w-16 h-16 rounded-full bg-white text-black flex items-center justify-center shadow-xl active:scale-95 transition-transform cursor-pointer" aria-label={isPlaying ? "Pause" : "Play"}>
        {#if isPlaying}<Pause class="w-7 h-7 fill-black" />{:else}<Play class="w-7 h-7 fill-black ml-0.5" />{/if}
      </button>
      <button onclick={() => sendCmd({ type: "next" })} class="p-2 text-white cursor-pointer" aria-label="Next">
        <SkipForward class="w-8 h-8 fill-white" />
      </button>
      <button onclick={cycleRepeat} class="p-2 cursor-pointer {snap.repeatMode !== 'off' ? 'text-[#1db954]' : 'text-white/80'}" aria-label="Repeat">
        {#if snap.repeatMode === "one"}<Repeat1 class="w-[22px] h-[22px]" />{:else}<Repeat class="w-[22px] h-[22px]" />{/if}
      </button>
    </div>

    <div class="px-6 mt-4 flex items-center justify-between text-white/80">
      <div class="flex items-center gap-2">
        <button onclick={() => (ui.eqOpen = true)} class="w-10 h-10 -ml-2 flex items-center justify-center cursor-pointer" aria-label="EQ and DSP">
          <SlidersHorizontal class="w-5 h-5" />
        </button>
        {#if snap.audioCodec}
          <span class="text-[10px] font-semibold uppercase tracking-wider text-white/65 tabular-nums">{snap.audioCodec}</span>
        {/if}
      </div>
      <div class="flex items-center gap-1">
        <button onclick={() => { onclose(); onopenCinema(); }} class="w-10 h-10 flex items-center justify-center cursor-pointer" aria-label="Fullscreen Lyrics and FFT">
          <Maximize2 class="w-5 h-5" />
        </button>
        <button onclick={() => (queueOpen = !queueOpen)} class="w-10 h-10 -mr-2 flex items-center justify-center cursor-pointer" aria-label="Queue">
          <ListMusic class="w-5 h-5 {queueOpen ? 'text-[#1db954]' : ''}" />
        </button>
      </div>
    </div>

    {#if queueOpen && upcomingTracks.length > 0}
      <div class="mx-4 mt-4 rounded-2xl bg-[#282828] p-4 space-y-2">
        <div class="text-[15px] font-bold">Up Next</div>
        {#each upcomingTracks as item (item.entry.uid)}
          <button onclick={() => sendCmd({ type: "jumpToQueueIndex", index: item.index })} class="w-full flex items-center gap-3 py-1 text-left cursor-pointer">
            <CachedImage src={item.track.artworkUrl} alt={item.track.title} rounded="rounded-[4px]" className="w-10 h-10 shrink-0" />
            <div class="min-w-0">
              <div class="text-[14px] font-medium truncate">{item.track.title}</div>
              <div class="text-[12px] text-[#b3b3b3] truncate">{item.track.artistsDisplay}</div>
            </div>
          </button>
        {/each}
      </div>
    {/if}

    <div class="mx-4 mt-6 rounded-2xl p-4" style="background-color: {accent}cc;">
      <div class="flex items-center justify-between mb-3">
        <span class="text-[15px] font-bold text-white">Lyrics</span>
        <button onclick={() => { onclose(); onopenCinema(); }} class="w-8 h-8 rounded-full bg-black/30 flex items-center justify-center cursor-pointer" aria-label="Expand lyrics">
          <Maximize2 class="w-4 h-4" />
        </button>
      </div>
      {#if lyrics?.lines?.length}
        <div class="space-y-2.5 text-[18px] font-bold leading-snug">
          {#each lyrics.lines.slice(Math.max(0, activeIdx - 1), Math.max(5, activeIdx + 5)) as line, i}
            <div class="{Math.max(0, activeIdx - 1) + i === activeIdx ? 'text-white' : 'text-black/65'}">
              {line.text || "♪"}
            </div>
          {/each}
        </div>
      {:else}
        <div class="text-sm text-white/75">Tap expand to search or view lyrics.</div>
      {/if}
    </div>
  </div>
{/if}
