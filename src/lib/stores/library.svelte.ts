import { listen } from "@tauri-apps/api/event";
import { api, formatIpcError } from "../ipc";
import type { AuthStatus, FollowedArtist, HiddenTrackItem, PlaylistSummary, SavedAlbum, Track } from "../types";
import { pushToast } from "./ui.svelte";

let autoSyncAttempted = false;

export const library = $state<{
  auth: AuthStatus;
  playlists: PlaylistSummary[];
  savedAlbums: SavedAlbum[];
  followedArtists: FollowedArtist[];
  likedUris: Set<string>;
  downloadedUris: Set<string>;
  downloadingUris: Set<string>;
  hiddenUris: Set<string>;
  hiddenTracks: HiddenTrackItem[];
  savingPlaylists: Set<string>;
  playlistDownloads: Record<string, { completed: number; total: number; failed: number; active: boolean }>;
  syncing: boolean;
}>({
  auth: {
    authenticated: false,
    userName: null,
    userUri: null,
    avatarUrl: null,
    expiresAtUnixMs: null,
    hasClientToken: false,
  },
  playlists: [],
  savedAlbums: [],
  followedArtists: [],
  likedUris: new Set(),
  downloadedUris: new Set(),
  downloadingUris: new Set(),
  hiddenUris: new Set(),
  hiddenTracks: [],
  savingPlaylists: new Set(),
  playlistDownloads: {},
  syncing: false,
});

export async function refreshLibrary() {
  try {
    const [playlists, liked, albums, artists, dlPage, hidden] = await Promise.all([
      api.listPlaylists(),
      api.getLikedTrackUris(),
      api.listSavedAlbums(),
      api.listFollowedArtists(),
      api
        .queryTracksWindow({
          scope: { kind: "downloads" },
          filter: null,
          sortBy: "addedAt",
          sortDir: "desc",
          offset: 0,
          limit: 500,
        })
        .catch(() => null),
      api.listHiddenTracks().catch(() => [] as HiddenTrackItem[]),
    ]);
    library.playlists = playlists;
    library.likedUris = new Set(liked);
    library.savedAlbums = albums;
    library.followedArtists = artists;
    library.hiddenTracks = hidden;
    library.hiddenUris = new Set(hidden.map((h) => h.trackUri));
    if (dlPage) {
      library.downloadedUris = new Set(dlPage.items.map((t) => t.uri));
    }
  } catch (e: unknown) {
    console.error("[spomori:library] refreshLibrary failed", e);
  }
}

export async function hideTrack(track: Track) {
  const nextSet = new Set(library.hiddenUris);
  nextSet.add(track.uri);
  library.hiddenUris = nextSet;
  library.hiddenTracks = [
    {
      trackUri: track.uri,
      title: track.title,
      artist: track.artistsDisplay,
      artworkUrl: track.artworkUrl,
      hiddenAt: Date.now(),
    },
    ...library.hiddenTracks.filter((h) => h.trackUri !== track.uri),
  ];
  try {
    await api.hideTrack(track.uri, track.title, track.artistsDisplay, track.artworkUrl);
    pushToast(`Hidden "${track.title}"`, "info", {
      label: "Undo",
      onClick: () => void unhideTrack(track.uri),
    });
  } catch {
    await refreshLibrary();
    pushToast("Failed to hide song", "error");
  }
}

export async function unhideTrack(trackUri: string) {
  const nextSet = new Set(library.hiddenUris);
  nextSet.delete(trackUri);
  library.hiddenUris = nextSet;
  library.hiddenTracks = library.hiddenTracks.filter((h) => h.trackUri !== trackUri);
  try {
    await api.unhideTrack(trackUri);
    pushToast("Song unhidden");
  } catch {
    await refreshLibrary();
    pushToast("Failed to unhide song", "error");
  }
}

export async function unhideAllTracks() {
  library.hiddenUris = new Set();
  library.hiddenTracks = [];
  try {
    await api.unhideAllTracks();
    pushToast("Unhid all songs");
  } catch {
    await refreshLibrary();
  }
}

