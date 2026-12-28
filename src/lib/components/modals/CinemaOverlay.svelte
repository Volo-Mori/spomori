<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { api } from "../../ipc";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { romanize, hasNonLatinScript } from "../../utils/romanize";
  import type { LyricsDoc } from "../../types";
  import { Play, Pause, SkipBack, SkipForward, X, Languages } from "lucide-svelte";

  let { open = false, onclose }: { open: boolean; onclose: () => void } = $props();

  let lyrics = $state<LyricsDoc | null>(null);
  let loadedUri = $state("");
  let romanized = $state(false);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let activeEl = $state<HTMLElement | null>(null);
  let bars = new Uint8Array(32);

  let track = $derived(player.snapshot.currentTrack);
  let accent = $derived(track?.accentHex || "#1DB954");
  let isPlaying = $derived(player.snapshot.status === "playing");
  let posMs = $derived(player.snapshot.positionMs);

  let activeIdx = $derived.by(() => {
    if (!lyrics || !lyrics.synced || lyrics.lines.length === 0) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (lyrics.lines[i].timeMs <= posMs + 80) idx = i;
      else break;
    }
    return idx;
  });

  let showRomanizeBtn = $derived.by(() => {
    if (!lyrics) return false;
    const sample = lyrics.lines.slice(0, 8).map((l) => l.text).join(" ") || lyrics.plainLyrics || "";
    return hasNonLatinScript(sample);
  });

  $effect(() => {
    if (!open || !track) return;
    if (track.uri === loadedUri) return;
    loadedUri = track.uri;
    lyrics = null;
    api
      .getLyrics(track.uri)
      .then((doc) => {
        if (track?.uri === doc.trackUri) lyrics = doc;
      })
      .catch(() => {});
  });

  $effect(() => {
    if (activeIdx >= 0 && activeEl) {
      activeEl.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  });

  // Subscribe to 32-band FFT stream ONLY while Cinema is open and tab is visible (0% CPU when hidden)
  $effect(() => {
    if (!open) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;

    const syncSub = () => {
      const want = open && !document.hidden;
      api.setSpectrumSubscription("main-cinema", want).catch(() => {});
    };

    const draw = () => {
      if (!canvasEl) return;
      const ctx = canvasEl.getContext("2d");
      if (!ctx) return;
      const w = canvasEl.width;
      const h = canvasEl.height;
      ctx.clearRect(0, 0, w, h);
      const gap = 3;
      const bw = Math.max(2, (w - gap * 31) / 32);
      ctx.fillStyle = accent;
      for (let i = 0; i < 32; i++) {
        const v = bars[i] / 255;
        const bh = Math.max(3, v * h);
        const x = i * (bw + gap);
        ctx.globalAlpha = 0.35 + v * 0.65;
        ctx.fillRect(x, h - bh, bw, bh);
      }
      ctx.globalAlpha = 1;
    };

    syncSub();
    document.addEventListener("visibilitychange", syncSub);
    listen<number[]>("spomori://spectrum", (e) => {
      if (disposed || document.hidden) return;
      const arr = e.payload;
      for (let i = 0; i < 32 && i < arr.length; i++) {
        bars[i] = arr[i];
      }
      draw();
    }).then((u) => {
      if (disposed) u();
      else unlisten = u;
    });

    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", syncSub);
      api.setSpectrumSubscription("main-cinema", false).catch(() => {});
      if (unlisten) unlisten();
    };
  });

  function renderText(text: string): string {
    return romanized ? romanize(text) : text;
  }
</script>

