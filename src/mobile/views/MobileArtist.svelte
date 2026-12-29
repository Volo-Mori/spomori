<script lang="ts">
  import { ArrowLeft, BadgeCheck, Ban, MoreVertical, Play, Shuffle } from "lucide-svelte";
  import { api } from "../../lib/ipc";
  import { library } from "../../lib/stores/library.svelte";
  import { player, sendCmd } from "../../lib/stores/player.svelte";
  import { goBack, navigate } from "../../lib/stores/router.svelte";
  import { ui, pushToast } from "../../lib/stores/ui.svelte";
  import type { ArtistDetail } from "../../lib/types";
  import SafeArt from "../components/SafeArt.svelte";
  import SwipeTrackRow from "../components/SwipeTrackRow.svelte";

  let { uri }: { uri: string } = $props();
  let artist = $state<ArtistDetail | null>(null);
  let loading = $state(true);
  let tab = $state<"music" | "releases" | "about">("music");
  let showAll = $state(false);
  let expandBio = $state(false);
  let scrolled = $state(false);
  let followed = $state(false);

  function readFollowed(): string[] {
    try { return JSON.parse(localStorage.getItem("spomori:followed-artists") || "[]"); } catch { return []; }
  }

  function toggleFollow() {
    if (!artist) return;
    const list = readFollowed();
    const key = artist.name;
    const next = list.includes(key) ? list.filter((x) => x !== key) : [...list, key];
    followed = next.includes(key);
    try { localStorage.setItem("spomori:followed-artists", JSON.stringify(next)); } catch {}
    pushToast(followed ? `Following ${key}` : `Unfollowed ${key}`);
  }

  $effect(() => {
    const req = uri;
    loading = true;
    tab = "music";
    showAll = false;
    expandBio = false;
    scrolled = false;
    api.getArtistDetail(req).then((d) => {
      if (uri === req) {
        artist = d;
        followed = Boolean(d && readFollowed().includes(d.name));
      }
    }).catch(() => { if (uri === req) artist = null; }).finally(() => { if (uri === req) loading = false; });
  });

  function playAll(shuffle = false) {
    if (!artist || artist.topTracks.length === 0) return;
    if (shuffle) void sendCmd({ type: "setShuffle", enabled: true });
    void sendCmd({ type: "playContext", contextUri: artist.uri, trackUris: artist.topTracks.map((x) => x.uri), startIndex: 0 });
  }

  let popular = $derived(artist ? artist.topTracks.slice(0, showAll ? 10 : 5) : []);
</script>

