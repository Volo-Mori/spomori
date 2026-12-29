<script lang="ts">
  import { Play } from "lucide-svelte";
  import { api } from "../ipc";
  import { sendCmd } from "../stores/player.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import { formatDuration, type AlbumDetail } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";

  let { uri }: { uri: string } = $props();
  let album = $state<AlbumDetail | null>(null);
  let loading = $state(true);

  $effect(() => {
    loading = true;
    api
      .getAlbumDetail(uri)
      .then((d) => (album = d))
      .catch((e: any) => {
        album = null;
        pushToast(e?.message ?? "Failed to load album", "warn");
      })
      .finally(() => (loading = false));
  });
</script>

<div class="h-full overflow-y-auto">
  {#if loading}
    <div class="p-8 text-sm text-[#a7a7a7]">Loading album…</div>
  {:else if album}
    <div
      class="px-6 pt-7 pb-5 flex items-end gap-5"
      style="background: linear-gradient(180deg, {(album.accentHex ?? '#1db954')}33 0%, #121212 100%);"
    >
      <CachedImage src={album.artworkUrl} alt={album.name} className="w-44 h-44 shadow-2xl" />
      <div class="min-w-0 space-y-2">
        <div class="text-xs font-semibold uppercase tracking-wider text-white/80">Album</div>
        <h1 class="text-4xl font-extrabold text-white truncate">{album.name}</h1>
        <div class="text-sm text-[#d4d4d4]">
          {album.artistsDisplay} · {album.releaseDate ?? ""} · {album.tracks.length} tracks
        </div>
        <button
          onclick={() =>
            album &&
            sendCmd({
              type: "playContext",
              contextUri: album.uri,
              trackUris: album.tracks.map((t) => t.uri),
              startIndex: 0,
            })}
          class="w-12 h-12 rounded-full bg-[#1db954] hover:bg-[#1ed760] flex items-center justify-center cursor-pointer"
        >
          <Play class="w-5 h-5 fill-black text-black ml-0.5" />
        </button>
      </div>
    </div>

    <div class="px-6 py-3 space-y-0.5">
      {#each album.tracks as t, idx (t.uri)}
        <button
          onclick={() =>
            album &&
            sendCmd({
              type: "playContext",
              contextUri: album.uri,
              trackUris: album.tracks.map((x) => x.uri),
              startIndex: idx,
            })}
          class="w-full flex items-center gap-4 px-3 py-2.5 rounded-md hover:bg-white/[0.08] text-left cursor-pointer"
        >
          <span class="w-6 text-center text-sm text-[#a7a7a7] tabular-nums">{t.trackNumber ?? idx + 1}</span>
          <div class="min-w-0 flex-1">
            <div class="text-sm font-medium text-white truncate">{t.title}</div>
            <div class="text-xs text-[#a7a7a7] truncate">{t.artistsDisplay}</div>
          </div>
          <span class="text-xs font-mono text-[#a7a7a7] tabular-nums">{formatDuration(t.durationMs)}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>
