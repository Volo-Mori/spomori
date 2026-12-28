<script lang="ts">
  import { X } from "lucide-svelte";
  import { applyPreset, player, updateEq } from "../../stores/player.svelte";
  import { ui } from "../../stores/ui.svelte";
  import { EQ_FREQUENCIES, type EqPreset } from "../../types";

  const PRESETS: { id: EqPreset; label: string }[] = [
    { id: "flat", label: "Flat" },
    { id: "bassBoost", label: "Bass Boost" },
    { id: "vocal", label: "Vocal" },
    { id: "electronic", label: "Electronic" },
    { id: "rock", label: "Rock" },
    { id: "treble", label: "Treble" },
    { id: "lateNight", label: "Late Night" },
  ];

  let eq = $derived(player.snapshot.eq);
  let preampDb = $derived(
    eq.enabled
      ? eq.autoPreamp
        ? -Math.max(0, ...eq.bandsDb)
        : eq.manualPreampDb
      : 0
  );

  function onBandChange(idx: number, val: number) {
    const nextBands = [...eq.bandsDb];
    nextBands[idx] = val;
    updateEq({
      ...eq,
      enabled: true,
      preset: "custom",
      bandsDb: nextBands,
    });
  }
</script>

{#if ui.eqOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => (ui.eqOpen = false)}
    class="fixed inset-0 z-50 bg-black/60 flex items-end justify-end p-4 pb-24"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      class="w-[540px] max-w-full bg-[#181818] border border-white/10 rounded-xl shadow-2xl p-5 space-y-4"
    >
      <div class="flex items-center justify-between">
        <div>
          <h3 class="text-sm font-bold text-white">10-Band Graphic Equalizer</h3>
          <p class="text-[11px] text-[#8c8c8c]">
            Pure-Rust zero-alloc RBJ biquad · Auto-preamp: {preampDb.toFixed(1)} dB
          </p>
        </div>
        <div class="flex items-center gap-3">
          <label class="flex items-center gap-1.5 text-xs text-[#d4d4d4] cursor-pointer">
            <input
              type="checkbox"
              checked={eq.enabled}
              onchange={(e) =>
                updateEq({ ...eq, enabled: (e.currentTarget as HTMLInputElement).checked })}
              class="accent-[#1db954]"
            />
            Enabled
          </label>
          <button onclick={() => (ui.eqOpen = false)} class="text-[#a7a7a7] hover:text-white cursor-pointer">
            <X class="w-4 h-4" />
          </button>
        </div>
      </div>

      <div class="flex flex-wrap gap-1.5">
        {#each PRESETS as p}
          <button
            onclick={() => applyPreset(p.id)}
            class="px-2.5 py-1 rounded-full text-xs font-medium cursor-pointer transition-colors
              {eq.preset === p.id ? 'bg-[#1db954] text-black font-bold' : 'bg-[#252525] text-[#d4d4d4] hover:bg-[#323232]'}"
          >
            {p.label}
          </button>
        {/each}
      </div>

      <div class="grid grid-cols-10 gap-2 pt-2">
        {#each EQ_FREQUENCIES as label, i}
          <div class="flex flex-col items-center gap-2">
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
