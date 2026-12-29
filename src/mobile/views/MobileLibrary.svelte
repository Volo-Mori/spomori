<script lang="ts">
  import { ArrowDownUp, Download, Heart, Plus, Search, User } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library, refreshLibrary } from "../../lib/stores/library.svelte";
  import { navigate } from "../../lib/stores/router.svelte";
  import { pushToast } from "../../lib/stores/ui.svelte";
  import SafeArt from "../components/SafeArt.svelte";

  let chip = $state<"all" | "playlists" | "artists" | "albums" | "downloaded">("all");
  let sortAsc = $state(false);
  let creating = $state(false);
  let draft = $state("");
  let pullY = $state(0);
  let refreshing = $state(false);
  let startY = 0;
  let initial = $derived((library.auth.userName?.trim()?.[0] ?? "").toUpperCase());
  let sortedPlaylists = $derived(sortAsc ? [...library.playlists].sort((a, b) => a.name.localeCompare(b.name)) : library.playlists);
  let sortedArtists = $derived(sortAsc ? [...library.followedArtists].sort((a, b) => a.name.localeCompare(b.name)) : library.followedArtists);
  let sortedAlbums = $derived(sortAsc ? [...library.savedAlbums].sort((a, b) => a.name.localeCompare(b.name)) : library.savedAlbums);

  async function createPlaylist() {
    const name = draft.trim();
    if (!name) return;
    try {
      const pl = await api.createLocalPlaylist(name);
      await refreshLibrary();
      draft = "";
      creating = false;
      pushToast(`Created "${pl.name}"`);
      navigate({ view: "playlist", uri: pl.uri });
    } catch {
      pushToast("Could not create playlist", "error");
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="h-full overflow-y-auto overflow-x-hidden bg-[#121212] text-white"
  style="padding-bottom: calc(156px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"
  ontouchstart={(e) => { startY = (e.currentTarget as HTMLElement).scrollTop === 0 ? (e.touches[0]?.clientY ?? 0) : -1; }}
  ontouchmove={(e) => { if (startY > 0 && (e.currentTarget as HTMLElement).scrollTop === 0) { const dy = (e.touches[0]?.clientY ?? 0) - startY; if (dy > 0) pullY = Math.min(64, dy * 0.5); } }}
  ontouchend={async () => { if (pullY >= 46 && !refreshing) { refreshing = true; try { (window as unknown as { SpomoriAndroid?: { haptic?: (k: string) => void } }).SpomoriAndroid?.haptic?.("light"); } catch {} await refreshLibrary(); refreshing = false; } pullY = 0; startY = 0; }}
>
  {#if pullY > 8 || refreshing}
    <div class="flex justify-center items-center overflow-hidden" style="height: {refreshing ? 40 : pullY}px;">
      <span class="w-5 h-5 border-2 border-[#1db954]/30 border-t-[#1db954] rounded-full {refreshing ? 'animate-spin' : ''}"></span>
    </div>
  {/if}
  <!-- Header (1:1 Spotify 03-library.png) -->
  <div class="px-4 pt-3 pb-3 flex items-center justify-between gap-2">
    <div class="flex items-center gap-3 min-w-0">
      <button
        onclick={() => navigate({ view: "settings" })}
        class="w-8 h-8 rounded-full bg-[#e9148c] text-black text-xs font-extrabold flex items-center justify-center shrink-0 overflow-hidden cursor-pointer"
        aria-label="Settings"
      >
        {#if library.auth.avatarUrl}
          <img src={library.auth.avatarUrl} alt="" referrerpolicy="no-referrer" decoding="async" class="w-full h-full object-cover" />
        {:else if initial}{initial}{:else}<User class="w-4 h-4 text-white" />{/if}
      </button>
      <h1 class="text-[24px] font-bold tracking-[-0.02em] truncate">Your Library</h1>
    </div>
    <div class="flex items-center gap-1 shrink-0">
      <button onclick={() => navigate({ view: "search" })} class="w-10 h-10 flex items-center justify-center text-white cursor-pointer" aria-label="Search library">
        <Search class="w-[22px] h-[22px]" />
      </button>
      <button onclick={() => (creating = !creating)} class="w-10 h-10 flex items-center justify-center text-white cursor-pointer" aria-label="Create playlist">
        <Plus class="w-6 h-6" />
      </button>
    </div>
  </div>

  {#if creating}
    <div class="px-4 pb-3 flex gap-2">
      <input bind:value={draft} placeholder="Playlist name…" onkeydown={(e) => { if (e.key === "Enter") void createPlaylist(); }} class="min-w-0 flex-1 h-10 px-3 rounded-[6px] bg-[#2a2a2a] text-sm text-white outline-none" />
      <button onclick={() => void createPlaylist()} class="h-10 px-4 rounded-full bg-[#1db954] text-black text-xs font-bold shrink-0 cursor-pointer">Create</button>
    </div>
  {/if}

  <!-- Filter chips -->
  <div class="no-scrollbar flex gap-2 overflow-x-auto px-4 pb-3">
    {#each [
      { id: "playlists", label: "Playlists" },
      { id: "artists", label: "Artists" },
      { id: "albums", label: "Albums" },
      { id: "downloaded", label: "Downloaded" },
    ] as c (c.id)}
      <button
        onclick={() => (chip = chip === c.id ? "all" : (c.id as typeof chip))}
        class="h-8 px-3.5 rounded-full text-[13px] font-medium whitespace-nowrap shrink-0 cursor-pointer {chip === c.id ? 'bg-[#1db954] text-black font-bold' : 'bg-[#2a2a2a] text-white'}"
      >
        {c.label}
      </button>
    {/each}
  </div>

  <!-- Sort bar -->
  <button onclick={() => (sortAsc = !sortAsc)} class="px-4 py-2 flex items-center gap-2 text-[13px] font-semibold text-white cursor-pointer">
    <ArrowDownUp class="w-4 h-4" />
    <span>{sortAsc ? "A–Z" : "Recents"}</span>
  </button>

  <div class="px-4 space-y-3 pt-1">
    {#if chip === "all" || chip === "playlists"}
      <button onclick={() => navigate({ view: "liked" })} class="w-full flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform">
        <div class="w-[64px] h-[64px] rounded-[4px] bg-gradient-to-br from-[#450af5] via-[#6d5dfc] to-[#c4efd9] flex items-center justify-center shrink-0">
          <Heart class="w-7 h-7 text-white fill-white" />
        </div>
        <div class="min-w-0">
          <div class="text-[16px] font-medium text-[#1db954] truncate">Liked Songs</div>
          <div class="text-[13px] text-[#b3b3b3] tabular-nums">Playlist · {library.likedUris.size} songs</div>
        </div>
      </button>
    {/if}

    {#if chip === "all" || chip === "downloaded"}
      <button onclick={() => navigate({ view: "downloads" })} class="w-full flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform">
        <div class="w-[64px] h-[64px] rounded-[4px] bg-[#006450] flex items-center justify-center shrink-0">
          <Download class="w-7 h-7 text-[#1db954]" />
        </div>
        <div class="min-w-0">
          <div class="text-[16px] font-medium text-white truncate">Downloads</div>
          <div class="text-[13px] text-[#b3b3b3] tabular-nums">Offline · {library.downloadedUris.size} songs</div>
        </div>
      </button>
    {/if}

    {#if chip === "all" || chip === "playlists"}
      {#each sortedPlaylists as pl (pl.uri)}
        <button onclick={() => navigate({ view: "playlist", uri: pl.uri })} class="w-full flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform">
          <SafeArt src={pl.artworkUrl} alt={pl.name} className="w-[64px] h-[64px]" />
          <div class="min-w-0">
            <div class="text-[16px] font-medium text-white truncate">{pl.name}</div>
            <div class="text-[13px] text-[#b3b3b3] truncate">Playlist · {pl.ownerName || "You"}</div>
          </div>
        </button>
      {/each}
    {/if}

    {#if chip === "all" || chip === "artists"}
      {#each sortedArtists as ar (ar.uri)}
        <button onclick={() => navigate({ view: "artist", uri: ar.uri })} class="w-full flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform">
          <SafeArt src={ar.artworkUrl} alt={ar.name} rounded="rounded-full" className="w-[64px] h-[64px]" />
          <div class="min-w-0">
            <div class="text-[16px] font-medium text-white truncate">{ar.name}</div>
            <div class="text-[13px] text-[#b3b3b3]">Artist</div>
          </div>
        </button>
      {/each}
    {/if}

    {#if chip === "all" || chip === "albums"}
      {#each sortedAlbums as al (al.uri)}
        <button onclick={() => navigate({ view: "album", uri: al.uri })} class="w-full flex items-center gap-3 text-left cursor-pointer active:scale-[0.99] transition-transform">
          <SafeArt src={al.artworkUrl} alt={al.name} className="w-[64px] h-[64px]" />
          <div class="min-w-0">
            <div class="text-[16px] font-medium text-white truncate">{al.name}</div>
            <div class="text-[13px] text-[#b3b3b3] truncate">Album · {al.artistsDisplay}</div>
          </div>
        </button>
      {/each}
    {/if}
  </div>
</div>
