import { listen } from "@tauri-apps/api/event";
import { api, formatIpcError } from "../ipc";
import type { AuthStatus, FollowedArtist, PlaylistSummary, SavedAlbum } from "../types";
import { pushToast } from "./ui.svelte";

let autoSyncAttempted = false;

export const library = $state<{
  auth: AuthStatus;
  playlists: PlaylistSummary[];
  savedAlbums: SavedAlbum[];
  followedArtists: FollowedArtist[];
  likedUris: Set<string>;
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
  syncing: false,
});

export async function refreshLibrary() {
  try {
    const [playlists, liked, albums, artists] = await Promise.all([
      api.listPlaylists(),
      api.getLikedTrackUris(),
      api.listSavedAlbums(),
      api.listFollowedArtists(),
    ]);
    library.playlists = playlists;
    library.likedUris = new Set(liked);
    library.savedAlbums = albums;
    library.followedArtists = artists;
  } catch (e: unknown) {
    console.error("[spomori:library] refreshLibrary failed", e);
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
