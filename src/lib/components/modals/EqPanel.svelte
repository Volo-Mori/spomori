<script lang="ts">
  import { RotateCcw, X } from "lucide-svelte";
  import { applyPreset, applyStudioPreset, player, updateDsp, updateEq } from "../../stores/player.svelte";
  import { ui } from "../../stores/ui.svelte";
  import { EQ_FREQUENCIES, type DspPreset, type EqPreset } from "../../types";

  const DSP_PRESETS: { id: DspPreset; label: string }[] = [
    { id: "normal", label: "Normal" },
    { id: "slowedReverb", label: "Slowed + Reverb" },
    { id: "nightcore", label: "Nightcore" },
    { id: "deepBass", label: "Deep Bass" },
    { id: "studioClean", label: "Studio Clean" },
  ];

  const EQ_PRESETS: { id: EqPreset; label: string }[] = [
    { id: "flat", label: "Flat" },
    { id: "bassBoost", label: "Bass Boost" },
    { id: "vocal", label: "Vocal" },
    { id: "electronic", label: "Electronic" },
    { id: "rock", label: "Rock" },
    { id: "treble", label: "Treble" },
    { id: "lateNight", label: "Late Night" },
    { id: "hiFiClarity", label: "Hi-Fi Clarity" },
    { id: "deepPunch", label: "Deep Punch" },
  ];

  const BAND_HZ = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

  let eq = $derived(player.snapshot.eq);
  let dsp = $derived(player.snapshot.dsp);
  let preampDb = $derived(
    eq.enabled
      ? eq.autoPreamp
        ? -Math.max(0, ...eq.bandsDb)
        : eq.manualPreampDb
      : 0
  );

  let curvePath = $derived.by(() => {
    const W = 500;
    const H = 80;
    const pts: string[] = [];
    for (let i = 0; i < 48; i++) {
      const t = i / 47;
      const f = 20 * Math.pow(1000, t);
      const lf = Math.log2(f);
      let gain = 0;
      if (eq.enabled) {
        for (let b = 0; b < 10; b++) {
          const dist = Math.abs(lf - Math.log2(BAND_HZ[b]));
          gain += (eq.bandsDb[b] ?? 0) * Math.exp(-(dist * dist) * 1.15);
        }
        gain += preampDb * 0.15;
      }
      const clamped = Math.max(-14, Math.min(14, gain));
      const x = t * W;
      const y = H / 2 - (clamped / 14) * (H / 2 - 6);
      pts.push(`${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`);
    }
    return pts.join(" ");
  });

  function haptic(kind = "light") {
    try { (window as any).SpomoriAndroid?.haptic?.(kind); } catch {}
  }

  let rafDsp = 0;
  let pendingDsp: Parameters<typeof updateDsp>[0] | null = null;
  function updateDspLive(next: Parameters<typeof updateDsp>[0]) {
    pendingDsp = next;
    if (rafDsp) return;
    rafDsp = requestAnimationFrame(() => {
      rafDsp = 0;
      if (pendingDsp) {
        const d = pendingDsp;
        pendingDsp = null;
        void updateDsp(d);
      }
    });
  }

  function onBandChange(idx: number, val: number) {
    const nextBands = [...eq.bandsDb];
    nextBands[idx] = val;
    updateEq({ ...eq, enabled: true, preset: "custom", bandsDb: nextBands });
  }

  function stopDrag(e: Event) {
    e.stopPropagation();
  }
</script>