export async function initLibraryStore() {
  await refreshLibrary();
  try {
    library.auth = await api.getAuthStatus();
  } catch (e: unknown) {
    console.error("[spomori:auth] getAuthStatus failed", e);
  }

  await listen("spomori://library-updated", async () => {
    await refreshLibrary();
  });

  await listen<{
    playlistUri: string;
    currentTrackUri: string | null;
    completed: number;
    total: number;
    failed: number;
    active: boolean;
  }>("spomori://playlist-download-progress", (e) => {
    const p = e.payload;
    library.playlistDownloads = {
      ...library.playlistDownloads,
      [p.playlistUri]: {
        completed: p.completed,
        total: p.total,
        failed: p.failed,
        active: p.active,
      },
    };
    const nextSaving = new Set(library.savingPlaylists);
    if (p.active) nextSaving.add(p.playlistUri);
    else nextSaving.delete(p.playlistUri);
    library.savingPlaylists = nextSaving;
  });

  await listen<{ trackUri: string; state: string }>("spomori://track-download-state", (e) => {
    const { trackUri, state } = e.payload;
    const ing = new Set(library.downloadingUris);
    const done = new Set(library.downloadedUris);
    if (state === "downloading") {
      ing.add(trackUri);
    } else if (state === "downloaded") {
      ing.delete(trackUri);
      done.add(trackUri);
    } else if (state === "failed") {
      ing.delete(trackUri);
    }
    library.downloadingUris = ing;
    library.downloadedUris = done;
  });

  await listen<AuthStatus>("spomori://auth-state", async (e) => {
    const wasAuthed = library.auth.authenticated;
    library.auth = e.payload;
    if (!e.payload.authenticated) {
      autoSyncAttempted = false;
      return;
    }
    if (!wasAuthed && !library.syncing) {
      autoSyncAttempted = true;
      try {
        await syncSpotify();
      } catch (err: unknown) {
        autoSyncAttempted = false;
        pushToast(formatIpcError(err, "Initial Spotify library sync failed"), "warn");
      }
    }
  });

  // Auto-hydrate Liked Songs & playlists once when authenticated with an empty local DB
  if (library.auth.authenticated && library.likedUris.size === 0 && !autoSyncAttempted) {
    autoSyncAttempted = true;
    try {
      const stats = await syncSpotify();
      if (stats.likedTracks > 0 || stats.playlists > 0) {
        pushToast(`Synced ${stats.likedTracks} liked songs & ${stats.playlists} playlists`);
      }
    } catch (err: unknown) {
      autoSyncAttempted = false;
      console.error("[spomori:sync] auto-sync failed", err);
      pushToast(formatIpcError(err, "Spotify library sync failed"), "warn");
    }
  }
}

export async function toggleLike(trackUri: string) {
  const liked = await api.toggleLikeTrack(trackUri);
  const next = new Set(library.likedUris);
  if (liked) next.add(trackUri);
  else next.delete(trackUri);
  library.likedUris = next;
  return liked;
}

export async function downloadTrackOffline(trackUri: string, title: string) {
  if (library.downloadingUris.has(trackUri)) return;
  const startSet = new Set(library.downloadingUris);
  startSet.add(trackUri);
  library.downloadingUris = startSet;
  try {
    await api.downloadTrack(trackUri);
    const done = new Set(library.downloadedUris);
    done.add(trackUri);
    library.downloadedUris = done;
    pushToast(`Downloaded "${title}" offline`);
  } catch (e: unknown) {
    pushToast(formatIpcError(e, `Download failed for "${title}"`), "error");
  } finally {
    const fin = new Set(library.downloadingUris);
    fin.delete(trackUri);
    library.downloadingUris = fin;
  }
}

export async function removeDownloadedTrack(trackUri: string, title: string) {
  const prev = new Set(library.downloadedUris);
  const next = new Set(prev);
  next.delete(trackUri);
  library.downloadedUris = next;
  try {
    await api.setTrackAudioPin(trackUri, false);
    pushToast(`Removed "${title}" from offline`);
  } catch (e: unknown) {
    library.downloadedUris = prev;
    pushToast(formatIpcError(e, "Failed to remove offline download"), "error");
  }
}

export async function syncSpotify() {
  library.syncing = true;
  try {
    const stats = await api.syncSpotifyLibrary();
    await refreshLibrary();
    return stats;
  } finally {
    library.syncing = false;
  }
}
