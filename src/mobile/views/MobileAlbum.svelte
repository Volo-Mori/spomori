<script lang="ts">
  import { ArrowLeft, Ban, MoreVertical, Play } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { goBack, navigate } from "../../lib/stores/router.svelte";
  import { ui } from "../../lib/stores/ui.svelte";
  import { formatDuration, type AlbumDetail } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";

  let { uri }: { uri: string } = $props();
  let album = $state<AlbumDetail | null>(null);
  let loading = $state(true);

  $effect(() => {
    const req = uri;
    loading = true;
    api.getAlbumDetail(req).then((d) => { if (uri === req) album = d; }).catch(() => { if (uri === req) album = null; }).finally(() => { if (uri === req) loading = false; });
  });
</script>

<div class="h-full overflow-y-auto bg-[#121212] text-white" style="padding-bottom: calc(156px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));">
  {#if loading}
    <div class="p-6 text-sm text-[#b3b3b3]">Loading album…</div>
  {:else if album}
    <div class="px-4 pt-3 pb-4" style="background: linear-gradient(180deg, {(album.accentHex ?? '#333333')}aa 0%, #121212 100%);">
      <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/35 flex items-center justify-center mb-3 cursor-pointer" aria-label="Back">
        <ArrowLeft class="w-5 h-5" />
      </button>
      <SafeArt src={album.artworkUrl} alt={album.name} rounded="rounded-[6px]" className="w-[210px] h-[210px] mx-auto shadow-2xl mb-4" />
      <h1 class="text-[24px] font-bold tracking-[-0.02em]">{album.name}</h1>
      <button onclick={() => navigate({ view: "artist", uri: album?.artists?.[0]?.uri || `name:${album?.artistsDisplay ?? ""}` })} class="text-[14px] font-semibold text-white/90 mt-1 cursor-pointer">
        {album.artistsDisplay}
      </button>
      <div class="text-[12px] text-[#b3b3b3] mt-0.5 tabular-nums">Album · {album.releaseDate?.slice(0, 4) ?? ""} · {album.tracks.length} songs</div>
      <div class="flex justify-end mt-2">
        <button onclick={() => album && sendCmd({ type: "playContext", contextUri: album.uri, trackUris: album.tracks.map((t) => t.uri), startIndex: 0 })} class="w-12 h-12 rounded-full bg-[#1db954] text-black flex items-center justify-center cursor-pointer active:scale-95 transition-transform" aria-label="Play album">
          <Play class="w-6 h-6 fill-black ml-0.5" />
        </button>
      </div>
    </div>
    <div class="px-4 space-y-1">
      {#each album.tracks as t, i (t.uri)}
        <div class="h-[58px] flex items-center gap-3 {library.hiddenUris.has(t.uri) ? 'opacity-40' : ''}">
          <button onclick={() => { if (library.hiddenUris.has(t.uri)) { ui.actionSheetContext = null; ui.actionSheetTrack = t; return; } album && sendCmd({ type: "playContext", contextUri: album.uri, trackUris: album.tracks.map((x) => x.uri), startIndex: i }); }} class="min-w-0 flex-1 text-left cursor-pointer">
            <div class="text-[15px] font-medium truncate {library.hiddenUris.has(t.uri) ? 'text-[#b3b3b3]' : player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">{t.title}</div>
            <div class="text-[13px] text-[#b3b3b3] truncate tabular-nums flex items-center gap-1.5">
              {#if library.hiddenUris.has(t.uri)}<span class="inline-flex items-center gap-0.5 text-[10px] font-bold text-rose-400 shrink-0"><Ban class="w-3 h-3" /> Hidden</span>{/if}
              <span class="truncate">{t.artistsDisplay} · {formatDuration(t.durationMs)}</span>
            </div>
          </button>
          <button onclick={() => { ui.actionSheetContext = null; ui.actionSheetTrack = t; }} class="w-10 h-10 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More">
            <MoreVertical class="w-5 h-5" />
          </button>
        </div>
      {/each}
    </div>
  {:else}
    <div class="p-6 text-sm text-[#b3b3b3]">Album unavailable.</div>
  {/if}
</div>
