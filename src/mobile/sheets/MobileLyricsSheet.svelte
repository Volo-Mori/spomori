<script lang="ts">
  import { ChevronDown, Pause, Play, Share2 } from "lucide-svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { pushToast } from "../../lib/stores/ui.svelte";
  import { formatDuration, type LyricsDoc } from "../../lib/types";

  let {
    open,
    onclose,
    lyrics,
    accent = "#2d2d3a",
  }: {
    open: boolean;
    onclose: () => void;
    lyrics: LyricsDoc | null;
    accent?: string;
  } = $props();

  let snap = $derived(player.snapshot);
  let track = $derived(snap.currentTrack);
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

  let scroller = $state<HTMLDivElement | null>(null);
  let userPausedAuto = $state(false);
  let pauseTimer: ReturnType<typeof setTimeout> | null = null;
  let shareMode = $state(false);
  let selectedIdxs = $state<number[]>([]);

  let lines = $derived.by(() => {
    if (lyrics?.lines?.length) return lyrics.lines;
    if (lyrics?.plainLyrics) {
      return lyrics.plainLyrics
        .split("\n")
        .map((text, i) => ({ timeMs: i * -1 - 1, text }));
    }
    return [];
  });

  let isSynced = $derived(Boolean(lyrics?.synced && lyrics?.lines?.length));

  let activeIdx = $derived.by(() => {
    if (!isSynced || !lyrics?.lines?.length) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (lyrics.lines[i].timeMs <= pos) idx = i;
      else break;
    }
    return idx;
  });

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  function scrollToActive(smooth = true) {
    if (!scroller || activeIdx < 0) return;
    const el = scroller.querySelector<HTMLElement>(`[data-lidx="${activeIdx}"]`);
    if (el) {
      el.scrollIntoView({ behavior: smooth ? "smooth" : "auto", block: "center" });
    }
  }

  $effect(() => {
    const _idx = activeIdx;
    if (!open || !isSynced || userPausedAuto || shareMode || _idx < 0) return;
    scrollToActive(true);
  });

  $effect(() => {
    if (!open) {
      shareMode = false;
      selectedIdxs = [];
      userPausedAuto = false;
    }
  });

  function pauseAutoScroll() {
    userPausedAuto = true;
    if (pauseTimer) clearTimeout(pauseTimer);
    pauseTimer = setTimeout(() => {
      userPausedAuto = false;
    }, 4000);
  }

  function onLineTap(idx: number, timeMs: number) {
    haptic();
    if (shareMode) {
      if (selectedIdxs.includes(idx)) {
        selectedIdxs = selectedIdxs.filter((i) => i !== idx);
      } else if (selectedIdxs.length < 4) {
        selectedIdxs = [...selectedIdxs, idx].sort((a, b) => a - b);
      } else {
        pushToast("Select up to 4 lines to share", "info");
      }
      return;
    }
    if (isSynced && timeMs >= 0) {
      void sendCmd({ type: "seek", positionMs: timeMs });
    }
  }

  function toggleShareMode() {
    shareMode = !shareMode;
    if (shareMode && activeIdx >= 0) {
      selectedIdxs = [activeIdx];
    } else if (!shareMode) {
      selectedIdxs = [];
    }
  }

  async function shareSelected() {
    if (!track || selectedIdxs.length === 0) return;
    const quote = selectedIdxs
      .map((i) => lines[i]?.text)
      .filter(Boolean)
      .join("\n");
    const payload = `"${quote}"\n\n— ${track.title} · ${track.artistsDisplay}\nvia Spomori`;
    const bridge = (window as unknown as {
      SpomoriAndroid?: { shareText?: (title: string, text: string) => void };
    }).SpomoriAndroid;
    if (bridge?.shareText) {
      bridge.shareText(track.title, payload);
      shareMode = false;
      selectedIdxs = [];
      return;
    }
    try {
      await navigator.clipboard.writeText(payload);
      pushToast("Lyric quote copied");
    } catch {
      pushToast("Unable to share lyric", "error");
    }
    shareMode = false;
    selectedIdxs = [];
  }
</script>

