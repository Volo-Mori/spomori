<script lang="ts">
  import { Download, Heart, Pin, Plus, User } from "lucide-svelte";
  import { api } from "../ipc";
  import { library, refreshLibrary } from "../stores/library.svelte";
  import { navigate } from "../stores/router.svelte";
  import { pushToast } from "../stores/ui.svelte";
  import CachedImage from "../components/common/CachedImage.svelte";

  let chip = $state<"all" | "playlists" | "downloads" | "artists">("all");
  let creating = $state(false);
  let newName = $state("");
  let userInitial = $derived((library.auth.userName?.trim()?.[0] ?? "").toUpperCase());

  async function createPl() {
    const name = newName.trim();
    if (!name) return;
    try {
      const pl = await api.createLocalPlaylist(name);
      await refreshLibrary();
      newName = "";
      creating = false;
      pushToast(`Created "${pl.name}"`);
    } catch (e: any) {
      pushToast(e?.message ?? "Create failed", "error");
    }
  }
</script>

<div class="flex flex-col h-full overflow-y-auto overflow-x-hidden pb-32 px-4 pt-3">
  <div class="flex items-center justify-between mb-3">
    <div class="flex items-center gap-2.5">
      <button onclick={() => navigate({ view: "settings" })} class="w-8 h-8 rounded-full bg-[#1db954] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer" aria-label="Settings">
        {#if library.auth.avatarUrl}
          <img src={library.auth.avatarUrl} alt="" class="w-full h-full object-cover" />
        {:else if userInitial}{userInitial}{:else}<User class="w-4 h-4" />{/if}
      </button>
      <h1 class="text-[22px] font-bold text-white tracking-tight">Your Library</h1>
    </div>
    <button onclick={() => (creating = !creating)} class="w-10 h-10 -mr-2 flex items-center justify-center text-white cursor-pointer" aria-label="Create playlist">
      <Plus class="w-6 h-6" />
    </button>
  </div>

  {#if creating}
    <div class="flex gap-2 mb-3">
      <input bind:value={newName} placeholder="Playlist name…" onkeydown={(e) => { if (e.key === "Enter") createPl(); }} class="min-w-0 flex-1 h-10 px-3 rounded-md bg-[#282828] text-sm text-white outline-none" />
      <button onclick={createPl} class="h-10 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Create</button>
    </div>
  {/if}

  <div class="no-scrollbar flex gap-2 overflow-x-auto py-1.5 pb-3 shrink-0">
    {#each [["all", "All"], ["playlists", "Playlists"], ["downloads", "Downloads"], ["artists", "Artists"]] as [id, label]}
      <button onclick={() => (chip = id as typeof chip)} class="h-8 px-3.5 rounded-full text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer {chip === id ? 'bg-[#1db954] text-black' : 'bg-[#2a2a2a] text-white'}">{label}</button>
    {/each}
  </div>

  <div class="text-xs text-white/80 font-medium mb-2">⇅ Recents</div>

  <div class="space-y-2">
    {#if chip === "all" || chip === "playlists"}
      <button onclick={() => navigate({ view: "liked" })} class="w-full h-16 flex items-center gap-3 text-left cursor-pointer">
        <div class="w-14 h-14 rounded-[4px] bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] flex items-center justify-center shrink-0">
          <Heart class="w-6 h-6 text-white fill-white" />
        </div>
        <div class="min-w-0">
          <div class="text-[15px] font-medium text-white truncate">Liked Songs</div>
          <div class="text-[13px] text-[#b3b3b3] flex items-center gap-1 truncate">
            <Pin class="w-3 h-3 text-[#1db954] shrink-0" />
            <span>Playlist · {library.likedUris.size} songs</span>
          </div>
        </div>
      </button>
    {/if}

    {#if chip === "all" || chip === "downloads"}
      <button onclick={() => navigate({ view: "downloads" })} class="w-full h-16 flex items-center gap-3 text-left cursor-pointer">
        <div class="w-14 h-14 rounded-[4px] bg-[#0f4c3a] flex items-center justify-center shrink-0">
          <Download class="w-6 h-6 text-[#1db954]" />
        </div>
        <div class="min-w-0">
          <div class="text-[15px] font-medium text-white truncate">Downloads</div>
          <div class="text-[13px] text-[#b3b3b3] truncate">Offline pinned audio</div>
        </div>
      </button>
    {/if}

    {#if chip === "all" || chip === "playlists"}
      {#each library.playlists as pl (pl.uri)}
        <button onclick={() => navigate({ view: "playlist", uri: pl.uri })} class="w-full h-16 flex items-center gap-3 text-left cursor-pointer">
          <CachedImage src={pl.artworkUrl} alt={pl.name} rounded="rounded-[4px]" className="w-14 h-14 shrink-0" />
          <div class="min-w-0">
            <div class="text-[15px] font-medium text-white truncate">{pl.name}</div>
            <div class="text-[13px] text-[#b3b3b3] truncate">
              {pl.trackCount > 0 ? `Playlist · ${pl.trackCount} songs` : "Playlist"}
            </div>
          </div>
        </button>
      {/each}
    {/if}

    {#if chip === "artists"}
      {#each library.followedArtists as ar (ar.uri)}
        <button onclick={() => navigate({ view: "artist", uri: ar.uri })} class="w-full h-16 flex items-center gap-3 text-left cursor-pointer">
          <CachedImage src={ar.artworkUrl} alt={ar.name} rounded="rounded-full" className="w-14 h-14 shrink-0" />
          <div class="min-w-0">
            <div class="text-[15px] font-medium text-white truncate">{ar.name}</div>
            <div class="text-[13px] text-[#b3b3b3] truncate">Artist</div>
          </div>
        </button>
      {/each}
    {/if}
  </div>
</div>
