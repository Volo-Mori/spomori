<script lang="ts">
  import { api } from "../../lib/ipc";
  import type { WrappedStats } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let range = $state<"7d" | "30d" | "all">("30d");
  let stats = $state<WrappedStats | null>(null);

  $effect(() => {
    const r = range;
    api.getWrappedStats(r).then((s) => { if (range === r) stats = s; }).catch(() => {});
  });
</script>

<div class="h-full overflow-y-auto bg-[#121212] text-white px-4 pt-3" style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
  <h1 class="text-[24px] font-bold tracking-[-0.02em] mb-3">Wrapped Anytime</h1>
  <div class="flex gap-2 mb-4">
    {#each [["7d", "7 days"], ["30d", "30 days"], ["all", "All time"]] as [id, label]}
      <button onclick={() => (range = id as typeof range)} class="h-8 px-4 rounded-full text-xs font-semibold cursor-pointer {range === id ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2a2a2a] text-white'}">{label}</button>
    {/each}
  </div>

  {#if stats}
    <div class="grid grid-cols-3 gap-2 mb-5">
      <div class="rounded-[10px] bg-[#1e1e1e] p-3">
        <div class="text-[22px] font-extrabold text-[#1db954] tabular-nums">{stats.totalMinutes}</div>
        <div class="text-[11px] text-[#b3b3b3]">Minutes</div>
      </div>
      <div class="rounded-[10px] bg-[#1e1e1e] p-3">
        <div class="text-[22px] font-extrabold tabular-nums">{stats.totalPlays}</div>
        <div class="text-[11px] text-[#b3b3b3]">Plays</div>
      </div>
      <div class="rounded-[10px] bg-[#1e1e1e] p-3">
        <div class="text-[22px] font-extrabold tabular-nums">{stats.currentStreakDays}</div>
        <div class="text-[11px] text-[#b3b3b3]">{stats.currentStreakDays === 1 ? "Day" : "Days"}</div>
      </div>
    </div>

    {#if stats.topTracks.length > 0}
      <h2 class="text-[18px] font-bold mb-2">Top tracks</h2>
      <div class="space-y-2 mb-6">
        {#each stats.topTracks.slice(0, 8) as t, i (t.uri)}
          <div class="flex items-center gap-3">
            <span class="w-4 text-xs text-[#b3b3b3] tabular-nums">{i + 1}</span>
            <SafeArt src={t.artworkUrl} alt={t.title} className="w-11 h-11" />
            <div class="min-w-0 flex-1">
              <div class="text-[14px] font-medium truncate">{t.title}</div>
              <div class="text-[12px] text-[#b3b3b3] truncate tabular-nums">{t.artistsDisplay} · {t.playCount} plays</div>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {:else}
    <div class="py-10 text-sm text-[#b3b3b3]">Loading listening stats…</div>
  {/if}
</div>
