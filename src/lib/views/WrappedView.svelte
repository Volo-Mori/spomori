<script lang="ts">
  import { api } from "../ipc";
  import { sendCmd } from "../stores/player.svelte";
  import type { WrappedStats } from "../types";
  import { Flame, Clock, Play, SkipForward } from "lucide-svelte";

  let range = $state<"7d" | "30d" | "all">("30d");
  let stats = $state<WrappedStats | null>(null);
  let loading = $state(false);

  let maxHour = $derived(
    stats ? Math.max(1, ...stats.hourlyPlays) : 1
  );

  async function load(r: "7d" | "30d" | "all") {
    range = r;
    loading = true;
    try {
      stats = await api.getWrappedStats(r);
    } catch {
      stats = null;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    load(range);
  });
</script>

<div class="mx-auto max-w-5xl space-y-8 px-6 py-8">
  <div class="flex flex-wrap items-end justify-between gap-4">
    <div>
      <h1 class="text-3xl font-bold tracking-tight text-white">Wrapped Anytime</h1>
      <p class="mt-1 text-sm text-white/55">100% local SQLite listening analytics — zero tracking.</p>
    </div>
    <div class="flex rounded-full bg-white/5 p-1 ring-1 ring-white/10">
      {#each [["7d", "7 Days"], ["30d", "30 Days"], ["all", "All-Time"]] as [val, label]}
        <button
          class="rounded-full px-4 py-1.5 text-xs font-semibold transition {range === val
            ? 'bg-white text-black'
            : 'text-white/65 hover:text-white'}"
          onclick={() => load(val as "7d" | "30d" | "all")}
        >
          {label}
        </button>
      {/each}
    </div>
  </div>

  {#if loading && !stats}
    <div class="py-16 text-center text-sm text-white/45">Crunching your stats…</div>
  {:else if stats}
    <!-- Hero stat cards -->
    <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
      <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
        <div class="flex items-center gap-2 text-xs font-medium uppercase tracking-wider text-white/50">
          <Clock size={14} /> Listening Time
        </div>
        <div class="mt-2 text-3xl font-bold text-white">{stats.totalMinutes} <span class="text-base font-normal text-white/50">min</span></div>
      </div>
      <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
        <div class="flex items-center gap-2 text-xs font-medium uppercase tracking-wider text-white/50">
          <Play size={14} /> Total Plays
        </div>
        <div class="mt-2 text-3xl font-bold text-white">{stats.totalPlays}</div>
      </div>
      <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
        <div class="flex items-center gap-2 text-xs font-medium uppercase tracking-wider text-white/50">
          <Flame size={14} /> Current Streak
        </div>
        <div class="mt-2 text-3xl font-bold text-white">{stats.currentStreakDays} <span class="text-base font-normal text-white/50">{stats.currentStreakDays === 1 ? "day" : "days"}</span></div>
      </div>
    </div>

    <!-- 24-hour listening heatmap -->
    <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
      <div class="mb-4 text-sm font-semibold text-white">24-Hour Listening Rhythm</div>
      <div class="grid h-28 grid-cols-24 items-end gap-1" style="grid-template-columns: repeat(24, minmax(0, 1fr));">
        {#each stats.hourlyPlays as count, hr}
          <div class="group flex h-full flex-col items-center justify-end gap-1" title="{hr}:00 — {count} plays">
            <div
              class="w-full rounded-sm transition-all"
              style="height: {Math.max(4, Math.round((count / maxHour) * 100))}%; background-color: #1DB954; opacity: {count === 0 ? 0.14 : 0.35 + (count / maxHour) * 0.65};"
            ></div>
            {#if hr % 6 === 0}
              <span class="text-[10px] text-white/40">{hr}h</span>
            {:else}
              <span class="text-[10px] opacity-0">.</span>
            {/if}
          </div>
        {/each}
      </div>
    </div>

    <!-- Top Tracks & Top Artists -->
    <div class="grid grid-cols-1 gap-6 md:grid-cols-2">
      <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
        <div class="mb-3 text-sm font-semibold text-white">Top Tracks</div>
        {#if stats.topTracks.length === 0}
          <p class="text-xs text-white/40">Play some music to populate this list.</p>
        {:else}
          <div class="space-y-2">
            {#each stats.topTracks as t, i}
              <button
                class="flex w-full items-center gap-3 rounded-lg p-2 text-left transition hover:bg-white/5"
                onclick={() => sendCmd({ type: "playTrack", trackUri: t.uri })}
              >
                <span class="w-5 text-xs font-semibold text-white/40">{i + 1}</span>
                <div class="min-w-0 flex-1">
                  <div class="truncate text-sm font-medium text-white">{t.title}</div>
                  <div class="truncate text-xs text-white/50">{t.artistsDisplay}</div>
                </div>
                <span class="text-xs text-white/50">{Math.round(t.listenedMs / 60000)}m · {t.playCount}×</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>

      <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
        <div class="mb-3 text-sm font-semibold text-white">Top Artists</div>
        {#if stats.topArtists.length === 0}
          <p class="text-xs text-white/40">No artist stats yet.</p>
        {:else}
          <div class="space-y-2">
            {#each stats.topArtists as a, i}
              <div class="flex items-center justify-between rounded-lg px-2 py-2">
                <div class="flex min-w-0 items-center gap-3">
                  <span class="w-5 text-xs font-semibold text-white/40">{i + 1}</span>
                  <span class="truncate text-sm font-medium text-white">{a.name}</span>
                </div>
                <span class="text-xs text-white/50">{Math.round(a.listenedMs / 60000)}m · {a.playCount}×</span>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>

    <!-- Most skipped tracks -->
    {#if stats.mostSkipped.length > 0}
      <div class="rounded-2xl bg-white/[0.04] p-5 ring-1 ring-white/[0.07]">
        <div class="mb-3 flex items-center gap-2 text-sm font-semibold text-white">
          <SkipForward size={15} class="text-white/50" /> Most Skipped
        </div>
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
          {#each stats.mostSkipped.slice(0, 6) as t}
            <div class="flex items-center justify-between rounded-lg bg-white/[0.03] px-3 py-2">
              <div class="min-w-0">
                <div class="truncate text-xs font-medium text-white">{t.title}</div>
                <div class="truncate text-[11px] text-white/45">{t.artistsDisplay}</div>
              </div>
              <span class="ml-2 text-xs text-white/45">{t.playCount} skips</span>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  {/if}
</div>
