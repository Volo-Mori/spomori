import { listen } from "@tauri-apps/api/event";
import { api } from "../ipc";
import type { AuthStatus, FollowedArtist, PlaylistSummary, SavedAlbum } from "../types";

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
  } catch {}
}

export async function initLibraryStore() {
  await refreshLibrary();
  try {
    library.auth = await api.getAuthStatus();
  } catch {}
  await listen<AuthStatus>("spomori://auth-state", (e) => {
    library.auth = e.payload;
  });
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
