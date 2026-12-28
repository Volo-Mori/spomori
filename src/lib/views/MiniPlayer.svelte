<script lang="ts">
  import { api } from "../ipc";
  import { initPlayerStore, player, sendCmd } from "../stores/player.svelte";
  import type { LyricsDoc } from "../types";
  import { Play, Pause, SkipBack, SkipForward, X } from "lucide-svelte";

  let lyrics = $state<LyricsDoc | null>(null);
  let loadedUri = $state("");

  $effect(() => {
    initPlayerStore();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" || (e.altKey && e.shiftKey && e.key.toLowerCase() === "m")) {
        e.preventDefault();
        api.closeMiniPlayer().catch(() => {});
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  let track = $derived(player.snapshot.currentTrack);
  let isPlaying = $derived(player.snapshot.status === "playing");
  let posMs = $derived(player.snapshot.positionMs);

  $effect(() => {
    if (!track || track.uri === loadedUri) return;
    loadedUri = track.uri;
    lyrics = null;
    api.getLyrics(track.uri).then((d) => (lyrics = d)).catch(() => {});
  });

  let liveLine = $derived.by(() => {
    if (!lyrics?.synced || lyrics.lines.length === 0) return track?.artistsDisplay ?? "";
    let best = "";
    for (const l of lyrics.lines) {
      if (l.timeMs <= posMs + 100) best = l.text;
      else break;
    }
    return best || track?.artistsDisplay || "";
  });
</script>

<div
  class="flex h-screen w-screen select-none items-center gap-3 overflow-hidden bg-[#121216] px-3 text-white ring-1 ring-white/10"
  data-tauri-drag-region
>
  {#if track?.artworkUrl}
    <img
      src={track.artworkUrl}
      alt={track.title}
      class="h-14 w-14 shrink-0 rounded-lg object-cover"
      data-tauri-drag-region
    />
  {:else}
    <div
      class="flex h-14 w-14 shrink-0 items-center justify-center rounded-lg bg-white/10 text-lg text-white/40"
      data-tauri-drag-region
    >
      ♪
    </div>
  {/if}

  <div class="min-w-0 flex-1" data-tauri-drag-region>
    <div class="truncate text-sm font-semibold leading-tight" data-tauri-drag-region>
      {track?.title ?? "Spomori"}
    </div>
    <div class="mt-0.5 truncate text-xs text-white/60" data-tauri-drag-region>
      {liveLine}
    </div>
    <div class="mt-1.5 flex items-center gap-3">
      <button
        class="text-white/70 hover:text-white"
        onclick={() => sendCmd({ type: "previous" })}
        aria-label="Previous"
      >
        <SkipBack size={14} />
      </button>
      <button
        class="flex h-6 w-6 items-center justify-center rounded-full bg-white text-black"
        onclick={() => sendCmd({ type: "togglePlayPause" })}
        aria-label={isPlaying ? "Pause" : "Play"}
      >
        {#if isPlaying}
          <Pause size={12} />
        {:else}
          <Play size={12} class="translate-x-[0.5px]" />
        {/if}
      </button>
      <button
        class="text-white/70 hover:text-white"
        onclick={() => sendCmd({ type: "next" })}
        aria-label="Next"
      >
        <SkipForward size={14} />
      </button>
    </div>
  </div>

  <button
    class="self-start pt-2 text-white/45 transition hover:text-white"
    onclick={() => api.closeMiniPlayer()}
    aria-label="Close mini-player"
  >
    <X size={14} />
  </button>
</div>
