<script lang="ts">
  import { ArrowLeft, Ban, MoreVertical } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { goBack } from "../../lib/stores/router.svelte";
  import { ui } from "../../lib/stores/ui.svelte";
  import type { HistoryTrackItem } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";
  import SwipeTrackRow from "../components/SwipeTrackRow.svelte";

  let items = $state<HistoryTrackItem[]>([]);
  let loading = $state(true);

  $effect(() => {
    loading = true;
    api.listListeningHistory(120)
      .then((res) => (items = res))
      .catch(() => (items = []))
      .finally(() => (loading = false));
  });

  let groups = $derived.by(() => {
    const now = new Date();
    const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const yesterdayStart = todayStart - 86_400_000;
    const today: HistoryTrackItem[] = [];
    const yesterday: HistoryTrackItem[] = [];
    const earlier: HistoryTrackItem[] = [];
    for (const item of items) {
      if (item.playedAt >= todayStart) today.push(item);
      else if (item.playedAt >= yesterdayStart) yesterday.push(item);
      else earlier.push(item);
    }
    return [
      { label: "Today", rows: today },
      { label: "Yesterday", rows: yesterday },
      { label: "Earlier", rows: earlier },
    ].filter((g) => g.rows.length > 0);
  });
</script>

<div class="h-full overflow-y-auto overflow-x-hidden bg-[#121212] text-white" style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
  <div class="px-4 pt-3 pb-3 flex items-center gap-3 sticky top-0 z-20 bg-[#121212]/95">
    <button onclick={goBack} class="w-9 h-9 rounded-full bg-[#242424] flex items-center justify-center cursor-pointer" aria-label="Back">
      <ArrowLeft class="w-5 h-5" />
    </button>
    <h1 class="text-[22px] font-bold">Recently Played</h1>
  </div>

  {#if loading}
    <div class="px-4 py-10 text-sm text-[#b3b3b3] text-center">Loading history…</div>
  {:else if groups.length === 0}
    <div class="px-4 py-12 text-sm text-[#b3b3b3] text-center">No listening history yet.</div>
  {:else}
    <div class="px-4 space-y-5">
      {#each groups as g (g.label)}
        <section>
          <h2 class="text-[16px] font-bold text-white mb-2">{g.label}</h2>
          {#each g.rows as item, idx (item.track.uri + ":" + item.playedAt + ":" + idx)}
            <SwipeTrackRow trackUri={item.track.uri} trackTitle={item.track.title}>
              <div class="h-[60px] flex items-center gap-3 {library.hiddenUris.has(item.track.uri) ? 'opacity-40' : ''}">
                <button
                  onclick={() => {
                    if (library.hiddenUris.has(item.track.uri)) {
                      ui.actionSheetContext = null;
                      ui.actionSheetTrack = item.track;
                      return;
                    }
                    void sendCmd({ type: "playTrack", trackUri: item.track.uri });
                  }}
                  class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
                >
                  <SafeArt src={item.track.artworkUrl} videoId={item.track.matchedVideoId} alt={item.track.title} className="w-[48px] h-[48px]" />
                  <div class="min-w-0 flex-1">
                    <div class="text-[15px] font-medium truncate {library.hiddenUris.has(item.track.uri) ? 'text-[#b3b3b3]' : player.snapshot.currentTrack?.uri === item.track.uri ? 'text-[#1db954]' : 'text-white'}">{item.track.title}</div>
                    <div class="text-[13px] text-[#b3b3b3] truncate flex items-center gap-1.5">
                      {#if library.hiddenUris.has(item.track.uri)}
                        <span class="inline-flex items-center gap-0.5 text-[10px] font-bold text-rose-400 shrink-0"><Ban class="w-3 h-3" /> Hidden</span>
                      {/if}
                      <span class="truncate">{item.track.artistsDisplay}</span>
                    </div>
                  </div>
                </button>
                <button onclick={() => { ui.actionSheetContext = null; ui.actionSheetTrack = item.track; }} class="w-10 h-10 -mr-2 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More">
                  <MoreVertical class="w-5 h-5" />
                </button>
              </div>
            </SwipeTrackRow>
          {/each}
        </section>
      {/each}
    </div>
  {/if}
</div>
