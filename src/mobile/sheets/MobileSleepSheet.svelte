<script lang="ts">
  import { Check } from "lucide-svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";

  let { open, onclose }: { open: boolean; onclose: () => void } = $props();
  let selected = $state("off");

  $effect(() => {
    if (!player.snapshot.sleepTimerActive) selected = "off";
    else if (player.snapshot.sleepTimerEndOfTrack) selected = "end";
  });

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  const OPTS = [
    { id: "15", label: "15 min", mode: { kind: "minutes" as const, minutes: 15 } },
    { id: "30", label: "30 min", mode: { kind: "minutes" as const, minutes: 30 } },
    { id: "45", label: "45 min", mode: { kind: "minutes" as const, minutes: 45 } },
    { id: "60", label: "60 min", mode: { kind: "minutes" as const, minutes: 60 } },
    { id: "end", label: "End of track", mode: { kind: "endOfTrack" as const } },
    { id: "off", label: "Turn off", mode: { kind: "off" as const } },
  ];
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={onclose}>
    <div class="w-full rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white px-4 pt-2.5 shadow-2xl" onclick={(e) => e.stopPropagation()}>
      <div class="w-9 h-1 rounded-full bg-white/25 mx-auto mb-3"></div>
      <div class="text-[16px] font-bold text-center mb-2">Sleep Timer</div>
      <div class="space-y-1">
        {#each OPTS as o (o.id)}
          <button
            onclick={() => { haptic(); selected = o.id; void sendCmd({ type: "setSleepTimer", mode: o.mode }); onclose(); }}
            class="w-full h-12 px-3 rounded-[10px] flex items-center justify-between text-[15px] font-medium cursor-pointer {o.id !== 'off' && player.snapshot.sleepTimerActive && selected === o.id ? 'text-[#1db954] bg-white/[0.06]' : o.id === 'off' ? 'text-white/75' : 'text-white'}"
          >
            <span class="tabular-nums">{o.label}</span>
            {#if o.id !== "off" && player.snapshot.sleepTimerActive && selected === o.id}
              <Check class="w-4 h-4 text-[#1db954]" />
            {/if}
          </button>
        {/each}
      </div>
      <div style="height: max(56px, calc(env(safe-area-inset-bottom) + 8px), calc(var(--safe-bottom, 48px) + 8px));"></div>
    </div>
  </div>
{/if}
