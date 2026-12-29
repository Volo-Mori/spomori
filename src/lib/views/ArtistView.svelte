<script lang="ts">
  import { ArrowLeft, BadgeCheck, MoreVertical, Play, Shuffle } from "lucide-svelte";
  import { api } from "../ipc";
  import { player, sendCmd } from "../stores/player.svelte";
  import { goBack, navigate } from "../stores/router.svelte";
  import { pushToast, ui } from "../stores/ui.svelte";
  import { formatDuration, type ArtistDetail } from "../types";
  import CachedImage from "../components/common/CachedImage.svelte";
  import ShelfRow from "../components/library/ShelfRow.svelte";

  let { uri }: { uri: string } = $props();
  let artist = $state<ArtistDetail | null>(null);
  let loading = $state(true);
  let tab = $state<"music" | "releases" | "about">("music");
  let showAllPopular = $state(false);
  let expandBio = $state(false);
  let scrolledPastHero = $state(false);

  $effect(() => {
    const target = uri;
    loading = true;
    tab = "music";
    showAllPopular = false;
    expandBio = false;
    scrolledPastHero = false;
    api
      .getArtistDetail(target)
      .then((d) => {
        if (uri === target) artist = d;
      })
      .catch((e: any) => {
        if (uri === target) {
          artist = null;
          pushToast(e?.message ?? "Failed to load artist", "warn");
        }
      })
      .finally(() => {
        if (uri === target) loading = false;
      });
  });

  function playAll(shuffle = false) {
    if (!artist || artist.topTracks.length === 0) return;
    if (shuffle) void sendCmd({ type: "setShuffle", enabled: true });
    void sendCmd({
      type: "playContext",
      contextUri: artist.uri,
      trackUris: artist.topTracks.map((x) => x.uri),
      startIndex: 0,
    });
  }

  let visibleTracks = $derived(
    artist ? artist.topTracks.slice(0, showAllPopular ? 10 : 5) : []
  );
  let accent = $derived(artist?.accentHex ?? "#2c3e50");
</script>

