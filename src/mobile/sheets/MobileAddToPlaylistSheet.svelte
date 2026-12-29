<script lang="ts">
  import { Check, Plus, X } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, refreshLibrary } from "../../lib/stores/library.svelte";
  import { pushToast, ui } from "../../lib/stores/ui.svelte";
  import SafeArt from "../components/SafeArt.svelte";

  let track = $derived(ui.addToPlaylistTrack);
  let memberUris = $state<Set<string>>(new Set());
  let creating = $state(false);
  let draft = $state("");
  let localPlaylists = $derived(library.playlists.filter((p) => p.source === "local"));

  function haptic() {
    try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {}
  }

  $effect(() => {
    const uri = track?.uri;
    creating = false;
    draft = "";
    if (!uri) { memberUris = new Set(); return; }
    api.getLocalPlaylistUrisForTrack(uri).then((list) => {
      if (ui.addToPlaylistTrack?.uri === uri) memberUris = new Set(list);
    }).catch(() => {});
  });

  function close() { ui.addToPlaylistTrack = null; }

  async function togglePlaylist(plUri: string, plName: string) {
    const cur = track;
    if (!cur) return;
    haptic();
    const has = memberUris.has(plUri);
    const next = new Set(memberUris);
    if (has) next.delete(plUri);
    else next.add(plUri);
    memberUris = next;
    try {
      if (has) {
        await api.removeTrackFromPlaylist(plUri, cur.uri);
        pushToast(`Removed from "${plName}"`);
      } else {
        await api.addTracksToPlaylist(plUri, [cur.uri]);
        pushToast(`Added to "${plName}"`);
      }
      await refreshLibrary();
    } catch {
      pushToast("Could not update playlist", "error");
    }
  }

  async function createAndAdd() {
    const cur = track;
    const name = draft.trim();
    if (!cur || !name) return;
    haptic();
    try {
      const pl = await api.createLocalPlaylist(name);
      await api.addTracksToPlaylist(pl.uri, [cur.uri]);
      const next = new Set(memberUris);
      next.add(pl.uri);
      memberUris = next;
      draft = "";
      creating = false;
      await refreshLibrary();
      pushToast(`Added to "${pl.name}"`);
    } catch {
      pushToast("Could not create playlist", "error");
    }
  }
</script>

{#if track}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-[70] bg-black/65 flex items-end" onclick={close}>
    <div class="w-full max-h-[80vh] rounded-t-[20px] bg-[#1E1E1E] border-t border-white/10 text-white flex flex-col shadow-2xl" onclick={(e) => e.stopPropagation()}>
      <div class="shrink-0 px-4 pt-2.5 pb-3 border-b border-white/10">
        <div class="w-9 h-1 rounded-full bg-white/25 mx-auto mb-2.5"></div>
        <div class="flex items-center justify-between">
          <h3 class="text-[16px] font-bold">Add to playlist</h3>
          <button onclick={close} class="w-8 h-8 flex items-center justify-center text-[#b3b3b3] cursor-pointer" aria-label="Close"><X class="w-5 h-5" /></button>
        </div>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto px-4 py-2 space-y-1">
        {#if creating}
          <div class="flex gap-2 py-2">
            <input bind:value={draft} placeholder="New playlist name…" onkeydown={(e) => { if (e.key === "Enter") void createAndAdd(); }} class="min-w-0 flex-1 h-10 px-3 rounded-[6px] bg-white/10 text-sm outline-none" />
            <button onclick={() => void createAndAdd()} class="h-10 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Create</button>
          </div>
        {:else}
          <button onclick={() => (creating = true)} class="w-full h-14 flex items-center gap-3 text-left cursor-pointer">
            <div class="w-11 h-11 rounded-[4px] bg-[#2a2a2a] flex items-center justify-center shrink-0">
              <Plus class="w-5 h-5 text-[#1db954]" />
            </div>
            <span class="text-[15px] font-semibold">New playlist</span>
          </button>
        {/if}

        {#each localPlaylists as pl (pl.uri)}
          <button onclick={() => void togglePlaylist(pl.uri, pl.name)} class="w-full h-14 flex items-center gap-3 text-left cursor-pointer">
            <SafeArt src={pl.artworkUrl} alt={pl.name} className="w-11 h-11" />
            <div class="min-w-0 flex-1">
              <div class="text-[15px] font-medium truncate">{pl.name}</div>
              <div class="text-[12px] text-[#b3b3b3] tabular-nums">{pl.trackCount} songs</div>
            </div>
            {#if memberUris.has(pl.uri)}
              <span class="w-6 h-6 rounded-full bg-[#1db954] text-black flex items-center justify-center shrink-0"><Check class="w-3.5 h-3.5 stroke-[3]" /></span>
            {:else}
              <span class="w-6 h-6 rounded-full border border-white/30 shrink-0"></span>
            {/if}
          </button>
        {:else}
          <div class="py-4 text-center text-xs text-[#b3b3b3]">Create your first local playlist above.</div>
        {/each}
      </div>

      <div class="shrink-0 bg-[#1E1E1E]" style="height: max(56px, calc(env(safe-area-inset-bottom) + 8px), calc(var(--safe-bottom, 48px) + 8px));"></div>
    </div>
  </div>
{/if}
