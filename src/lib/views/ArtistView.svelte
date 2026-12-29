<script lang="ts">
  import { Play } from "lucide-svelte";
  import { api } from "../ipc";
  import { sendCmd } from "../stores/player.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import { formatDuration, type ArtistDetail } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
  import ShelfRow from "../components/library/ShelfRow.svelte";

  let { uri }: { uri: string } = $props();
  let artist = $state<ArtistDetail | null>(null);
  let loading = $state(true);

  $effect(() => {
    loading = true;
    api
      .getArtistDetail(uri)
      .then((d) => (artist = d))
      .catch((e: any) => {
        artist = null;
        pushToast(e?.message ?? "Failed to load artist", "warn");
      })
      .finally(() => (loading = false));
  });
</script>

<div class="h-full overflow-y-auto">
  {#if loading}
    <div class="p-8 text-sm text-[#a7a7a7]">Loading artist…</div>
  {:else if artist}
    <div
      class="px-6 pt-8 pb-6 flex items-end gap-6"
      style="background: linear-gradient(180deg, {(artist.accentHex ?? '#1db954')}33 0%, #121212 100%);"
    >
      <CachedImage src={artist.artworkUrl} alt={artist.name} rounded="rounded-full" className="w-44 h-44 shadow-2xl" />
      <div class="min-w-0 space-y-2">
        <div class="text-xs font-semibold uppercase tracking-wider text-white/80">Artist</div>
        <h1 class="text-5xl font-extrabold text-white truncate">{artist.name}</h1>
        {#if artist.monthlyListeners}
          <div class="text-sm text-[#d4d4d4]">
            {artist.monthlyListeners.toLocaleString()} monthly listeners
          </div>
        {/if}
      </div>
    </div>

    <div class="p-6 space-y-8">
      {#if artist.topTracks.length > 0}
        <section>
          <h2 class="text-xl font-bold text-white mb-3">Popular</h2>
          <div class="space-y-0.5">
            {#each artist.topTracks.slice(0, 8) as t, idx (t.uri)}
              <button
                onclick={() =>
                  artist &&
                  sendCmd({
                    type: "playContext",
                    contextUri: artist.uri,
                    trackUris: artist.topTracks.map((x) => x.uri),
                    startIndex: idx,
                  })}
                class="w-full group flex items-center gap-3 px-3 py-2 rounded-md hover:bg-white/[0.08] text-left cursor-pointer"
              >
                <span class="w-5 text-sm text-[#a7a7a7] text-center">{idx + 1}</span>
                <CachedImage src={t.artworkUrl} alt={t.title} className="w-10 h-10" />
                <div class="min-w-0 flex-1">
                  <div class="text-sm font-medium text-white truncate">{t.title}</div>
                </div>
                <Play class="w-4 h-4 text-white opacity-0 group-hover:opacity-100" />
                <span class="text-xs font-mono text-[#a7a7a7] w-11 text-right tabular-nums">{formatDuration(t.durationMs)}</span>
              </button>
            {/each}
          </div>
        </section>
      {/if}

      {#if artist.albums.length > 0}
        <ShelfRow title="Albums" items={artist.albums} />
      {/if}
      {#if artist.singles.length > 0}
        <ShelfRow title="Singles & EPs" items={artist.singles} />
      {/if}
      {#if artist.relatedArtists.length > 0}
        <ShelfRow title="Fans also like" items={artist.relatedArtists} />
      {/if}
    </div>
  {/if}
</div>