{#if open && track}
  <div
    class="fixed inset-0 z-[70] flex flex-col text-white overflow-hidden bg-[#121212]"
    style="background-color: #121212; background-image: linear-gradient(180deg, {accent} 0%, #171719 55%, #121212 100%);"
    role="dialog"
    aria-label="Full Screen Lyrics"
  >
    <div class="shrink-0" style="height: max(env(safe-area-inset-top), var(--safe-top, 0px), 12px);"></div>

    <div class="shrink-0 h-14 px-4 flex items-center justify-between gap-2">
      <button onclick={onclose} class="w-10 h-10 -ml-2 flex items-center justify-center cursor-pointer" aria-label="Close Lyrics">
        <ChevronDown class="w-7 h-7" />
      </button>
      <div class="min-w-0 flex-1 text-center">
        <div class="text-[14px] font-bold truncate">{track.title}</div>
        <div class="text-[11px] text-white/75 truncate">{track.artistsDisplay}</div>
      </div>
      <button
        onclick={toggleShareMode}
        class="h-8 px-3 rounded-full text-[12px] font-bold flex items-center gap-1 cursor-pointer shrink-0 {shareMode ? 'bg-white text-black' : 'bg-black/30 text-white'}"
      >
        <Share2 class="w-3.5 h-3.5" /> {shareMode ? "Cancel" : "Share"}
      </button>
    </div>

    <div class="relative flex-1 min-h-0">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        bind:this={scroller}
        onwheel={pauseAutoScroll}
        ontouchmove={pauseAutoScroll}
        class="h-full overflow-y-auto px-6 py-8 space-y-5"
      >
        {#if lines.length > 0}
          {#each lines as line, idx (idx)}
            <button
              data-lidx={idx}
              onclick={() => onLineTap(idx, line.timeMs)}
              class="block w-full text-left text-[24px] leading-snug font-extrabold transition-all cursor-pointer rounded-[10px] {shareMode ? 'px-3 py-1.5 -mx-3' : ''} {selectedIdxs.includes(idx) ? 'bg-white text-black' : isSynced && idx === activeIdx ? 'text-white scale-[1.01]' : isSynced && idx < activeIdx ? 'text-white/50' : 'text-white/75'}"
            >
              {line.text || "♪"}
            </button>
          {/each}
          <div class="h-16"></div>
        {:else}
          <div class="h-full flex items-center justify-center text-center text-white/80 text-[16px]">
            No lyrics available for this track yet.
          </div>
        {/if}
      </div>

      {#if userPausedAuto && isSynced && !shareMode}
        <button
          onclick={() => { userPausedAuto = false; scrollToActive(true); }}
          class="absolute bottom-4 right-5 h-9 px-4 rounded-full bg-white text-black text-xs font-bold shadow-xl cursor-pointer"
        >
          Sync
        </button>
      {/if}

      {#if shareMode && selectedIdxs.length > 0}
        <div class="absolute bottom-4 left-0 right-0 flex justify-center">
          <button
            onclick={() => void shareSelected()}
            class="h-11 px-6 rounded-full bg-[#1db954] text-black text-[14px] font-bold shadow-2xl flex items-center gap-2 cursor-pointer"
          >
            <Share2 class="w-4 h-4" /> Share Lyric ({selectedIdxs.length})
          </button>
        </div>
      {/if}
    </div>

    <!-- Bottom scrubber + Play/Pause -->
    <div class="shrink-0 px-6 pt-3 pb-3 bg-black/30 backdrop-blur-md border-t border-white/10">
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
      <div class="flex items-center justify-between mt-1.5">
        <span class="text-[11px] text-white/75 tabular-nums w-10">{formatDuration(pos)}</span>
        <button
          onclick={() => { haptic(); void sendCmd({ type: "togglePlayPause" }); }}
          class="w-12 h-12 rounded-full bg-white text-black flex items-center justify-center shadow-lg cursor-pointer active:scale-95 transition-transform"
          aria-label={isPlaying ? "Pause" : "Play"}
        >
          {#if isPlaying}<Pause class="w-5 h-5 fill-black" />{:else}<Play class="w-5 h-5 fill-black ml-0.5" />{/if}
        </button>
        <span class="text-[11px] text-white/75 tabular-nums w-10 text-right">{formatDuration(snap.durationMs)}</span>
      </div>
    </div>

    <div class="shrink-0 bg-black/30" style="height: max(env(safe-area-inset-bottom), var(--safe-bottom, 0px), 10px);"></div>
  </div>
{/if}
