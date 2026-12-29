<script lang="ts">
  import { Disc3, Music, Search, Users, X } from "lucide-svelte";
  import { api } from "../../ipc";
  import { library } from "../../stores/library.svelte";
  import { sendCmd } from "../../stores/player.svelte";
  import { navigate } from "../../stores/router.svelte";
  import { ui } from "../../stores/ui.svelte";
  import type { SearchResults } from "../../types";

  let query = $state("");
  let results = $state<SearchResults | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let inputEl = $state<HTMLInputElement | null>(null);

  let localPlaylists = $derived(
    library.playlists
      .filter((p) => !query.trim() || p.name.toLowerCase().includes(query.trim().toLowerCase()))
      .slice(0, 6)
  );

  $effect(() => {
    if (ui.quickJumpOpen) {
      query = "";
      results = null;
      setTimeout(() => inputEl?.focus(), 20);
    }
  });

  let searchSeq = 0;

  function onInput() {
    if (timer) clearTimeout(timer);
    const q = query.trim();
    if (!q) {
      searchSeq += 1;
      results = null;
      return;
    }
    const seq = ++searchSeq;
    timer = setTimeout(async () => {
      try {
        const next = await api.searchCatalog(q, 6);
        if (seq === searchSeq) results = next;
      } catch {}
    }, 180);
  }

  function close() {
    ui.quickJumpOpen = false;
  }
</script>

{#if ui.quickJumpOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={close}
    class="fixed inset-0 z-50 bg-black/70 backdrop-blur-xs flex items-start justify-center pt-[12vh]"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      class="w-full max-w-xl bg-[#181818] border border-white/10 rounded-xl shadow-2xl overflow-hidden"
    >
      <div class="flex items-center gap-3 px-4 h-12 border-b border-white/[0.08]">
        <Search class="w-4 h-4 text-[#a7a7a7]" />
        <input
          bind:this={inputEl}
          bind:value={query}
          oninput={onInput}
          placeholder="Jump to playlist, song, album, artist, or view…"
          class="flex-1 bg-transparent text-sm text-white placeholder:text-[#7a7a7a] outline-none"
          onkeydown={(e) => {
            if (e.key === "Escape") close();
            if (e.key === "Enter" && query.trim()) {
              navigate({ view: "search", query: query.trim() });
              close();
            }
          }}
        />
        <button onclick={close} class="text-[#a7a7a7] hover:text-white cursor-pointer">
          <X class="w-4 h-4" />
        </button>
      </div>

      <div class="max-h-[55vh] overflow-y-auto p-2 space-y-1">
        {#if !query.trim()}
          <div class="px-2 py-1 text-[11px] uppercase tracking-wider text-[#727272]">Quick Navigation</div>
          {#each [
            { label: "Home", route: { view: "home" as const } },
            { label: "Liked Songs", route: { view: "liked" as const } },
            { label: "Downloads (Offline)", route: { view: "downloads" as const } },
            { label: "Recently Played", route: { view: "history" as const } },
            { label: "Settings & DSP", route: { view: "settings" as const } },
          ] as item}
            <button
              onclick={() => {
                navigate(item.route);
                close();
              }}
              class="w-full text-left px-3 py-2 rounded-md text-sm text-[#e0e0e0] hover:bg-[#282828] cursor-pointer"
            >
              {item.label}
            </button>
          {/each}
        {/if}

        {#if localPlaylists.length > 0}
          <div class="px-2 pt-2 pb-1 text-[11px] uppercase tracking-wider text-[#727272]">Playlists</div>
          {#each localPlaylists as pl (pl.uri)}
            <button
              onclick={() => {
                navigate({ view: "playlist", uri: pl.uri });
                close();
              }}
              class="w-full flex items-center gap-2.5 px-3 py-2 rounded-md text-sm text-white hover:bg-[#282828] cursor-pointer text-left"
            >
              <Disc3 class="w-4 h-4 text-[#1db954] shrink-0" />
              <span class="truncate">{pl.name}</span>
              <span class="ml-auto text-xs text-[#727272]">{pl.trackCount}</span>
            </button>
          {/each}
        {/if}

        {#if results && results.tracks.length > 0}
          <div class="px-2 pt-2 pb-1 text-[11px] uppercase tracking-wider text-[#727272]">Tracks ({results.source})</div>
          {#each results.tracks.slice(0, 5) as t (t.uri)}
            <button
              onclick={() => {
                sendCmd({ type: "playTrack", trackUri: t.uri });
                close();
              }}
              class="w-full flex items-center gap-2.5 px-3 py-2 rounded-md text-sm text-white hover:bg-[#282828] cursor-pointer text-left"
            >
              <Music class="w-4 h-4 text-[#a7a7a7] shrink-0" />
              <span class="truncate">{t.title}</span>
              <span class="text-xs text-[#727272] truncate ml-auto">{t.artistsDisplay}</span>
            </button>
          {/each}
        {/if}

        {#if results && results.artists.length > 0}
          <div class="px-2 pt-2 pb-1 text-[11px] uppercase tracking-wider text-[#727272]">Artists</div>
          {#each results.artists.slice(0, 3) as a (a.uri)}
            <button
              onclick={() => {
                navigate({ view: "artist", uri: a.uri });
                close();
              }}
              class="w-full flex items-center gap-2.5 px-3 py-2 rounded-md text-sm text-white hover:bg-[#282828] cursor-pointer text-left"
            >
              <Users class="w-4 h-4 text-[#a7a7a7] shrink-0" />
              <span class="truncate">{a.title}</span>
            </button>
          {/each}
        {/if}
      </div>
    </div>
  </div>
{/if}
