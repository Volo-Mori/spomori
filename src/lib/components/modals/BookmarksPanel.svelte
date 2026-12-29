<script lang="ts">
  import { api } from "../../ipc";
  import { player, sendCmd } from "../../stores/player.svelte";
  import { pushToast } from "../../stores/ui.svelte";
  import { formatDuration, type BookmarkItem } from "../../types";
  import { Bookmark, Trash2, X } from "lucide-svelte";

  let { open = false, onclose }: { open: boolean; onclose: () => void } = $props();

  let items = $state<BookmarkItem[]>([]);
  let note = $state("");

  async function refresh() {
    try {
      items = await api.listBookmarks();
    } catch {}
  }

  $effect(() => {
    if (open) refresh();
  });

  async function pinNow() {
    const t = player.snapshot.currentTrack;
    if (!t) {
      pushToast("Play a track first to bookmark a timestamp.", "info");
      return;
    }
    try {
      const bm = await api.addBookmark(t.uri, Math.round(player.snapshot.positionMs), note.trim());
      items = [bm, ...items];
      note = "";
      pushToast(`Bookmarked ${formatDuration(bm.positionMs)}`, "info");
    } catch {
      pushToast("Failed to save bookmark", "error");
    }
  }

  async function jump(bm: BookmarkItem) {
    if (player.snapshot.currentTrack?.uri !== bm.trackUri) {
      await sendCmd({ type: "playTrack", trackUri: bm.trackUri });
      setTimeout(() => sendCmd({ type: "seek", positionMs: bm.positionMs }), 450);
    } else {
      await sendCmd({ type: "seek", positionMs: bm.positionMs });
    }
    onclose();
  }

  async function remove(id: number) {
    try {
      await api.deleteBookmark(id);
      items = items.filter((b) => b.id !== id);
    } catch {}
  }
</script>

{#if open}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4" role="dialog" aria-label="Timestamp Bookmarks">
    <div class="w-full max-w-md rounded-2xl bg-[#16161a] p-5 text-white shadow-2xl ring-1 ring-white/10">
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2 text-sm font-semibold">
          <Bookmark size={16} class="text-[#1DB954]" /> Timestamp Bookmarks
        </div>
        <button class="text-white/50 hover:text-white" onclick={onclose} aria-label="Close">
          <X size={16} />
        </button>
      </div>

      <div class="mt-4 flex gap-2">
        <input
          type="text"
          bind:value={note}
          placeholder="Optional note at {formatDuration(player.snapshot.positionMs)}…"
          class="flex-1 rounded-lg bg-white/5 px-3 py-2 text-xs text-white placeholder-white/35 outline-none ring-1 ring-white/10 focus:ring-white/30"
          onkeydown={(e) => e.key === "Enter" && pinNow()}
        />
        <button
          class="rounded-lg bg-[#1DB954] px-3.5 py-2 text-xs font-semibold text-black hover:brightness-110"
          onclick={pinNow}
        >
          Pin Now
        </button>
      </div>

      <div class="mt-4 max-h-72 space-y-1.5 overflow-y-auto pr-1">
        {#if items.length === 0}
          <div class="py-8 text-center text-xs text-white/40">No bookmarks yet. Press Ctrl+B anytime.</div>
        {:else}
          {#each items as bm (bm.id)}
            <div class="group flex items-center justify-between rounded-lg bg-white/[0.04] px-3 py-2 hover:bg-white/[0.08]">
              <button class="min-w-0 flex-1 text-left" onclick={() => jump(bm)}>
                <div class="flex items-center gap-2">
                  <span class="rounded bg-[#1DB954]/20 px-1.5 py-0.5 text-[11px] font-semibold text-[#1DB954] tabular-nums">
                    {formatDuration(bm.positionMs)}
                  </span>
                  <span class="truncate text-xs font-medium text-white">{bm.trackTitle}</span>
                </div>
                {#if bm.note}
                  <div class="mt-0.5 truncate text-[11px] text-white/55">{bm.note}</div>
                {/if}
              </button>
              <button
                class="ml-2 text-white/30 hover:text-red-400"
                onclick={() => remove(bm.id)}
                aria-label="Delete bookmark"
              >
                <Trash2 size={13} />
              </button>
            </div>
          {/each}
        {/if}
      </div>
    </div>
  </div>
{/if}