{#if ui.eqOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => (ui.eqOpen = false)}
    class="fixed inset-0 z-[70] bg-black/65 flex items-end md:justify-end p-0 md:p-4 md:pb-24"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      class="w-full md:w-[560px] max-h-[86vh] overflow-y-auto bg-[#1E1E1E] md:bg-[#181818] border-t md:border border-white/10 rounded-t-[20px] md:rounded-xl shadow-2xl px-4 pt-2.5 md:p-5 space-y-4"
      style="padding-bottom: max(3.25rem, calc(env(safe-area-inset-bottom) + 1rem), calc(var(--safe-bottom, 0px) + 1rem));"
    >
      <div class="w-9 h-1 rounded-full bg-white/25 mx-auto md:hidden"></div>
      <div class="flex items-center justify-between">
        <div>
          <h3 class="text-sm font-bold text-white">Music Tuner & 10-Band EQ</h3>
          <p class="text-[11px] text-[#a7a7a7] tabular-nums">
            Live Rust DSP · Auto-preamp: {preampDb.toFixed(1)} dB
          </p>
        </div>
        <div class="flex items-center gap-2.5">
          <button
            onclick={() => { haptic("light"); applyStudioPreset("normal"); }}
            class="flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#2a2a2a] hover:bg-[#363636] text-[11px] text-[#e5e5e5] cursor-pointer"
            title="Reset DSP & EQ to Normal"
          >
            <RotateCcw class="w-3 h-3" /> Reset
          </button>
          <button onclick={() => (ui.eqOpen = false)} class="w-8 h-8 flex items-center justify-center text-[#a7a7a7] hover:text-white cursor-pointer" aria-label="Close">
            <X class="w-4 h-4" />
          </button>
        </div>
      </div>

      <!-- 1-Click DSP Studio Presets -->
      <div class="space-y-1.5">
        <div class="text-[10px] font-semibold uppercase tracking-wider text-[#8c8c8c]">Studio Presets</div>
        <div class="flex flex-wrap gap-1.5">
          {#each DSP_PRESETS as p}
            <button
              onclick={() => { haptic("light"); applyStudioPreset(p.id); }}
              class="h-8 px-3 rounded-full text-xs font-medium cursor-pointer active:scale-95 transition-[background-color,transform]
                {dsp.preset === p.id ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2a2a2a] text-[#e0e0e0] hover:bg-[#363636]'}"
            >
              {p.label}
            </button>
          {/each}
        </div>
      </div>

      <!-- Speed / Pitch / Stereo Reverb (touch-action: none kills WebView scroll hijacking) -->
      <div class="grid grid-cols-2 gap-3 p-3 rounded-xl bg-[#121212] border border-white/[0.06] text-xs" style="touch-action: none;">
        <label class="space-y-1.5" onpointerdown={stopDrag} onpointermove={stopDrag} ontouchstart={stopDrag} ontouchmove={stopDrag}>
          <div class="flex justify-between text-[#b3b3b3]">
            <span>Speed</span>
            <span class="font-mono text-white tabular-nums">{dsp.speed.toFixed(2)}x</span>
          </div>
          <div class="h-8 flex items-center">
            <input
              type="range"
              min="0.5"
              max="2.0"
              step="0.05"
              value={dsp.speed}
              oninput={(e) =>
                updateDspLive({ ...dsp, preset: "custom", speed: Number((e.currentTarget as HTMLInputElement).value) })}
              onchange={(e) =>
                updateDsp({ ...dsp, preset: "custom", speed: Number((e.currentTarget as HTMLInputElement).value) })}
              class="sp-range w-full"
              style="touch-action: none;"
            />
          </div>
        </label>

        <label class="space-y-1.5" onpointerdown={stopDrag} onpointermove={stopDrag} ontouchstart={stopDrag} ontouchmove={stopDrag}>
          <div class="flex justify-between text-[#b3b3b3]">
            <span>Pitch {dsp.tapeLinked ? "(linked)" : ""}</span>
            <span class="font-mono text-white tabular-nums">{dsp.pitchSemitones > 0 ? "+" : ""}{dsp.pitchSemitones.toFixed(1)} st</span>
          </div>
          <div class="h-8 flex items-center">
            <input
              type="range"
              min="-12"
              max="12"
              step="0.5"
              disabled={dsp.tapeLinked}
              value={dsp.pitchSemitones}
              oninput={(e) =>
                updateDspLive({
                  ...dsp,
                  preset: "custom",
                  pitchSemitones: Number((e.currentTarget as HTMLInputElement).value),
                })}
              onchange={(e) =>
                updateDsp({
                  ...dsp,
                  preset: "custom",
                  pitchSemitones: Number((e.currentTarget as HTMLInputElement).value),
                })}
              class="sp-range w-full disabled:opacity-40"
              style="touch-action: none;"
            />
          </div>
        </label>

        <label class="space-y-1.5" onpointerdown={stopDrag} onpointermove={stopDrag} ontouchstart={stopDrag} ontouchmove={stopDrag}>
          <div class="flex justify-between text-[#b3b3b3]">
            <span>Reverb Mix</span>
            <span class="font-mono text-white tabular-nums">{Math.round(dsp.reverbWet * 100)}%</span>
          </div>
          <div class="h-8 flex items-center">
            <input
              type="range"
              min="0"
              max="1"
              step="0.02"
              value={dsp.reverbWet}
              oninput={(e) =>
                updateDspLive({ ...dsp, preset: "custom", reverbWet: Number((e.currentTarget as HTMLInputElement).value) })}
              onchange={(e) =>
                updateDsp({ ...dsp, preset: "custom", reverbWet: Number((e.currentTarget as HTMLInputElement).value) })}
              class="sp-range w-full"
              style="touch-action: none;"
            />
          </div>
        </label>

        <label class="space-y-1.5" onpointerdown={stopDrag} onpointermove={stopDrag} ontouchstart={stopDrag} ontouchmove={stopDrag}>
          <div class="flex justify-between text-[#b3b3b3]">
            <span>Room Size</span>
            <span class="font-mono text-white tabular-nums">{Math.round(dsp.reverbRoomSize * 100)}%</span>
          </div>
          <div class="h-8 flex items-center">
            <input
              type="range"
              min="0"
              max="1"
              step="0.02"
              value={dsp.reverbRoomSize}
              oninput={(e) =>
                updateDspLive({
                  ...dsp,
                  preset: "custom",
                  reverbRoomSize: Number((e.currentTarget as HTMLInputElement).value),
                })}
              onchange={(e) =>
                updateDsp({
                  ...dsp,
                  preset: "custom",
                  reverbRoomSize: Number((e.currentTarget as HTMLInputElement).value),
                })}
              class="sp-range w-full"
              style="touch-action: none;"
            />
          </div>
        </label>

        <label class="col-span-2 flex items-center gap-2 text-[#b3b3b3] cursor-pointer pt-0.5">
          <input
            type="checkbox"
            checked={dsp.tapeLinked}
            onchange={(e) =>
              updateDsp({
                ...dsp,
                preset: "custom",
                tapeLinked: (e.currentTarget as HTMLInputElement).checked,
              })}
            class="accent-[#1db954]"
          />
          <span>Link speed & pitch (authentic vinyl / slowed tape mode)</span>
        </label>
      </div>

      <!-- EQ Header & Presets -->
      <div class="flex items-center justify-between pt-1">
        <div class="flex flex-wrap gap-1">
          {#each EQ_PRESETS as p}
            <button
              onclick={() => applyPreset(p.id)}
              class="px-2 py-0.5 rounded-full text-[11px] font-medium cursor-pointer transition-colors
                {eq.preset === p.id ? 'bg-white text-black font-bold' : 'bg-[#252525] text-[#c4c4c4] hover:bg-[#323232]'}"
            >
              {p.label}
            </button>
          {/each}
        </div>
        <label class="flex items-center gap-1.5 text-xs text-[#d4d4d4] cursor-pointer shrink-0 ml-2">
          <input
            type="checkbox"
            checked={eq.enabled}
            onchange={(e) =>
              updateEq({ ...eq, enabled: (e.currentTarget as HTMLInputElement).checked })}
            class="accent-[#1db954]"
          />
          EQ
        </label>
      </div>

      <!-- Inline SVG Frequency Response Curve -->
      <div class="rounded-lg bg-[#111111] border border-white/[0.06] px-2 py-1.5">
        <svg viewBox="0 0 500 80" class="w-full h-14 overflow-visible">
          <line x1="0" y1="40" x2="500" y2="40" stroke="rgba(255,255,255,0.12)" stroke-dasharray="3 4" />
          <path
            d={curvePath}
            fill="none"
            stroke={eq.enabled ? "#1db954" : "rgba(255,255,255,0.3)"}
            stroke-width="2.2"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </div>

      <div class="grid grid-cols-10 gap-2">
        {#each EQ_FREQUENCIES as label, i}
          <div class="flex flex-col items-center gap-1.5">
            <span class="text-[10px] font-mono text-[#a7a7a7]">
              {(eq.bandsDb[i] ?? 0) > 0 ? "+" : ""}{(eq.bandsDb[i] ?? 0).toFixed(0)}
            </span>
            <input
              type="range"
              min="-12"
              max="12"
              step="0.5"
              value={eq.bandsDb[i] ?? 0}
              oninput={(e) => onBandChange(i, Number((e.currentTarget as HTMLInputElement).value))}
              class="eq-slider"
            />
            <span class="text-[10px] text-[#727272]">{label}</span>
          </div>
        {/each}
      </div>
    </div>
  </div>
{/if}
