<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { FileSpreadsheet, FolderArchive, Link2, X } from "lucide-svelte";
  import { api } from "../../ipc";
  import { refreshLibrary } from "../../stores/library.svelte";
  import { pushToast, ui } from "../../stores/ui.svelte";
  import type { ImportReport } from "../../types";

  let tab = $state<"exportify" | "gdpr" | "url">("exportify");
  let urlInput = $state("");
  let busy = $state(false);
  let lastReport = $state<ImportReport | null>(null);

  async function pickExportify() {
    const file = await open({
      multiple: false,
      filters: [{ name: "Exportify CSV or ZIP", extensions: ["csv", "zip"] }],
    });
    if (!file || typeof file !== "string") return;
    busy = true;
    try {
      lastReport = await api.importExportifyFile(file);
      await refreshLibrary();
      pushToast(`Imported ${lastReport.tracksImported} tracks`);
    } catch (e: any) {
      pushToast(e?.message ?? "Import failed", "error");
    } finally {
      busy = false;
    }
  }

  async function pickGdprZip() {
    const file = await open({
      multiple: false,
      filters: [{ name: "Spotify Data Export ZIP", extensions: ["zip"] }],
    });
    if (!file || typeof file !== "string") return;
    busy = true;
    try {
      lastReport = await api.importSpotifyGdprZip(file);
      await refreshLibrary();
      pushToast(`Imported ${lastReport.tracksImported} tracks across ${lastReport.playlistsCreated} playlists`);
    } catch (e: any) {
      pushToast(e?.message ?? "GDPR ZIP import failed", "error");
    } finally {
      busy = false;
    }
  }

  async function importUrl() {
    if (!urlInput.trim()) return;
    busy = true;
    try {
      lastReport = await api.importPublicPlaylistUrl(urlInput.trim());
      await refreshLibrary();
      pushToast(`Imported ${lastReport.tracksImported} tracks from URL`);
      urlInput = "";
    } catch (e: any) {
      pushToast(e?.message ?? "Playlist URL import failed", "error");
    } finally {
      busy = false;
    }
  }
</script>

{#if ui.importerOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => (ui.importerOpen = false)}
    class="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      class="w-full max-w-lg bg-[#181818] border border-white/10 rounded-xl shadow-2xl overflow-hidden"
    >
      <div class="flex items-center justify-between px-5 py-4 border-b border-white/[0.08]">
        <h3 class="text-base font-bold text-white">Import Library & Playlists</h3>
        <button onclick={() => (ui.importerOpen = false)} class="text-[#a7a7a7] hover:text-white cursor-pointer">
          <X class="w-5 h-5" />
        </button>
      </div>

      <div class="flex gap-1.5 px-5 pt-4">
        <button
          onclick={() => (tab = "exportify")}
          class="flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-semibold cursor-pointer
            {tab === 'exportify' ? 'bg-white text-black' : 'bg-[#242424] text-[#d4d4d4]'}"
        >
          <FileSpreadsheet class="w-3.5 h-3.5" /> Exportify
        </button>
        <button
          onclick={() => (tab = "gdpr")}
          class="flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-semibold cursor-pointer
            {tab === 'gdpr' ? 'bg-white text-black' : 'bg-[#242424] text-[#d4d4d4]'}"
        >
          <FolderArchive class="w-3.5 h-3.5" /> Spotify ZIP
        </button>
        <button
          onclick={() => (tab = "url")}
          class="flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs font-semibold cursor-pointer
            {tab === 'url' ? 'bg-white text-black' : 'bg-[#242424] text-[#d4d4d4]'}"
        >
          <Link2 class="w-3.5 h-3.5" /> Playlist URL
        </button>
      </div>

      <div class="p-5 space-y-4">
        {#if tab === "exportify"}
          <p class="text-sm text-[#b3b3b3]">
            Import any Exportify <code>.csv</code> or <code>.zip</code> bundle instantaneously. Tracks match to YouTube Music on-demand when played.
          </p>
          <button
            onclick={pickExportify}
            disabled={busy}
            class="h-10 px-5 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-sm font-bold cursor-pointer disabled:opacity-50"
          >
            {busy ? "Importing…" : "Choose CSV or ZIP"}
          </button>
        {:else if tab === "gdpr"}
          <p class="text-sm text-[#b3b3b3]">
            Select your official Spotify “Download Your Data” <code>.zip</code> containing <code>YourLibrary.json</code> and <code>Playlist*.json</code>.
          </p>
          <button
            onclick={pickGdprZip}
            disabled={busy}
            class="h-10 px-5 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-sm font-bold cursor-pointer disabled:opacity-50"
          >
            {busy ? "Importing…" : "Choose Spotify Export ZIP"}
          </button>
        {:else}
          <p class="text-sm text-[#b3b3b3]">
            Paste a public <code>open.spotify.com/playlist/…</code> URL or <code>spotify:playlist:…</code> URI.
          </p>
          <div class="flex gap-2">
            <input
              bind:value={urlInput}
              placeholder="https://open.spotify.com/playlist/..."
              class="flex-1 h-10 px-3 rounded-md bg-[#242424] text-sm text-white outline-none"
              onkeydown={(e) => e.key === "Enter" && importUrl()}
            />
            <button
              onclick={importUrl}
              disabled={busy || !urlInput.trim()}
              class="h-10 px-5 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-sm font-bold cursor-pointer disabled:opacity-50"
            >
              {busy ? "…" : "Import"}
            </button>
          </div>
        {/if}

        {#if lastReport}
          <div class="p-3 rounded-lg bg-[#1db954]/10 border border-[#1db954]/30 text-xs text-[#e5ffe9] space-y-1">
            <div class="font-bold">Import complete</div>
            <div>
              {lastReport.playlistsCreated} playlists · {lastReport.tracksImported} tracks · {lastReport.likedTracksImported} liked
            </div>
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}