<div class="relative h-full bg-[#121212] text-white">
  <!-- Collapsing sticky bar (1:1 Spotify 05-artist-scrolled.png) -->
  <div class="absolute top-0 left-0 right-0 h-14 px-4 flex items-center justify-between z-30 bg-[#181818]/95 transition-opacity duration-200 {scrolled ? 'opacity-100 pointer-events-auto shadow-lg' : 'opacity-0 pointer-events-none'}">
    <button onclick={goBack} class="w-9 h-9 rounded-full flex items-center justify-center cursor-pointer" aria-label="Back">
      <ArrowLeft class="w-5 h-5" />
    </button>
    <span class="text-[16px] font-bold truncate px-3 flex-1 text-center">{artist?.name ?? "Artist"}</span>
    <button onclick={() => void playAll(false)} class="w-10 h-10 rounded-full bg-[#1db954] text-black flex items-center justify-center cursor-pointer" aria-label="Play">
      <Play class="w-5 h-5 fill-black ml-0.5" />
    </button>
  </div>

  <div
    class="h-full overflow-y-auto overflow-x-hidden"
    onscroll={(e) => (scrolled = (e.currentTarget as HTMLElement).scrollTop > 220)}
    style="padding-bottom: calc(164px + max(env(safe-area-inset-bottom), var(--safe-bottom, 0px)));"
  >
    {#if loading}
      <div class="p-6 text-sm text-[#b3b3b3]">Loading artist…</div>
    {:else if artist}
      <!-- Full-bleed Hero (1:1 Spotify 05-artist-top.png) -->
      <div class="relative h-[280px] w-full overflow-hidden bg-[#282828]">
        {#if artist.artworkUrl}
          <img src={artist.artworkUrl} alt={artist.name} referrerpolicy="no-referrer" decoding="async" class="w-full h-full object-cover object-center" />
        {/if}
        <div class="absolute inset-0 bg-gradient-to-t from-[#121212] via-black/25 to-black/35"></div>
        <button onclick={goBack} class="absolute top-3 left-4 w-9 h-9 rounded-full bg-black/45 flex items-center justify-center cursor-pointer" aria-label="Back">
          <ArrowLeft class="w-5 h-5" />
        </button>
        <div class="absolute bottom-3 left-4 right-4">
          <h1 class="text-[44px] font-extrabold tracking-[-0.03em] leading-none truncate">{artist.name}</h1>
          <div class="flex items-center gap-1.5 text-[12px] font-semibold text-white/95 mt-2">
            <BadgeCheck class="w-4 h-4 text-[#1db954]" />
            <span>Verified Artist</span>
          </div>
        </div>
      </div>

      <!-- Audience + Follow + Shuffle + Green Play -->
      <div class="px-4 pt-2 pb-3">
        {#if artist.monthlyListeners}
          <div class="text-[13px] text-[#b3b3b3] tabular-nums mb-3">{artist.monthlyListeners.toLocaleString()} monthly listeners</div>
        {/if}
        <div class="flex items-center justify-between">
          <button onclick={toggleFollow} class="h-8 px-4 rounded-full border text-xs font-bold cursor-pointer {followed ? 'border-[#1db954] text-[#1db954]' : 'border-white/40 text-white'}">{followed ? "Following" : "Follow"}</button>
          <div class="flex items-center gap-3">
            <button onclick={() => void playAll(true)} class="p-2 text-[#b3b3b3] cursor-pointer" aria-label="Shuffle"><Shuffle class="w-6 h-6" /></button>
            <button onclick={() => void playAll(false)} class="w-[50px] h-[50px] rounded-full bg-[#1db954] text-black flex items-center justify-center shadow-lg cursor-pointer" aria-label="Play"><Play class="w-6 h-6 fill-black ml-0.5" /></button>
          </div>
        </div>
      </div>

      <!-- Tabs -->
      <div class="flex gap-6 px-4 border-b border-white/[0.08] text-[14px] font-semibold">
        {#each ["music", "releases", "about"] as t}
          <button onclick={() => (tab = t as typeof tab)} class="pb-2.5 capitalize relative cursor-pointer {tab === t ? 'text-white' : 'text-[#b3b3b3]'}">
            {t}
            {#if tab === t}<span class="absolute left-0 right-0 bottom-0 h-[2.5px] rounded-full bg-[#1db954]"></span>{/if}
          </button>
        {/each}
      </div>

      <div class="px-4 pt-5 space-y-7">
        {#if tab === "music" && artist.topTracks.length > 0}
          <section>
            <h2 class="text-[20px] font-bold mb-3">Popular</h2>
            {#each popular as t, idx (t.uri)}
              <SwipeTrackRow trackUri={t.uri} trackTitle={t.title}>
                <div class="h-[58px] flex items-center gap-3 {library.hiddenUris.has(t.uri) ? 'opacity-40' : ''}">
                  <span class="w-4 text-[13px] text-[#b3b3b3] text-center tabular-nums shrink-0">{idx + 1}</span>
                  <button onclick={() => { if (library.hiddenUris.has(t.uri)) { ui.actionSheetContext = null; ui.actionSheetTrack = t; return; } artist && sendCmd({ type: "playContext", contextUri: artist.uri, trackUris: artist.topTracks.map((x) => x.uri), startIndex: idx }); }} class="flex items-center gap-3 min-w-0 flex-1 text-left cursor-pointer">
                    <SafeArt src={t.artworkUrl} videoId={t.matchedVideoId} alt={t.title} className="w-[48px] h-[48px]" />
                    <div class="min-w-0 flex-1">
                      <div class="text-[15px] font-medium truncate {library.hiddenUris.has(t.uri) ? 'text-[#b3b3b3]' : player.snapshot.currentTrack?.uri === t.uri ? 'text-[#1db954]' : 'text-white'}">{t.title}</div>
                      <div class="text-[13px] text-[#b3b3b3] truncate flex items-center gap-1.5">
                        {#if library.hiddenUris.has(t.uri)}<span class="inline-flex items-center gap-0.5 text-[10px] font-bold text-rose-400 shrink-0"><Ban class="w-3 h-3" /> Hidden</span>{/if}
                        <span class="truncate">{t.albumName || t.artistsDisplay}</span>
                      </div>
                    </div>
                  </button>
                  <button onclick={() => { ui.actionSheetContext = null; ui.actionSheetTrack = t; }} class="w-9 h-9 flex items-center justify-center text-[#b3b3b3] shrink-0 cursor-pointer" aria-label="More"><MoreVertical class="w-5 h-5" /></button>
                </div>
              </SwipeTrackRow>
            {/each}
            {#if artist.topTracks.length > 5}
              <div class="pt-3 flex justify-center">
                <button onclick={() => (showAll = !showAll)} class="h-8 px-5 rounded-full border border-white/35 text-xs font-bold cursor-pointer">{showAll ? "Show less" : "See more"}</button>
              </div>
            {/if}
          </section>
        {/if}

        {#if (tab === "music" || tab === "releases") && (artist.albums.length > 0 || artist.singles.length > 0)}
          <section>
            <h2 class="text-[20px] font-bold mb-3">Popular releases</h2>
            <div class="space-y-2.5">
              {#each [...artist.albums, ...artist.singles].slice(0, tab === "releases" ? 16 : 6) as rel (rel.uri)}
                <button onclick={() => navigate({ view: "album", uri: rel.uri })} class="w-full flex items-center gap-3.5 text-left cursor-pointer">
                  <SafeArt src={rel.artworkUrl} alt={rel.title} rounded="rounded-[6px]" className="w-[76px] h-[76px]" />
                  <div class="min-w-0">
                    <div class="text-[16px] font-semibold truncate">{rel.title}</div>
                    <div class="text-[13px] text-[#b3b3b3] truncate mt-0.5">{rel.subtitle || "Release"}</div>
                  </div>
                </button>
              {/each}
            </div>
          </section>
        {/if}

        {#if tab === "music" && artist.relatedArtists.length > 0}
          <section>
            <h2 class="text-[20px] font-bold mb-3">Fans also like</h2>
            <div class="no-scrollbar flex gap-3 overflow-x-auto">
              {#each artist.relatedArtists as ra (ra.uri)}
                <button onclick={() => navigate({ view: "artist", uri: ra.uri })} class="w-[120px] shrink-0 text-center cursor-pointer">
                  <SafeArt src={ra.artworkUrl} alt={ra.title} rounded="rounded-full" className="w-[120px] h-[120px] mb-2" />
                  <div class="text-[13px] font-semibold truncate">{ra.title}</div>
                </button>
              {/each}
            </div>
          </section>
        {/if}

        {#if (tab === "music" || tab === "about") && artist.bio}
          <section class="rounded-[14px] bg-[#1e1e1e] overflow-hidden">
            {#if artist.artworkUrl}
              <div class="h-44 w-full overflow-hidden">
                <img src={artist.artworkUrl} alt={artist.name} referrerpolicy="no-referrer" decoding="async" class="w-full h-full object-cover" />
              </div>
            {/if}
            <div class="p-4 space-y-2">
              <div class="flex items-center gap-1.5">
                <span class="text-[18px] font-bold truncate">{artist.name}</span>
                <BadgeCheck class="w-4 h-4 text-[#1db954] shrink-0" />
              </div>
              <p class="text-[13px] text-[#d4d4d4] leading-relaxed {expandBio || tab === 'about' ? '' : 'line-clamp-3'}">{artist.bio}</p>
              {#if tab !== "about"}
                <button onclick={() => (expandBio = !expandBio)} class="text-xs font-bold text-white cursor-pointer">{expandBio ? "show less" : "see more"}</button>
              {/if}
            </div>
          </section>
        {/if}
      </div>
    {:else}
      <div class="p-6 text-sm text-[#b3b3b3]">Artist unavailable.</div>
    {/if}
  </div>
</div>
