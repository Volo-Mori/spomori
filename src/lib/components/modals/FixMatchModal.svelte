<script lang="ts">
  import { Check, RotateCcw, Search, X } from "lucide-svelte";
  import { api } from "../../ipc";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import { formatDuration, type MatchCandidate } from "../../types";
  import CachedImage from "../common/CachedImage.svelte";

  let customQuery = $state("");
  let candidates = $state<MatchCandidate[]>([]);
  let loading = $state(false);
  let lastUri = "";

  $effect(() => {
    const t = ui.fixMatchTrack;
    if (t && t.uri !== lastUri) {
      lastUri = t.uri;
      customQuery = `${t.artistsDisplay} ${t.title}`;
      loadCandidates();
    } else if (!t) {
      lastUri = "";
    }
  });

  let loadSeq = 0;

  async function loadCandidates(q?: string, targetUri?: string) {
    const uri = targetUri ?? ui.fixMatchTrack?.uri;
    if (!uri) return;
    const seq = ++loadSeq;
    loading = true;
    try {
      const next = await api.getMatchCandidates(uri, q);
      if (seq === loadSeq && ui.fixMatchTrack?.uri === uri) {
        candidates = next;
      }
    } catch (e: any) {
      if (seq === loadSeq && ui.fixMatchTrack?.uri === uri) {
        pushToast(e?.message ?? "Failed to search alternate sources", "error");
      }
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  async function pin(cand: MatchCandidate) {
    const t = ui.fixMatchTrack;
    if (!t) return;
    const targetUri = t.uri;
    try {
      await api.pinTrackMatch(targetUri, cand, true);
      pushToast(`Pinned "${cand.title}" permanently`);
      if (ui.fixMatchTrack?.uri === targetUri) ui.fixMatchTrack = null;
    } catch (e: any) {
      pushToast(e?.message ?? "Failed to pin match", "error");
    }
  }

  async function resetMatch() {
    const t = ui.fixMatchTrack;
    if (!t) return;
    const targetUri = t.uri;
    await api.clearTrackMatch(targetUri);
    pushToast("Cleared saved match — will re-match automatically");
    if (ui.fixMatchTrack?.uri === targetUri) {
      loadCandidates(undefined, targetUri);
    }
  }
</script>

{#if ui.fixMatchTrack}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => (ui.fixMatchTrack = null)}
    class="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      class="w-full max-w-2xl bg-[#181818] border border-white/10 rounded-xl shadow-2xl overflow-hidden flex flex-col max-h-[80vh]"
    >
      <div class="flex items-center justify-between px-5 py-4 border-b border-white/[0.08]">
        <div class="min-w-0">
          <h3 class="text-base font-bold text-white">Fix Audio Match</h3>
          <p class="text-xs text-[#a7a7a7] truncate">
            {ui.fixMatchTrack.title} — {ui.fixMatchTrack.artistsDisplay} ({formatDuration(ui.fixMatchTrack.durationMs)})
          </p>
        </div>
        <button onclick={() => (ui.fixMatchTrack = null)} class="text-[#a7a7a7] hover:text-white cursor-pointer">
          <X class="w-5 h-5" />
        </button>
      </div>

      <div class="flex flex-wrap sm:flex-nowrap gap-2 px-3 sm:px-5 py-3 border-b border-white/[0.06]">
        <input
          bind:value={customQuery}
          onkeydown={(e) => e.key === "Enter" && loadCandidates(customQuery)}
          placeholder="Search YouTube Music manually…"
          class="min-w-0 flex-1 basis-full sm:basis-auto h-9 px-3 rounded-md bg-[#242424] text-sm text-white outline-none"
        />
        <button
          onclick={() => loadCandidates(customQuery)}
          class="h-9 px-3 rounded-md bg-[#2a2a2a] hover:bg-[#363636] text-xs font-semibold text-white flex items-center gap-1.5 shrink-0 cursor-pointer"
        >
          <Search class="w-3.5 h-3.5" /> Search
        </button>
        <button
          onclick={resetMatch}
          class="h-9 px-3 rounded-md bg-[#242424] hover:bg-[#303030] text-xs text-[#b3b3b3] flex items-center gap-1 shrink-0 cursor-pointer"
          title="Clear pinned match"
        >
          <RotateCcw class="w-3.5 h-3.5" /> Reset
        </button>
      </div>

      <div class="flex-1 overflow-y-auto p-3 space-y-1.5">
        {#if loading}
          <div class="text-sm text-[#a7a7a7] text-center py-10">Searching YouTube Music…</div>
        {:else if candidates.length === 0}
          <div class="text-sm text-[#727272] text-center py-10">No candidates found.</div>
        {:else}
          {#each candidates as c (c.videoId)}
            <div class="flex items-center gap-3 p-2.5 rounded-lg bg-[#202020] hover:bg-[#2a2a2a] transition-colors">
              <CachedImage src={c.thumbnailUrl} alt={c.title} className="w-11 h-11" />
              <div class="min-w-0 flex-1">
                <div class="text-sm font-medium text-white truncate flex items-center gap-2">
                  <span class="truncate">{c.title}</span>
                  {#if c.isAtv}
                    <span class="text-[10px] font-bold px-1.5 py-0.5 rounded bg-[#1db954]/20 text-[#1db954] shrink-0">ATV</span>
                  {/if}
                </div>
                <div class="text-xs text-[#a7a7a7] truncate">
                  {c.artist} · {formatDuration(c.durationMs)}
                  {#if c.durationDeltaMs !== 0}
                    <span class="ml-1 {Math.abs(c.durationDeltaMs) > 7000 ? 'text-amber-400' : 'text-[#8c8c8c]'}">
                      ({c.durationDeltaMs > 0 ? "+" : ""}{(c.durationDeltaMs / 1000).toFixed(1)}s)
                    </span>
                  {/if}
                  · {(c.score * 100).toFixed(0)}%
                </div>
              </div>
              <button
                onclick={() => pin(c)}
                class="h-8 px-3 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-xs font-bold flex items-center gap-1 cursor-pointer shrink-0"
              >
                <Check class="w-3.5 h-3.5" /> Pin
              </button>
            </div>
          {/each}
        {/if}
      </div>
    </div>
  </div>
{/if}