{#if open}
  <div
    class="fixed inset-0 z-50 flex flex-col overflow-hidden bg-[#0a0a0c] text-white"
    role="dialog"
    aria-label="Cinema Mode"
  >
    <!-- Ambient dominant color backdrop (GPU transform, paused when hidden) -->
    <div
      class="pointer-events-none absolute inset-0 opacity-45 blur-3xl transition-colors duration-700"
      style="background: radial-gradient(circle at 25% 35%, {accent}, transparent 55%), radial-gradient(circle at 75% 70%, {accent}66, transparent 60%);"
    ></div>

    <!-- Header controls -->
    <div class="relative z-10 flex items-center justify-between px-8 py-5">
      <div class="text-xs font-semibold uppercase tracking-[0.2em] text-white/60">
        Cinema Mode · Press F or Esc
      </div>
      <div class="flex items-center gap-2">
        {#if showRomanizeBtn || romanized}
          <button
            class="flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium transition {romanized
              ? 'bg-white text-black'
              : 'bg-white/10 text-white hover:bg-white/20'}"
            onclick={() => (romanized = !romanized)}
          >
            <Languages size={14} />
            Romanize
          </button>
        {/if}
        <button
          class="rounded-full bg-white/10 p-2 text-white/80 hover:bg-white/20 hover:text-white"
          onclick={onclose}
          aria-label="Close Cinema Mode"
        >
          <X size={18} />
        </button>
      </div>
    </div>

    <!-- Main split: Artwork + FFT | Oversized Karaoke Lyrics -->
    <div class="relative z-10 grid min-h-0 flex-1 grid-cols-1 gap-10 px-10 pb-8 md:grid-cols-12">
      <div class="flex flex-col items-center justify-center md:col-span-5">
        {#if track?.artworkUrl}
          <img
            src={track.artworkUrl}
            alt={track.title}
            class="aspect-square w-full max-w-[360px] rounded-2xl object-cover shadow-2xl ring-1 ring-white/10"
          />
        {:else}
          <div class="flex aspect-square w-full max-w-[360px] items-center justify-center rounded-2xl bg-white/5 text-4xl font-bold text-white/25">
            ♪
          </div>
        {/if}

        <div class="mt-6 w-full max-w-[360px] text-center">
          <h2 class="truncate text-2xl font-bold tracking-tight">{track?.title ?? "Nothing playing"}</h2>
          <p class="mt-1 truncate text-sm text-white/65">{track?.artistsDisplay ?? ""}</p>
        </div>

        <!-- Real-time 32-band FFT Spectrum Canvas -->
        <canvas
          bind:this={canvasEl}
          width="360"
          height="56"
          class="mt-5 w-full max-w-[360px]"
        ></canvas>

        <!-- Transport controls -->
        <div class="mt-4 flex items-center gap-5">
          <button
            class="text-white/70 transition hover:text-white"
            onclick={() => sendCmd({ type: "previous" })}
            aria-label="Previous"
          >
            <SkipBack size={22} />
          </button>
          <button
            class="flex h-12 w-12 items-center justify-center rounded-full bg-white text-black transition hover:scale-105"
            onclick={() => sendCmd({ type: "togglePlayPause" })}
            aria-label={isPlaying ? "Pause" : "Play"}
          >
            {#if isPlaying}
              <Pause size={22} />
            {:else}
              <Play size={22} class="translate-x-0.5" />
            {/if}
          </button>
          <button
            class="text-white/70 transition hover:text-white"
            onclick={() => sendCmd({ type: "next" })}
            aria-label="Next"
          >
            <SkipForward size={22} />
          </button>
        </div>
      </div>

      <!-- Oversized Lyrics Panel -->
      <div class="flex min-h-0 flex-col overflow-y-auto pr-4 md:col-span-7">
        {#if !lyrics}
          <div class="m-auto text-sm text-white/40">Loading lyrics…</div>
        {:else if lyrics.instrumental}
          <div class="m-auto text-2xl font-semibold text-white/50">Instrumental</div>
        {:else if lyrics.synced && lyrics.lines.length > 0}
          <div class="space-y-5 py-[22vh]">
            {#each lyrics.lines as line, i}
              {#if i === activeIdx}
                <button
                  bind:this={activeEl}
                  class="block w-full text-left text-3xl font-bold leading-snug tracking-tight text-white transition-all duration-300 md:text-4xl"
                  onclick={() => sendCmd({ type: "seek", positionMs: line.timeMs })}
                >
                  {#if line.words && line.words.length > 0}
                    {#each line.words as word}
                      <span
                        class="transition-colors duration-150 {posMs + 40 >= word.timeMs
                          ? 'text-white'
                          : 'text-white/35'}"
                      >{renderText(word.text)}</span>
                    {/each}
                  {:else}
                    {renderText(line.text || "♪")}
                  {/if}
                </button>
              {:else}
                <button
                  class="block w-full text-left text-xl font-semibold leading-snug transition-all duration-300 hover:text-white/80 md:text-2xl {i < activeIdx
                    ? 'text-white/30'
                    : 'text-white/45'}"
                  onclick={() => sendCmd({ type: "seek", positionMs: line.timeMs })}
                >
                  {renderText(line.text || "♪")}
                </button>
              {/if}
            {/each}
          </div>
        {:else if lyrics.plainLyrics}
          <pre class="whitespace-pre-wrap py-8 font-sans text-xl leading-relaxed text-white/80">{renderText(lyrics.plainLyrics)}</pre>
        {:else}
          <div class="m-auto text-sm text-white/40">No lyrics found for this track.</div>
        {/if}
      </div>
    </div>
  </div>
{/if}