<div class="relative h-full flex flex-col bg-[#121212]">
  <!-- Collapsing sticky top bar (mobile) -->
  <div
    class="flex md:hidden items-center justify-between px-4 h-14 absolute top-0 left-0 right-0 z-30 transition-opacity duration-200 {scrolledPastHero
      ? 'opacity-100 pointer-events-auto shadow-lg'
      : 'opacity-0 pointer-events-none'}"
    style="background: {accent};"
  >
    <button onclick={goBack} class="w-9 h-9 rounded-full bg-black/30 flex items-center justify-center text-white cursor-pointer" aria-label="Back">
      <ArrowLeft class="w-5 h-5" />
    </button>
    <span class="text-[16px] font-bold text-white truncate px-3 flex-1 text-center">{artist?.name ?? "Artist"}</span>
    <button onclick={() => playAll(false)} class="w-10 h-10 rounded-full bg-[#1db954] text-black flex items-center justify-center cursor-pointer" aria-label="Play">
      <Play class="w-5 h-5 fill-black ml-0.5" />
    </button>
  </div>

  <div
    class="flex-1 min-h-0 overflow-y-auto"
    onscroll={(e) => (scrolledPastHero = (e.currentTarget as HTMLElement).scrollTop > 210)}
    style="padding-bottom: calc(148px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"
  >
    {#if loading}
      <div class="p-8 text-sm text-[#a7a7a7]">Loading artist…</div>
    {:else if artist}
      <!-- Full-bleed Hero Banner -->
      <div class="relative h-[280px] md:h-[320px] w-full overflow-hidden">
        {#if artist.artworkUrl}
          <img src={artist.artworkUrl} alt={artist.name} class="w-full h-full object-cover object-center" />
        {:else}
          <div class="w-full h-full" style="background: linear-gradient(135deg, {accent}, #121212);"></div>
        {/if}
        <div class="absolute inset-0 bg-gradient-to-t from-[#121212] via-black/25 to-black/35"></div>

        <button
          onclick={goBack}
          class="absolute top-3 left-4 w-9 h-9 rounded-full bg-black/45 flex items-center justify-center text-white cursor-pointer md:hidden"
          aria-label="Back"
        >
          <ArrowLeft class="w-5 h-5" />
        </button>

        <div class="absolute bottom-4 left-4 right-4 md:left-6 md:bottom-6">
          <div class="flex items-center gap-1.5 text-xs font-medium text-white/90 mb-1">
            <BadgeCheck class="w-4 h-4 text-[#3b82f6] fill-[#3b82f6]/20" />
            <span>Verified Artist</span>
          </div>
          <h1 class="text-[40px] md:text-6xl font-extrabold text-white tracking-[-0.03em] leading-none truncate">
            {artist.name}
          </h1>
          {#if artist.monthlyListeners}
            <div class="text-xs md:text-sm text-[#d4d4d4] mt-2 tabular-nums">
              {artist.monthlyListeners.toLocaleString()} monthly listeners
            </div>
          {/if}
        </div>
      </div>

      <!-- Action Bar -->
      <div class="px-4 md:px-6 pt-3 pb-4 flex items-center justify-between gap-3" style="background: linear-gradient(180deg, {accent}44 0%, #121212 100%);">
        <div class="flex items-center gap-3">
          <button
            onclick={() => navigate({ view: "search", query: artist?.name ?? "" })}
            class="h-8 px-4 rounded-full border border-white/40 text-xs font-bold text-white cursor-pointer active:scale-95 transition-transform"
          >
            Follow
          </button>
        </div>
        <div class="flex items-center gap-3">
          <button onclick={() => playAll(true)} class="p-2 text-[#b3b3b3] hover:text-[#1db954] cursor-pointer" aria-label="Shuffle">
            <Shuffle class="w-6 h-6" />
          </button>
          <button
            onclick={() => playAll(false)}
            class="w-12 h-12 rounded-full bg-[#1db954] text-black flex items-center justify-center shadow-lg active:scale-95 transition-transform cursor-pointer"
            aria-label="Play"
          >
            <Play class="w-6 h-6 fill-black ml-0.5" />
          </button>
        </div>
      </div>

      <!-- Tab Bar -->
      <div class="flex gap-6 px-4 md:px-6 border-b border-white/[0.08] text-sm font-semibold">
        {#each ["music", "releases", "about"] as t}
          <button
            onclick={() => (tab = t as "music" | "releases" | "about")}
            class="pb-2.5 capitalize cursor-pointer relative {tab === t ? 'text-white' : 'text-[#b3b3b3]'}"
          >
            {t}
            {#if tab === t}
              <span class="absolute left-0 right-0 bottom-0 h-[2.5px] rounded-full bg-[#1db954]"></span>
            {/if}
          </button>
        {/each}
      </div>

      <div class="px-4 md:px-6 pt-5 space-y-7">
        {#if tab === "music" || tab === "releases"}
          {#if tab === "music" && artist.topTracks.length > 0}
            <section>
              <h2 class="text-[19px] font-bold text-white mb-3">Popular</h2>
              <div class="space-y-0.5">
                {#each visibleTracks as t, idx (t.uri)}
                  <div class="group flex items-center gap-3 h-14 rounded-[6px] hover:bg-white/[0.06] px-1">
                    <span class="w-5 text-sm text-[#a7a7a7] text-center tabular-nums shrink-0">{idx + 1}</span>
                    <button
                      onclick={() =>
                        artist &&
                        sendCmd({
                          type: "playContext",
                          contextUri: artist.uri,
                          trackUris: artist.topTracks.map((x) => x.uri),
                          startIndex: idx,
                        })}
                      class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer"
                    >
                      <CachedImage src={t.artworkUrl} alt={t.title} rounded="rounded-[4px]" className="w-12 h-12 md:w-10 md:h-10 shrink-0" />
                      <div class="min-w-0 flex-1">
                        <div class="text-[15px] md:text-sm font-medium truncate flex items-center gap-1.5 {player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">
                          {#if player.snapshot.currentTrack?.uri === t.uri}
                            <span class="eq-bars {player.snapshot.status === 'playing' ? '' : 'paused'}" aria-hidden="true"><span></span><span></span><span></span></span>
                          {/if}
                          <span class="truncate">{t.title}</span>
                        </div>
                        {#if t.albumName}
                          <div class="text-[12px] text-[#b3b3b3] truncate">{t.albumName}</div>
                        {/if}
                      </div>
                    </button>
                    <span class="hidden md:block text-xs font-mono text-[#a7a7a7] tabular-nums">{formatDuration(t.durationMs)}</span>
                    <button onclick={() => (ui.actionSheetTrack = t)} class="w-9 h-9 flex items-center justify-center text-[#b3b3b3] cursor-pointer shrink-0" aria-label="More">
                      <MoreVertical class="w-4 h-4" />
                    </button>
                  </div>
                {/each}
              </div>
              {#if artist.topTracks.length > 5}
                <div class="pt-3 flex justify-center">
                  <button
                    onclick={() => (showAllPopular = !showAllPopular)}
                    class="h-8 px-4 rounded-full border border-white/30 text-xs font-bold text-white cursor-pointer"
                  >
                    {showAllPopular ? "Show less" : "See more"}
                  </button>
                </div>
              {/if}
            </section>
          {/if}

          {#if artist.albums.length > 0 || artist.singles.length > 0}
            <section>
              <h2 class="text-[19px] font-bold text-white mb-3">Popular releases</h2>
              <div class="space-y-2.5">
                {#each [...artist.albums, ...artist.singles].slice(0, tab === "releases" ? 16 : 6) as rel (rel.uri)}
                  <button
                    onclick={() => navigate({ view: "album", uri: rel.uri })}
                    class="w-full flex items-center gap-3.5 text-left rounded-[6px] hover:bg-white/[0.06] p-1 cursor-pointer"
                  >
                    <CachedImage src={rel.artworkUrl} alt={rel.title} rounded="rounded-[6px]" className="w-[72px] h-[72px] shrink-0" />
                    <div class="min-w-0">
                      <div class="text-[15px] font-semibold text-white truncate">{rel.title}</div>
                      <div class="text-[13px] text-[#b3b3b3] truncate mt-0.5">{rel.subtitle || "Release"}</div>
                    </div>
                  </button>
                {/each}
              </div>
            </section>
          {/if}

          {#if tab === "music" && artist.relatedArtists.length > 0}
            <ShelfRow title="Fans also like" items={artist.relatedArtists} />
          {/if}
        {/if}

        {#if tab === "music" || tab === "about"}
          {#if artist.bio}
            <section class="rounded-[14px] bg-[#1E1E1E] overflow-hidden border border-white/[0.06]">
              {#if artist.artworkUrl}
                <div class="h-44 w-full overflow-hidden">
                  <img src={artist.artworkUrl} alt={artist.name} class="w-full h-full object-cover" />
                </div>
              {/if}
              <div class="p-4 space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <div class="text-[18px] font-bold text-white truncate">{artist.name}</div>
                  <BadgeCheck class="w-4 h-4 text-[#3b82f6] shrink-0" />
                </div>
                <p class="text-[13px] text-[#d4d4d4] leading-relaxed {expandBio || tab === 'about' ? '' : 'line-clamp-3'}">
                  {artist.bio}
                </p>
                {#if tab !== "about"}
                  <button onclick={() => (expandBio = !expandBio)} class="text-xs font-bold text-white cursor-pointer">
                    {expandBio ? "show less" : "see more"}
                  </button>
                {/if}
              </div>
            </section>
          {/if}
        {/if}
      </div>
    {:else}
      <div class="p-8 text-sm text-[#a7a7a7]">Artist profile unavailable right now.</div>
    {/if}
  </div>
</div>
