<script lang="ts">
  import { Ban, MoreVertical, Play, User } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { navigate } from "../../lib/stores/router.svelte";
  import { ui } from "../../lib/stores/ui.svelte";
  import type { Track, WrappedStats, WrappedTopTrack } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";
  import SwipeTrackRow from "../components/SwipeTrackRow.svelte";

  let range = $state<"7d" | "30d" | "all">("30d");
  let stats = $state<WrappedStats | null>(null);

  $effect(() => {
    const r = range;
    api.getWrappedStats(r).then((s) => { if (range === r) stats = s; }).catch(() => {});
  });

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  function playTop(idx: number) {
    if (!stats?.topTracks.length) return;
    haptic();
    void sendCmd({
      type: "playContext",
      contextUri: `wrapped:${range}`,
      trackUris: stats.topTracks.map((t) => t.uri),
      startIndex: idx,
    });
  }

  function toMenuTrack(t: WrappedTopTrack): Track {
    const src = t.uri.startsWith("ytm:") ? "ytm" : "spotify";
    const id = t.uri.split(":").pop() ?? t.uri;
    return {
      uri: t.uri,
      source: src,
      sourceId: id,
      title: t.title,
      artists: [{ uri: `name:${t.artistsDisplay}`, name: t.artistsDisplay }],
      artistsDisplay: t.artistsDisplay,
      albumUri: null,
      albumName: "",
      trackNumber: null,
      discNumber: null,
      durationMs: 0,
      isrc: null,
      explicit: false,
      artworkUrl: t.artworkUrl,
      accentHex: null,
      loudnessLufs: null,
      replaygainDb: null,
      isLiked: false,
      isPinnedAudio: false,
      matchedVideoId: src === "ytm" ? id : null,
    };
  }
</script>

<div class="h-full overflow-y-auto overflow-x-hidden bg-[#121212] text-white px-4 pt-3" style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
  <div class="flex items-center justify-between gap-2 mb-3">
    <h1 class="text-[24px] font-bold tracking-[-0.02em] truncate">Wrapped Anytime</h1>
    {#if stats?.topTracks.length}
      <button onclick={() => playTop(0)} class="h-8 px-3.5 rounded-full bg-[#1db954] text-black text-xs font-bold flex items-center gap-1.5 whitespace-nowrap shrink-0 cursor-pointer active:scale-95 transition-transform">
        <Play class="w-3.5 h-3.5 fill-black" /> Play
      </button>
    {/if}
  </div>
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
      <div class="space-y-1.5 mb-6">
        {#each stats.topTracks.slice(0, 10) as t, i (t.uri)}
          <SwipeTrackRow trackUri={t.uri} trackTitle={t.title}>
            <div class="h-[58px] flex items-center gap-2.5 {library.hiddenUris.has(t.uri) ? 'opacity-40' : ''}">
              <button onclick={() => { if (library.hiddenUris.has(t.uri)) { ui.actionSheetContext = null; ui.actionSheetTrack = toMenuTrack(t); return; } playTop(i); }} class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer active:scale-[0.99] transition-transform">
                <span class="w-4 text-xs text-[#b3b3b3] tabular-nums shrink-0 text-center">{i + 1}</span>
                <SafeArt src={t.artworkUrl} alt={t.title} className="w-11 h-11" />
                <div class="min-w-0 flex-1">
                  <div class="text-[14px] font-medium truncate flex items-center gap-1.5 {library.hiddenUris.has(t.uri) ? 'text-[#b3b3b3]' : player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">
                    {#if player.snapshot.currentTrack?.uri === t.uri && !library.hiddenUris.has(t.uri)}
                      <span class="eq-bars {player.snapshot.status === 'playing' ? '' : 'paused'}" aria-hidden="true"><span></span><span></span><span></span></span>
                    {/if}
                    <span class="truncate">{t.title}</span>
                  </div>
                  <div class="text-[12px] text-[#b3b3b3] truncate tabular-nums flex items-center gap-1.5">
                    {#if library.hiddenUris.has(t.uri)}<span class="inline-flex items-center gap-0.5 text-[10px] font-bold text-rose-400 shrink-0"><Ban class="w-3 h-3" /> Hidden</span>{/if}
                    <span class="truncate">{t.artistsDisplay} · {t.playCount} {t.playCount === 1 ? "play" : "plays"}</span>
                  </div>
                </div>
              </button>
              <button onclick={() => { ui.actionSheetContext = null; ui.actionSheetTrack = toMenuTrack(t); }} class="w-9 h-9 -mr-1 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More">
                <MoreVertical class="w-4 h-4" />
              </button>
            </div>
          </SwipeTrackRow>
        {/each}
      </div>
    {/if}

    {#if stats.topArtists.length > 0}
      <h2 class="text-[18px] font-bold mb-2">Top artists</h2>
      <div class="space-y-2 mb-4">
        {#each stats.topArtists.slice(0, 8) as ar, i (ar.name)}
          <button
            onclick={() => { haptic(); navigate({ view: "artist", uri: `name:${ar.name}` }); }}
            class="w-full h-[54px] flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform"
          >
            <span class="w-4 text-xs text-[#b3b3b3] tabular-nums shrink-0 text-center">{i + 1}</span>
            <div class="w-11 h-11 rounded-full bg-[#282828] flex items-center justify-center shrink-0">
              <User class="w-5 h-5 text-white/60" />
            </div>
            <div class="min-w-0 flex-1">
              <div class="text-[14px] font-semibold text-white truncate">{ar.name}</div>
              <div class="text-[12px] text-[#b3b3b3] tabular-nums">{ar.playCount} {ar.playCount === 1 ? "play" : "plays"} · {Math.round(ar.listenedMs / 60000)} min</div>
            </div>
          </button>
        {/each}
      </div>
    {/if}
  {:else}
    <div class="py-10 text-sm text-[#b3b3b3]">Loading listening stats…</div>
  {/if}
</div>
