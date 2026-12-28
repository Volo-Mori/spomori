<script lang="ts">
  import { RefreshCw, Upload } from "lucide-svelte";
  import { api } from "../ipc";
  import { library } from "../stores/library.svelte";
  import { navigate } from "../stores/router.svelte";
  import { pushToast, ui } from "../stores/ui.svelte";
  import type { HomeShelf } from "../types";
  import ShelfRow from "../components/library/ShelfRow.svelte";

  let shelves = $state<HomeShelf[]>([]);
  let loading = $state(true);

  async function load() {
    loading = true;
    try {
      shelves = await api.getHomeShelves();
    } catch (e: any) {
      shelves = [];
      pushToast(e?.message ?? "Failed to load Home feed", "warn");
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    library.auth.authenticated;
    load();
  });

  let greeting = $derived.by(() => {
    const h = new Date().getHours();
    if (h < 12) return "Good morning";
    if (h < 18) return "Good afternoon";
    return "Good evening";
  });
</script>

<div class="p-6 overflow-y-auto h-full">
  <div class="flex items-center justify-between mb-6">
    <h1 class="text-3xl font-extrabold text-white tracking-tight">{greeting}</h1>
    <button
      onclick={load}
      class="p-2 rounded-full text-[#a7a7a7] hover:text-white hover:bg-white/10 cursor-pointer"
      title="Refresh Home"
    >
      <RefreshCw class="w-4 h-4 {loading ? 'animate-spin' : ''}" />
    </button>
  </div>

  {#if !loading && shelves.length === 0}
    <div class="rounded-xl bg-[#181818] border border-white/[0.06] p-8 max-w-2xl space-y-4">
      <h2 class="text-xl font-bold text-white">Welcome to Spomori</h2>
      <p class="text-sm text-[#b3b3b3] leading-relaxed">
        Zero-bloat, ad-free Spotify experience powered by pure Rust. Connect your Spotify account to load your real Home feed, Daily Mixes, Discover Weekly, and Liked Songs—or import playlists via Exportify CSV / Spotify Data ZIP, or just search right away via YouTube Music.
      </p>
      <div class="flex flex-wrap gap-3 pt-1">
        <button
          onclick={() => navigate({ view: "settings" })}
          class="h-10 px-5 rounded-full bg-[#1db954] hover:bg-[#1ed760] text-black text-sm font-bold cursor-pointer"
        >
          Connect Spotify
        </button>
        <button
          onclick={() => (ui.importerOpen = true)}
          class="h-10 px-5 rounded-full bg-[#2a2a2a] hover:bg-[#363636] text-white text-sm font-semibold flex items-center gap-2 cursor-pointer"
        >
          <Upload class="w-4 h-4" /> Import Playlists
        </button>
        <button
          onclick={() => navigate({ view: "search" })}
          class="h-10 px-5 rounded-full bg-transparent border border-white/20 hover:border-white/50 text-white text-sm font-semibold cursor-pointer"
        >
          Browse via Search
        </button>
      </div>
    </div>
  {:else}
    {#each shelves as shelf (shelf.id)}
      <ShelfRow title={shelf.title} items={shelf.items} />
    {/each}
  {/if}
</div>
