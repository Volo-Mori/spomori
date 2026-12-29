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
  let vizMode = $state<"bars" | "wave" | "ambient">("bars");
  let hudVisible = $state(true);
  let bassEnergy = $state(0);
  let palette = $state<[string, string, string]>(["#1DB954", "#0f3d28", "#07090d"]);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let activeEl = $state<HTMLElement | null>(null);
  let bars = new Uint8Array(32);
  let hideTimer: ReturnType<typeof setTimeout> | null = null;

  let track = $derived(player.snapshot.currentTrack);
  let accent = $derived(palette[0]);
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

  function wakeHud() {
    hudVisible = true;
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      hudVisible = false;
    }, 3000);
  }

  // Extract 3 harmonious palette stops from album art (dominant, mid-vibrant, deep shadow)
  $effect(() => {
    const base = track?.accentHex || "#1DB954";
    palette = [base, `${base}66`, "#07090d"];
    const url = track?.artworkUrl;
    if (!open || !url) return;
    let cancelled = false;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      if (cancelled) return;
      try {
        const c = document.createElement("canvas");
        c.width = 12;
        c.height = 12;
        const ctx = c.getContext("2d");
        if (!ctx) return;
        ctx.drawImage(img, 0, 0, 12, 12);
        const data = ctx.getImageData(0, 0, 12, 12).data;
        let bestScore = -1;
        let dom = [29, 185, 84];
        let avgR = 0, avgG = 0, avgB = 0, count = 0;
        for (let i = 0; i < data.length; i += 4) {
          const r = data[i], g = data[i + 1], b = data[i + 2];
          avgR += r; avgG += g; avgB += b; count++;
          const mx = Math.max(r, g, b), mn = Math.min(r, g, b);
          const sat = mx === 0 ? 0 : (mx - mn) / mx;
          const lum = (mx + mn) / 510;
          const score = sat * (1 - Math.abs(lum - 0.5) * 1.6);
          if (score > bestScore) { bestScore = score; dom = [r, g, b]; }
        }
        const mR = Math.round(avgR / Math.max(1, count) * 0.72);
        const mG = Math.round(avgG / Math.max(1, count) * 0.72);
        const mB = Math.round(avgB / Math.max(1, count) * 0.72);
        const dR = Math.round(dom[0] * 0.14);
        const dG = Math.round(dom[1] * 0.14);
        const dB = Math.round(dom[2] * 0.14);
        palette = [
          `rgb(${dom[0]}, ${dom[1]}, ${dom[2]})`,
          `rgb(${mR}, ${mG}, ${mB})`,
          `rgb(${dR}, ${dG}, ${dB})`,
        ];
      } catch {}
    };
    img.src = url;
    return () => { cancelled = true; };
  });

  $effect(() => {
    if (!open) return;
    wakeHud();
    return () => {
      if (hideTimer) clearTimeout(hideTimer);
    };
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

  // Subscribe to 32-band FFT stream ONLY while Cinema is open and visible (0% CPU when hidden)
  $effect(() => {
    if (!open) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;

    const syncSub = () => {
      const want = open && !document.hidden;
      api.setSpectrumSubscription("main-cinema", want).catch(() => {});
    };

    const draw = () => {
      if (!canvasEl || vizMode === "ambient") return;
      const ctx = canvasEl.getContext("2d");
      if (!ctx) return;
      const w = canvasEl.width;
      const h = canvasEl.height;
      ctx.clearRect(0, 0, w, h);
      const gap = 3;
      const bw = Math.max(2, (w - gap * 31) / 32);
      ctx.fillStyle = accent;

      if (vizMode === "bars") {
        for (let i = 0; i < 32; i++) {
          const v = bars[i] / 255;
          const bh = Math.max(3, v * h);
          const x = i * (bw + gap);
          ctx.globalAlpha = 0.32 + v * 0.68;
          ctx.fillRect(x, h - bh, bw, bh);
        }
      } else {
        // Mirrored Wave
        const mid = h / 2;
        for (let i = 0; i < 32; i++) {
          const v = bars[i] / 255;
          const half = Math.max(2, v * mid * 0.92);
          const x = i * (bw + gap);
          ctx.globalAlpha = 0.3 + v * 0.7;
          ctx.fillRect(x, mid - half, bw, half * 2);
        }
      }
      ctx.globalAlpha = 1;
    };

    syncSub();
    document.addEventListener("visibilitychange", syncSub);
    listen<number[]>("spomori://spectrum", (e) => {
      if (disposed || document.hidden) return;
      const arr = e.payload;
      let bassSum = 0;
      for (let i = 0; i < 32 && i < arr.length; i++) {
        bars[i] = arr[i];
        if (i < 5) bassSum += arr[i];
      }
      bassEnergy = Math.min(1, bassSum / (5 * 255));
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
    class="fixed inset-0 z-50 flex flex-col overflow-hidden text-white"
    style="background-color: {palette[2]};"
    role="dialog"
    tabindex="-1"
    aria-label="Cinema Mode"
    onpointermove={wakeHud}
    onpointerdown={wakeHud}
  >
    <!-- GPU-composited 3-stop ambient multi-orb mesh (transform-only CSS, paused when hidden) -->
    <div class="pointer-events-none absolute inset-0 overflow-hidden">
      <div
        class="cinema-orb-1 absolute -left-[15%] -top-[15%] h-[68vmax] w-[68vmax] rounded-full opacity-45 blur-3xl"
        style="background: radial-gradient(circle, {palette[0]} 0%, transparent 65%);"
      ></div>
      <div
        class="cinema-orb-2 absolute -bottom-[20%] -right-[10%] h-[62vmax] w-[62vmax] rounded-full opacity-40 blur-3xl"
        style="background: radial-gradient(circle, {palette[1]} 0%, transparent 68%);"
      ></div>
      <div
        class="absolute left-1/3 top-1/3 h-[42vmax] w-[42vmax] rounded-full opacity-25 blur-3xl"
        style="background: radial-gradient(circle, {palette[0]} 0%, transparent 70%);"
      ></div>
    </div>

    <!-- Header controls (auto-hide after 3s idle) -->
    <div
      class="relative z-10 flex items-center justify-between px-8 py-5 transition-opacity duration-500 {hudVisible
        ? 'opacity-100'
        : 'pointer-events-none opacity-0'}"
    >
      <div class="text-xs font-semibold uppercase tracking-[0.2em] text-white/60">
        Cinema Mode · F / Esc
      </div>
      <div class="flex items-center gap-2">
        <div class="flex rounded-full bg-white/10 p-0.5 text-[11px] font-medium">
          {#each [["bars", "Bars"], ["wave", "Wave"], ["ambient", "Ambient"]] as [mode, label]}
            <button
              class="rounded-full px-2.5 py-1 transition cursor-pointer {vizMode === mode
                ? 'bg-white text-black'
                : 'text-white/75 hover:text-white'}"
              onclick={() => (vizMode = mode as "bars" | "wave" | "ambient")}
            >
              {label}
            </button>
          {/each}
        </div>
        {#if showRomanizeBtn || romanized}
          <button
            class="flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium transition cursor-pointer {romanized
              ? 'bg-white text-black'
              : 'bg-white/10 text-white hover:bg-white/20'}"
            onclick={() => (romanized = !romanized)}
          >
            <Languages size={14} />
            Romanize
          </button>
        {/if}
        <button
          class="rounded-full bg-white/10 p-2 text-white/80 hover:bg-white/20 hover:text-white cursor-pointer"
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
        <div
          class="relative w-full max-w-[360px] transition-transform duration-200"
          style="transform: scale({1 + bassEnergy * 0.032});"
        >
          <div
            class="pointer-events-none absolute -inset-4 rounded-3xl blur-2xl transition-opacity duration-200"
            style="background: {accent}; opacity: {0.16 + bassEnergy * 0.34};"
          ></div>
          {#if track?.artworkUrl}
            <img
              src={track.artworkUrl}
              alt={track.title}
              decoding="async"
              class="relative aspect-square w-full rounded-2xl object-cover shadow-2xl ring-1 ring-white/15 transition-opacity duration-500"
            />
          {:else}
            <div class="relative flex aspect-square w-full items-center justify-center rounded-2xl bg-white/5 text-4xl font-bold text-white/25">
              ♪
            </div>
          {/if}
        </div>

        <div class="mt-6 w-full max-w-[360px] text-center">
          <h2 class="truncate text-2xl font-bold tracking-tight">{track?.title ?? "Nothing playing"}</h2>
          <p class="mt-1 truncate text-sm text-white/65">{track?.artistsDisplay ?? ""}</p>
        </div>

        <!-- Real-time 32-band FFT Spectrum Canvas -->
        <canvas
          bind:this={canvasEl}
          width="360"
          height="56"
          class="mt-5 w-full max-w-[360px] transition-opacity duration-300 {vizMode === 'ambient' ? 'opacity-0' : 'opacity-100'}"
        ></canvas>

        <!-- Transport controls (auto-hide after 3s idle) -->
        <div
          class="mt-4 flex items-center gap-5 transition-opacity duration-500 {hudVisible
            ? 'opacity-100'
            : 'pointer-events-none opacity-0'}"
        >
          <button
            class="text-white/70 transition hover:text-white cursor-pointer"
            onclick={() => sendCmd({ type: "previous" })}
            aria-label="Previous"
          >
            <SkipBack size={22} />
          </button>
          <button
            class="flex h-12 w-12 items-center justify-center rounded-full bg-white text-black transition hover:scale-105 cursor-pointer"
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
            class="text-white/70 transition hover:text-white cursor-pointer"
            onclick={() => sendCmd({ type: "next" })}
            aria-label="Next"
          >
            <SkipForward size={22} />
          </button>
        </div>
      </div>

      <!-- Oversized Synced Lyrics Panel with Depth Fade -->
      <div class="cinema-lyrics flex min-h-0 flex-col overflow-y-auto pr-4 md:col-span-7">
        {#if !lyrics}
          <div class="m-auto text-sm text-white/40">Loading lyrics…</div>
        {:else if lyrics.instrumental}
          <div class="m-auto text-2xl font-semibold text-white/50">Instrumental</div>
        {:else if lyrics.synced && lyrics.lines.length > 0}
          <div class="space-y-5 py-[24vh]">
            {#each lyrics.lines as line, i}
              {#if i === activeIdx}
                <button
                  bind:this={activeEl}
                  class="block w-full text-left text-3xl font-bold leading-snug tracking-tight text-white transition-all duration-300 cursor-pointer md:text-4xl"
                  style="text-shadow: 0 0 28px {accent}66;"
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
                  class="block w-full text-left text-xl font-semibold leading-snug transition-all duration-300 hover:text-white/75 focus:outline-none cursor-pointer md:text-2xl {Math.abs(i - activeIdx) === 1
                    ? 'text-white/50'
                    : i < activeIdx
                      ? 'text-white/25'
                      : 'text-white/35'}"
                  onmouseleave={(e) => (e.currentTarget as HTMLButtonElement).blur()}
                  onclick={(e) => {
                    (e.currentTarget as HTMLButtonElement).blur();
                    sendCmd({ type: "seek", positionMs: line.timeMs });
                  }}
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

<style>
  @keyframes orbDrift1 {
    0%, 100% { transform: translate3d(0, 0, 0) scale(1); }
    50% { transform: translate3d(8%, 6%, 0) scale(1.08); }
  }
  @keyframes orbDrift2 {
    0%, 100% { transform: translate3d(0, 0, 0) scale(1); }
    50% { transform: translate3d(-7%, -5%, 0) scale(1.06); }
  }
  .cinema-orb-1 {
    animation: orbDrift1 22s ease-in-out infinite;
    will-change: transform;
  }
  .cinema-orb-2 {
    animation: orbDrift2 28s ease-in-out infinite;
    will-change: transform;
  }
  @media (prefers-reduced-motion: reduce) {
    .cinema-orb-1, .cinema-orb-2 { animation: none; }
  }
  .cinema-lyrics {
    scrollbar-width: none;
    -ms-overflow-style: none;
  }
  .cinema-lyrics::-webkit-scrollbar {
    display: none;
  }
</style>
