<script lang="ts">
  import { Check, ChevronDown, Heart, ListMusic, Maximize2, Moon, MoreVertical, Pause, Play, Repeat, Repeat1, Shuffle, SkipBack, SkipForward, SlidersHorizontal } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library, toggleLike } from "../../stores/library.svelte";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { navigate } from "../../stores/router.svelte";
  import { ui } from "../../stores/ui.svelte";
  import { formatDuration, type LyricsDoc, type QueueView } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let { open = false, onclose, onopenCinema }: { open: boolean; onclose: () => void; onopenCinema: () => void } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
  let isLiked = $derived(track ? library.likedUris.has(track.uri) : false);
  let isPlaying = $derived(snap.status === "playing");
  let duration = $derived(Math.max(snap.durationMs, 1));
  let artAccent = $state<string | null>(null);
  let accent = $derived(artAccent || track?.accentHex || "#3b3564");
  let seeking = $state(false);
  let previewMs = $state(0);
  let pos = $derived(seeking ? previewMs : snap.positionMs);
  let pct = $derived(Math.min(100, Math.max(0, (pos / duration) * 100)));
  let lyrics = $state<LyricsDoc | null>(null);
  let queueView = $state<QueueView | null>(null);
  let queueOpen = $state(false);
  let sleepOpen = $state(false);
  let selectedSleep = $state<string>("off");
  let artSwipeX = 0;
  let collapseStartY = 0;
  let artDragX = $state(0);
  let sheetDragY = $state(0);

  function haptic(kind = "light") {
    try { (window as any).SpomoriAndroid?.haptic?.(kind); } catch {}
  }

  $effect(() => {
    const src = track?.artworkUrl;
    if (!open || !src || typeof Image === "undefined") { artAccent = null; return; }
    let cancelled = false;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      if (cancelled) return;
      try {
        const c = document.createElement("canvas");
        c.width = 8; c.height = 8;
        const ctx = c.getContext("2d");
        if (!ctx) return;
        ctx.drawImage(img, 0, 0, 8, 8);
        const d = ctx.getImageData(0, 0, 8, 8).data;
        let r = 0, g = 0, b = 0, n = 0;
        for (let i = 0; i < d.length; i += 4) { r += d[i]; g += d[i + 1]; b += d[i + 2]; n++; }
        if (n > 0) {
          const clamp = (v: number) => Math.max(24, Math.min(155, Math.round((v / n) * 0.72)));
          artAccent = `rgb(${clamp(r)}, ${clamp(g)}, ${clamp(b)})`;
        }
      } catch { if (!cancelled) artAccent = null; }
    };
    img.onerror = () => { if (!cancelled) artAccent = null; };
    img.src = src;
    return () => { cancelled = true; };
  });

  $effect(() => {
    const uri = track?.uri;
    if (!open || !uri) return;
    let cancelled = false;
    lyrics = null;
    api.getLyrics(uri).then((r) => {
      if (!cancelled) lyrics = r;
    }).catch(() => {});
    return () => { cancelled = true; };
  });

  $effect(() => {
    if (!open || !queueOpen) return;
    let cancelled = false;
    api.getQueueTracks().then((q) => {
      if (!cancelled) queueView = q;
    }).catch(() => {});
    return () => { cancelled = true; };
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

  let visibleLyrics = $derived.by(() => {
    if (!lyrics?.lines?.length) return [];
    const start = Math.max(0, activeIdx - 1);
    return lyrics.lines.slice(start, Math.max(start + 6, activeIdx + 5)).map((line, i) => ({
      text: line.text || "♪",
      idx: start + i,
    }));
  });
</script>

{#if open && track}
  <div
    class="sheet-enter fixed inset-0 z-50 flex flex-col text-white overflow-hidden {sheetDragY > 0 ? 'rounded-t-[24px]' : ''} transition-[transform,border-radius] {sheetDragY > 0 ? 'duration-0' : 'duration-200'}"
    style="background-color: #121212; background-image: linear-gradient(180deg, {accent} 0%, #121212 72%); transform: translate3d(0, {sheetDragY}px, 0);"
    role="dialog"
    tabindex="-1"
    aria-label="Now Playing"
  >
    <!-- Pinned non-scrolling safe-area top scrim so scrolling never hits the status clock -->
    <div class="shrink-0 relative z-10" style="height: max(env(safe-area-inset-top), var(--safe-top, 0px), 16px);"></div>
    <div
      class="flex-1 min-h-0 overflow-y-auto overflow-x-hidden pb-6 relative z-10"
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
      ontouchstart={(e) => {
        artSwipeX = e.touches[0]?.clientX ?? 0;
        collapseStartY = e.touches[0]?.clientY ?? 0;
        artDragX = 0;
        sheetDragY = 0;
      }}
      ontouchmove={(e) => {
        const dx = (e.touches[0]?.clientX ?? 0) - artSwipeX;
        const dy = (e.touches[0]?.clientY ?? 0) - collapseStartY;
        if (dy > 12 && dy > Math.abs(dx) * 1.2) {
          sheetDragY = Math.min(260, dy);
          artDragX = 0;
        } else if (Math.abs(dx) > 12 && Math.abs(dx) > Math.abs(dy)) {
          artDragX = Math.max(-90, Math.min(90, dx * 0.65));
          sheetDragY = 0;
        }
      }}
      ontouchend={(e) => {
        const dx = (e.changedTouches[0]?.clientX ?? 0) - artSwipeX;
        const dy = (e.changedTouches[0]?.clientY ?? 0) - collapseStartY;
        sheetDragY = 0;
        artDragX = 0;
        if (dy > 90 && Math.abs(dy) > Math.abs(dx) * 1.4) {
          haptic("light");
          onclose();
        } else if (Math.abs(dx) > 55) {
          haptic("light");
          sendCmd({ type: dx < 0 ? "next" : "previous" });
        }
      }}
    >
      <div
        class="transition-transform duration-300 ease-[cubic-bezier(0.22,1,0.36,1)]"
        style="transform: translate3d({artDragX}px, 0, 0) scale({isPlaying ? 1 : 0.91});"
      >
        <CachedImage src={track.artworkUrl} alt={track.title} rounded="rounded-[14px]" className="w-full max-w-[360px] mx-auto aspect-square shadow-[0_24px_60px_rgba(0,0,0,0.65)]" />
      </div>
    </div>

    <div class="px-6 flex items-center justify-between gap-3">
      <div class="min-w-0 flex-1">
        <div class="text-[22px] font-bold truncate leading-tight">{track.title}</div>
        <button
          onclick={() => {
            const artistUri = track.artists?.[0]?.uri || `name:${track.artistsDisplay}`;
            onclose();
            navigate({ view: "artist", uri: artistUri });
          }}
          class="text-[15px] text-white/75 hover:text-white truncate mt-0.5 block text-left cursor-pointer"
        >
          {track.artistsDisplay}
        </button>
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
        <button onclick={() => { sleepOpen = !sleepOpen; queueOpen = false; }} class="w-10 h-10 flex items-center justify-center cursor-pointer" aria-label="Sleep Timer">
          <Moon class="w-5 h-5 {snap.sleepTimerActive || sleepOpen ? 'text-[#1db954]' : ''}" />
        </button>
        <button onclick={() => { onclose(); onopenCinema(); }} class="w-10 h-10 flex items-center justify-center cursor-pointer" aria-label="Fullscreen Lyrics and FFT">
          <Maximize2 class="w-5 h-5" />
        </button>
        <button onclick={() => { queueOpen = !queueOpen; sleepOpen = false; }} class="w-10 h-10 -mr-2 flex items-center justify-center cursor-pointer" aria-label="Queue">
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

    <div class="glass-surface mx-4 mt-6 rounded-[18px] p-4 border border-white/10 shadow-xl" style="background-color: rgba(255,255,255,0.06); background-image: linear-gradient(145deg, {accent}88, rgba(20,20,24,0.45));">
      <div class="flex items-center justify-between mb-3">
        <span class="text-[15px] font-bold text-white">Lyrics</span>
        <button onclick={() => { onclose(); onopenCinema(); }} class="w-8 h-8 rounded-full bg-black/30 flex items-center justify-center cursor-pointer" aria-label="Expand lyrics">
          <Maximize2 class="w-4 h-4" />
        </button>
      </div>
      {#if visibleLyrics.length > 0}
        <div class="space-y-2.5 text-[18px] font-bold leading-snug">
          {#each visibleLyrics as line (line.idx)}
            <button
              onclick={() => {
                const target = lyrics?.lines[line.idx];
                if (target) { haptic("light"); sendCmd({ type: "seek", positionMs: target.timeMs }); }
              }}
              class="block w-full text-left cursor-pointer {line.idx === activeIdx ? 'text-white' : line.idx < activeIdx ? 'text-white/45' : 'text-white/70'}"
            >
              {line.text}
            </button>
          {/each}
        </div>
      {:else}
        <div class="text-sm text-white/80">Tap expand to search or view lyrics.</div>
      {/if}
    </div>

    <!-- About the artist card (1:1 Spotify Now Playing) -->
    <button
      onclick={() => {
        const artistUri = track.artists?.[0]?.uri || `name:${track.artistsDisplay}`;
        onclose();
        navigate({ view: "artist", uri: artistUri });
      }}
      class="mx-4 mt-4 w-[calc(100%-2rem)] rounded-[14px] bg-[#1E1E1E] border border-white/[0.06] overflow-hidden text-left cursor-pointer active:scale-[0.985] transition-transform"
    >
      {#if track.artworkUrl}
        <div class="h-32 w-full overflow-hidden relative">
          <img src={track.artworkUrl} alt={track.artistsDisplay} class="w-full h-full object-cover opacity-80" />
          <div class="absolute inset-0 bg-gradient-to-t from-[#1E1E1E] via-transparent to-black/30"></div>
          <span class="absolute top-3 left-3 text-[11px] font-bold text-white drop-shadow">About the artist</span>
        </div>
      {/if}
      <div class="px-4 py-3 flex items-center justify-between gap-2">
        <div class="min-w-0">
          <div class="text-[16px] font-bold text-white truncate">{track.artistsDisplay}</div>
          <div class="text-[12px] text-[#b3b3b3]">Tap to open full artist profile</div>
        </div>
        <span class="h-7 px-3 rounded-full border border-white/35 text-[11px] font-bold text-white flex items-center shrink-0">View</span>
      </div>
    </button>
    </div>
    <!-- Pinned bottom nav scrim so Samsung 3-button icons never collide with Lyrics text -->
    <div class="shrink-0 bg-[#121212]/90" style="height: max(env(safe-area-inset-bottom), var(--safe-bottom, 0px));"></div>
  </div>

  {#if sleepOpen}
    <div
      class="fixed inset-0 z-[60] flex items-end bg-black/60"
      role="presentation"
      onclick={(e) => { if (e.target === e.currentTarget) sleepOpen = false; }}
    >
      <div
        class="w-full rounded-t-[20px] bg-[#1E1E1E] border-t border-white/[0.08] px-4 pt-2.5 text-white shadow-2xl"
        style="padding-bottom: max(env(safe-area-inset-bottom), var(--safe-bottom, 0px), 16px);"
        role="dialog"
        aria-label="Sleep Timer"
      >
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto mb-3"></div>
        <div class="text-[16px] font-bold text-center mb-3">Sleep Timer</div>
        <div class="space-y-1">
          {#each [
            { id: "15", label: "15 min", mode: { kind: "minutes" as const, minutes: 15 } },
            { id: "30", label: "30 min", mode: { kind: "minutes" as const, minutes: 30 } },
            { id: "45", label: "45 min", mode: { kind: "minutes" as const, minutes: 45 } },
            { id: "60", label: "60 min", mode: { kind: "minutes" as const, minutes: 60 } },
            { id: "end", label: "End of track", mode: { kind: "endOfTrack" as const } },
            { id: "off", label: "Turn off", mode: { kind: "off" as const } },
          ] as opt (opt.id)}
            <button
              onclick={() => {
                haptic("light");
                selectedSleep = opt.id;
                sendCmd({ type: "setSleepTimer", mode: opt.mode });
                sleepOpen = false;
              }}
              class="w-full h-12 px-3 rounded-[10px] flex items-center justify-between text-[15px] font-medium active:scale-[0.98] transition-transform duration-100 cursor-pointer {opt.id !== 'off' && snap.sleepTimerActive && selectedSleep === opt.id ? 'text-[#1db954] bg-white/[0.06]' : opt.id === 'off' ? 'text-white/75' : 'text-white'}"
            >
              <span class="tabular-nums">{opt.label}</span>
              {#if opt.id !== "off" && snap.sleepTimerActive && selectedSleep === opt.id}
                <Check class="w-4 h-4 text-[#1db954]" />
              {/if}
            </button>
          {/each}
        </div>
      </div>
    </div>
  {/if}
{/if}
