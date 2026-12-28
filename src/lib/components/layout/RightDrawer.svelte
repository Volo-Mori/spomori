<script lang="ts">
  import { GripVertical, ListMusic, MicVocal, Plus, Trash2, X } from "lucide-svelte";
  import { api } from "../../ipc";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { ui } from "../../stores/ui.svelte";
  import type { LyricsDoc } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let lyrics = $state<LyricsDoc | null>(null);
  let loadingLyrics = $state(false);
  let lastTrackUri = "";
  let dragFrom = $state<number | null>(null);
  let dragOver = $state<number | null>(null);
  let newQueueName = $state("");
  let addingQueue = $state(false);

  let activeTrack = $derived(player.snapshot.currentTrack);
  let posMs = $derived(player.snapshot.positionMs);

  let activeLineIdx = $derived.by(() => {
    if (!lyrics || !lyrics.synced || lyrics.lines.length === 0) return -1;
    let lo = 0;
    let hi = lyrics.lines.length - 1;
    let ans = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (lyrics.lines[mid].timeMs <= posMs) {
        ans = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    return ans;
  });

  $effect(() => {
    const uri = activeTrack?.uri ?? "";
    if (ui.drawer === "lyrics" && uri && uri !== lastTrackUri) {
      lastTrackUri = uri;
      loadingLyrics = true;
      lyrics = null;
      api
        .getLyrics(uri)
        .then((doc) => (lyrics = doc))
        .catch(() => (lyrics = null))
        .finally(() => (loadingLyrics = false));
    }
  });

  function onDrop(targetIdx: number) {
    if (dragFrom !== null && dragFrom !== targetIdx) {
      sendCmd({ type: "reorderQueue", fromIndex: dragFrom, toIndex: targetIdx });
    }
    dragFrom = null;
    dragOver = null;
  }
</script>

{#if ui.drawer !== "closed"}
  <aside class="hidden md:flex w-[310px] shrink-0 bg-[#121212] rounded-lg flex-col overflow-hidden">
    <div class="h-12 px-3 flex items-center justify-between border-b border-white/[0.06] shrink-0">
      <div class="flex gap-1">
        <button
          onclick={() => (ui.drawer = "lyrics")}
          class="flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs font-semibold cursor-pointer
            {ui.drawer === 'lyrics' ? 'bg-[#282828] text-white' : 'text-[#b3b3b3] hover:text-white'}"
        >
          <MicVocal class="w-3.5 h-3.5" /> Lyrics
        </button>
        <button
          onclick={() => (ui.drawer = "queue")}
          class="flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs font-semibold cursor-pointer
            {ui.drawer === 'queue' ? 'bg-[#282828] text-white' : 'text-[#b3b3b3] hover:text-white'}"
        >
          <ListMusic class="w-3.5 h-3.5" /> Queue
        </button>
      </div>
      <button
        onclick={() => (ui.drawer = "closed")}
        class="p-1 text-[#b3b3b3] hover:text-white cursor-pointer"
        title="Close panel"
      >
        <X class="w-4 h-4" />
      </button>
    </div>

    {#if ui.drawer === "lyrics"}
      <div class="flex-1 overflow-y-auto p-4 space-y-3">
        {#if !activeTrack}
          <div class="text-sm text-[#727272] pt-8 text-center">Play a track to see synced lyrics.</div>
        {:else if loadingLyrics}
          <div class="text-sm text-[#a7a7a7] pt-8 text-center">Loading lyrics from LRCLIB…</div>
        {:else if lyrics?.instrumental}
          <div class="text-sm text-[#a7a7a7] pt-8 text-center">Instrumental track</div>
        {:else if lyrics?.synced && lyrics.lines.length > 0}
          {#each lyrics.lines as line, idx}
            <button
              onclick={() => sendCmd({ type: "seek", positionMs: line.timeMs })}
              class="block w-full text-left text-[17px] leading-snug font-bold transition-colors cursor-pointer
                {idx === activeLineIdx
                ? 'text-[#1db954]'
                : idx < activeLineIdx
                  ? 'text-white/55 hover:text-white'
                  : 'text-white/80 hover:text-white'}"
            >
              {line.text || "♪"}
            </button>
          {/each}
        {:else if lyrics?.plainLyrics}
          <div class="text-sm leading-relaxed text-[#d4d4d4] whitespace-pre-wrap">
            {lyrics.plainLyrics}
          </div>
        {:else}
          <div class="text-sm text-[#727272] pt-8 text-center">No lyrics found for this track.</div>
        {/if}
      </div>
    {:else}
      <!-- Multi-Queue Workspaces Bar -->
      <div class="px-2 pt-2 pb-1 flex items-center gap-1 overflow-x-auto border-b border-white/[0.05] shrink-0">
        {#each player.queue.workspaces as ws (ws.id)}
          <div class="flex items-center gap-1 shrink-0 rounded-full px-2 py-0.5 text-[11px] {ws.isActive ? 'bg-[#1db954] text-black font-bold' : 'bg-[#232323] text-[#c4c4c4] hover:bg-[#2f2f2f]'}">
            <button
              onclick={() => sendCmd({ type: "switchQueue", id: ws.id })}
              class="cursor-pointer truncate max-w-24"
            >
              {ws.name} ({ws.trackCount})
            </button>
            {#if ws.id !== "default"}
              <button
                onclick={() => sendCmd({ type: "deleteQueue", id: ws.id })}
                class="opacity-70 hover:opacity-100 cursor-pointer"
                title="Delete queue"
              >
                ×
              </button>
            {/if}
          </div>
        {/each}
        {#if addingQueue}
          <input
            bind:value={newQueueName}
            placeholder="Name…"
            onblur={() => {
              if (newQueueName.trim()) sendCmd({ type: "createQueue", name: newQueueName.trim() });
              newQueueName = "";
              addingQueue = false;
            }}
            onkeydown={(e) => {
              if (e.key === "Enter" && newQueueName.trim()) {
                sendCmd({ type: "createQueue", name: newQueueName.trim() });
                newQueueName = "";
                addingQueue = false;
              }
              if (e.key === "Escape") {
                newQueueName = "";
                addingQueue = false;
              }
            }}
            class="w-20 h-5 px-1.5 rounded bg-[#2a2a2a] text-[10px] text-white outline-none"
          />
        {:else}
          <button
            onclick={() => (addingQueue = true)}
            class="p-0.5 rounded-full bg-[#232323] hover:bg-[#323232] text-[#b3b3b3] hover:text-white cursor-pointer shrink-0"
            title="New Queue Workspace"
          >
            <Plus class="w-3.5 h-3.5" />
          </button>
        {/if}
      </div>

      <div class="flex items-center justify-between px-3 py-2 text-xs text-[#a7a7a7]">
        <span>{player.queue.entries.length} tracks in queue</span>
        {#if player.queue.entries.length > player.queue.currentIndex + 1}
          <button
            onclick={() => sendCmd({ type: "clearUpNext" })}
            class="hover:text-white cursor-pointer"
          >
            Clear up next
          </button>
        {/if}
      </div>
      <div class="flex-1 overflow-y-auto px-2 pb-3 space-y-0.5">
        {#each player.queue.entries as entry, idx (entry.uid)}
          <div
            role="listitem"
            draggable="true"
            ondragstart={() => (dragFrom = idx)}
            ondragover={(e) => {
              e.preventDefault();
              dragOver = idx;
            }}
            ondrop={() => onDrop(idx)}
            ondragend={() => {
              dragFrom = null;
              dragOver = null;
            }}
            class="group flex items-center gap-2 p-1.5 rounded-md transition-colors
              {dragOver === idx ? 'border-t-2 border-[#1db954]' : ''}
              {idx === player.queue.currentIndex ? 'bg-[#242424]' : 'hover:bg-[#1f1f1f]'}"
          >
            <GripVertical class="w-3.5 h-3.5 text-[#5c5c5c] cursor-grab shrink-0" />
            <CachedImage
              src={player.queue.tracks[entry.trackUri]?.artworkUrl ?? null}
              alt={player.queue.tracks[entry.trackUri]?.title ?? ""}
              className="w-9 h-9"
            />
            <button
              onclick={() => sendCmd({ type: "jumpToQueueIndex", index: idx })}
              class="min-w-0 flex-1 text-left cursor-pointer"
            >
              <div class="text-xs font-semibold truncate {idx === player.queue.currentIndex ? 'text-[#1db954]' : 'text-white'}">
                {player.queue.tracks[entry.trackUri]?.title ?? entry.trackUri}
              </div>
              <div class="text-[11px] text-[#a7a7a7] truncate">
                {player.queue.tracks[entry.trackUri]?.artistsDisplay ?? ""}
              </div>
            </button>
            {#if idx !== player.queue.currentIndex}
              <button
                onclick={() => sendCmd({ type: "removeQueueItem", uid: entry.uid })}
                class="opacity-0 group-hover:opacity-100 p-1 text-[#727272] hover:text-white cursor-pointer"
                title="Remove"
              >
                <Trash2 class="w-3.5 h-3.5" />
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </aside>
{/if}
