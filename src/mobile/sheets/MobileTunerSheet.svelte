<script lang="ts">
  import { RotateCcw, X } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { applyPreset, applyStudioPreset, player, updateDsp, updateEq } from "../../lib/stores/player.svelte";
  import { EQ_FREQUENCIES, type AppSettings, type DspPreset, type EqPreset } from "../../lib/types";

  let { open, onclose }: { open: boolean; onclose: () => void } = $props();
  let settings = $state<AppSettings | null>(null);

  $effect(() => {
    if (!open) return;
    api.getSettings().then((s) => (settings = s)).catch(() => {});
  });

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

  let eq = $derived(player.snapshot.eq);
  let dsp = $derived(player.snapshot.dsp);
  let rafDsp = 0;
  let queuedDsp: Parameters<typeof updateDsp>[0] | null = null;

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  function pushDspLive(next: Parameters<typeof updateDsp>[0]) {
    queuedDsp = next;
    if (rafDsp) return;
    rafDsp = requestAnimationFrame(() => {
      rafDsp = 0;
      if (queuedDsp) {
        const d = queuedDsp;
        queuedDsp = null;
        void updateDsp(d);
      }
    });
  }

  function onBand(idx: number, val: number) {
    const next = [...eq.bandsDb];
    next[idx] = val;
    void updateEq({ ...eq, enabled: true, preset: "custom", bandsDb: next });
  }

  function stop(e: Event) { e.stopPropagation(); }
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={onclose}>
    <!-- Non-scrolling outer flex column with hard footer spacer above Samsung 3-button nav! -->
    <div
      class="w-full max-h-[86vh] rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white flex flex-col shadow-2xl"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="shrink-0 pt-2.5 px-4 pb-2">
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto mb-2.5"></div>
        <div class="flex items-center justify-between">
          <div>
            <h3 class="text-[15px] font-bold">Music Tuner & 10-Band EQ</h3>
            <p class="text-[11px] text-[#a7a7a7]">Live Rust DSP · Zero-alloc</p>
          </div>
          <div class="flex items-center gap-2">
            <button onclick={() => { haptic(); void applyStudioPreset("normal"); }} class="h-8 px-3 rounded-full bg-[#2c2c2c] text-xs flex items-center gap-1 cursor-pointer">
              <RotateCcw class="w-3 h-3" /> Reset
            </button>
            <button onclick={onclose} class="w-8 h-8 flex items-center justify-center text-[#b3b3b3] cursor-pointer" aria-label="Close"><X class="w-5 h-5" /></button>
          </div>
        </div>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto px-4 pb-3 space-y-3.5">
        <div class="flex flex-wrap gap-1.5">
          {#each DSP_PRESETS as p}
            <button
              onclick={() => { haptic(); void applyStudioPreset(p.id); }}
              class="h-8 px-3 rounded-full text-xs font-medium cursor-pointer {dsp.preset === p.id ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2c2c2c] text-white'}"
            >{p.label}</button>
          {/each}
        </div>

        <div class="grid grid-cols-2 gap-3 p-3 rounded-[12px] bg-[#121212] text-xs" style="touch-action: none;">
          <label class="space-y-1" onpointerdown={stop} onpointermove={stop} ontouchstart={stop} ontouchmove={stop}>
            <div class="flex justify-between text-[#b3b3b3]"><span>Speed</span><span class="font-mono text-white tabular-nums">{dsp.speed.toFixed(2)}x</span></div>
            <div class="h-7 flex items-center"><input type="range" min="0.5" max="2.0" step="0.05" value={dsp.speed} oninput={(e) => pushDspLive({ ...dsp, preset: "custom", speed: Number((e.currentTarget as HTMLInputElement).value) })} onchange={(e) => void updateDsp({ ...dsp, preset: "custom", speed: Number((e.currentTarget as HTMLInputElement).value) })} class="sp-range w-full" style="touch-action: none;" /></div>
          </label>
          <label class="space-y-1" onpointerdown={stop} onpointermove={stop} ontouchstart={stop} ontouchmove={stop}>
            <div class="flex justify-between text-[#b3b3b3]"><span>Pitch</span><span class="font-mono text-white tabular-nums">{dsp.pitchSemitones > 0 ? "+" : ""}{dsp.pitchSemitones.toFixed(1)} st</span></div>
            <div class="h-7 flex items-center"><input type="range" min="-12" max="12" step="0.5" disabled={dsp.tapeLinked} value={dsp.pitchSemitones} oninput={(e) => pushDspLive({ ...dsp, preset: "custom", pitchSemitones: Number((e.currentTarget as HTMLInputElement).value) })} onchange={(e) => void updateDsp({ ...dsp, preset: "custom", pitchSemitones: Number((e.currentTarget as HTMLInputElement).value) })} class="sp-range w-full disabled:opacity-40" style="touch-action: none;" /></div>
          </label>
          <label class="space-y-1" onpointerdown={stop} onpointermove={stop} ontouchstart={stop} ontouchmove={stop}>
            <div class="flex justify-between text-[#b3b3b3]"><span>Reverb</span><span class="font-mono text-white tabular-nums">{Math.round(dsp.reverbWet * 100)}%</span></div>
            <div class="h-7 flex items-center"><input type="range" min="0" max="1" step="0.02" value={dsp.reverbWet} oninput={(e) => pushDspLive({ ...dsp, preset: "custom", reverbWet: Number((e.currentTarget as HTMLInputElement).value) })} onchange={(e) => void updateDsp({ ...dsp, preset: "custom", reverbWet: Number((e.currentTarget as HTMLInputElement).value) })} class="sp-range w-full" style="touch-action: none;" /></div>
          </label>
          <label class="space-y-1" onpointerdown={stop} onpointermove={stop} ontouchstart={stop} ontouchmove={stop}>
            <div class="flex justify-between text-[#b3b3b3]"><span>Room</span><span class="font-mono text-white tabular-nums">{Math.round(dsp.reverbRoomSize * 100)}%</span></div>
            <div class="h-7 flex items-center"><input type="range" min="0" max="1" step="0.02" value={dsp.reverbRoomSize} oninput={(e) => pushDspLive({ ...dsp, preset: "custom", reverbRoomSize: Number((e.currentTarget as HTMLInputElement).value) })} onchange={(e) => void updateDsp({ ...dsp, preset: "custom", reverbRoomSize: Number((e.currentTarget as HTMLInputElement).value) })} class="sp-range w-full" style="touch-action: none;" /></div>
          </label>
          <label class="col-span-2 flex items-center gap-2 text-[#b3b3b3] cursor-pointer">
            <input type="checkbox" checked={dsp.tapeLinked} onchange={(e) => void updateDsp({ ...dsp, preset: "custom", tapeLinked: (e.currentTarget as HTMLInputElement).checked })} class="accent-[#1db954]" />
            <span>Link speed & pitch (tape slowed mode)</span>
          </label>
          {#if settings}
            <label class="col-span-2 flex items-center justify-between text-[#b3b3b3] cursor-pointer pt-1 border-t border-white/10">
              <span>Skip Silence (&lt; -48 dBFS)</span>
              <input type="checkbox" checked={Boolean(settings.skipSilence)} onchange={async (e) => { if (!settings) return; settings = await api.updateSettings({ ...settings, skipSilence: (e.currentTarget as HTMLInputElement).checked }); }} class="accent-[#1db954]" />
            </label>
          {/if}
        </div>

        <div class="flex items-center justify-between gap-2">
          <div class="flex flex-wrap gap-1">
            {#each EQ_PRESETS as p}
              <button onclick={() => { haptic(); void applyPreset(p.id); }} class="px-2 py-0.5 rounded-full text-[11px] font-medium cursor-pointer {eq.preset === p.id ? 'bg-white text-black font-bold' : 'bg-[#2c2c2c] text-[#d4d4d4]'}">{p.label}</button>
            {/each}
          </div>
          <label class="flex items-center gap-1 text-xs shrink-0"><input type="checkbox" checked={eq.enabled} onchange={(e) => void updateEq({ ...eq, enabled: (e.currentTarget as HTMLInputElement).checked })} class="accent-[#1db954]" /> EQ</label>
        </div>

        <div class="grid grid-cols-10 gap-1 pt-1" style="touch-action: none;">
          {#each EQ_FREQUENCIES as label, i}
            <div class="flex flex-col items-center gap-1" onpointerdown={stop} onpointermove={stop} ontouchstart={stop} ontouchmove={stop}>
              <span class="text-[10px] font-mono text-[#b3b3b3] tabular-nums">{(eq.bandsDb[i] ?? 0) > 0 ? "+" : ""}{(eq.bandsDb[i] ?? 0).toFixed(0)}</span>
              <input type="range" min="-12" max="12" step="0.5" value={eq.bandsDb[i] ?? 0} oninput={(e) => onBand(i, Number((e.currentTarget as HTMLInputElement).value))} class="eq-slider" style="height: 108px; touch-action: none;" />
              <span class="text-[10px] text-[#9e9e9e] tabular-nums">{label}</span>
            </div>
          {/each}
        </div>
      </div>

      <!-- Hard non-scrolling spacer physically lifting 32..16k above Samsung's 3-button nav bar -->
      <div class="shrink-0 bg-[#1E1E1E]" style="height: max(56px, calc(env(safe-area-inset-bottom) + 12px), calc(var(--safe-bottom, 48px) + 12px));"></div>
    </div>
  </div>
{/if}
