import { invoke } from "@tauri-apps/api/core";
import type {
  AlbumDetail,
  AppSettings,
  ArtistDetail,
  AuthStatus,
  BannedItem,
  BookmarkItem,
  CacheStats,
  DedupeReport,
  DspPreset,
  DspStudioConfig,
  EqConfig,
  EqPreset,
  FollowedArtist,
  HomeShelf,
  ImportReport,
  LibrarySyncStats,
  LocalScanReport,
  LyricsDoc,
  MatchCandidate,
  PlaybackSnapshot,
  PlayerCommand,
  PlaylistSummary,
  QueueView,
  ResolverStatus,
  SavedAlbum,
  SearchResults,
  Track,
  TrackWindowPage,
  TrackWindowQuery,
  WrappedStats,
} from "./types";

export function formatIpcError(err: unknown, fallback = "Unexpected error"): string {
  if (typeof err === "string" && err.trim().length > 0) return err;
  if (err && typeof err === "object") {
    const obj = err as { message?: unknown; code?: unknown };
    if (typeof obj.message === "string" && obj.message.trim().length > 0) {
      return typeof obj.code === "string" && obj.code.trim().length > 0
        ? `[${obj.code}] ${obj.message}`
        : obj.message;
    }
    try {
      const json = JSON.stringify(err);
      if (json && json !== "{}") return json;
    } catch {}
  }
  return fallback;
}

export const api = {
  // Auth
  loginSpotifyEphemeral: () => invoke<AuthStatus>("login_spotify_ephemeral"),
  loginSpotifyManual: (spDc: string) => invoke<AuthStatus>("login_spotify_manual", { spDc }),
  logoutSpotify: () => invoke<void>("logout_spotify"),
  getAuthStatus: () => invoke<AuthStatus>("get_auth_status"),

  // Catalog
  getHomeShelves: () => invoke<HomeShelf[]>("get_home_shelves"),
  searchCatalog: (query: string, limit = 20) =>
    invoke<SearchResults>("search_catalog", { query, limit }),
  getPlaylistDetail: (uri: string, forceRefresh = false) =>
    invoke<PlaylistSummary>("get_playlist_detail", { uri, forceRefresh }),
  getAlbumDetail: (uri: string) => invoke<AlbumDetail>("get_album_detail", { uri }),
  getArtistDetail: (uri: string) => invoke<ArtistDetail>("get_artist_detail", { uri }),
  syncSpotifyLibrary: () => invoke<LibrarySyncStats>("sync_spotify_library"),

  // Library
  queryTracksWindow: (query: TrackWindowQuery) =>
    invoke<TrackWindowPage>("query_tracks_window", { query }),
  listPlaylists: () => invoke<PlaylistSummary[]>("list_playlists"),
  createLocalPlaylist: (name: string, description?: string) =>
    invoke<PlaylistSummary>("create_local_playlist", { name, description: description ?? null }),
  deletePlaylist: (uri: string) => invoke<void>("delete_playlist", { uri }),
  addTracksToPlaylist: (playlistUri: string, trackUris: string[]) =>
    invoke<number>("add_tracks_to_playlist", { playlistUri, trackUris }),
  removePlaylistItem: (playlistUri: string, position: number) =>
    invoke<void>("remove_playlist_item", { playlistUri, position }),
  toggleLikeTrack: (trackUri: string) => invoke<boolean>("toggle_like_track", { trackUri }),
  getLikedTrackUris: () => invoke<string[]>("get_liked_track_uris"),
  getPlaylistTrackUris: (uri: string) => invoke<string[]>("get_playlist_track_uris", { uri }),
  listSavedAlbums: () => invoke<SavedAlbum[]>("list_saved_albums"),
  listFollowedArtists: () => invoke<FollowedArtist[]>("list_followed_artists"),

  // Playback
  dispatch: (cmd: PlayerCommand) => invoke<void>("dispatch_player_command", { cmd }),
  getPlaybackSnapshot: () => invoke<PlaybackSnapshot>("get_playback_snapshot"),
  getQueueTracks: () => invoke<QueueView>("get_queue_tracks"),

  // DSP / EQ
  getEqConfig: () => invoke<EqConfig>("get_eq_config"),
  setEqConfig: (config: EqConfig) => invoke<EqConfig>("set_eq_config", { config }),
  applyEqPreset: (preset: EqPreset) => invoke<EqConfig>("apply_eq_preset", { preset }),
  setCrossfadeSecs: (seconds: number) => invoke<number>("set_crossfade_secs", { seconds }),
  setReplayGainEnabled: (enabled: boolean) =>
    invoke<boolean>("set_replaygain_enabled", { enabled }),

  // Matcher
  getMatchCandidates: (trackUri: string, customQuery?: string) =>
    invoke<MatchCandidate[]>("get_match_candidates", {
      trackUri,
      customQuery: customQuery ?? null,
    }),
  pinTrackMatch: (trackUri: string, candidate: MatchCandidate, replayIfActive = true) =>
    invoke<void>("pin_track_match", { trackUri, candidate, replayIfActive }),
  clearTrackMatch: (trackUri: string) => invoke<void>("clear_track_match", { trackUri }),

  // Lyrics
  getLyrics: (trackUri: string) => invoke<LyricsDoc>("get_lyrics", { trackUri }),

  // Importers
  importExportifyFile: (path: string) => invoke<ImportReport>("import_exportify_file", { path }),
  importSpotifyGdprZip: (path: string) => invoke<ImportReport>("import_spotify_gdpr_zip", { path }),
  importPublicPlaylistUrl: (url: string) =>
    invoke<ImportReport>("import_public_playlist_url", { url }),

  // Settings / Cache
  getSettings: () => invoke<AppSettings>("get_settings"),
  updateSettings: (patch: AppSettings) => invoke<AppSettings>("update_settings", { patch }),
  getCacheStats: () => invoke<CacheStats>("get_cache_stats"),
  clearEphemeralCache: () => invoke<CacheStats>("clear_ephemeral_cache"),
  getStorageStats: () => invoke<import("./types").StorageStats>("get_storage_stats"),
  clearTempCache: () => invoke<import("./types").StorageStats>("clear_temp_cache"),
  playSharedUrl: (url: string) => invoke<string>("play_shared_url", { url }),
  removeTrackFromPlaylist: (playlistUri: string, trackUri: string) =>
    invoke<number | null>("remove_track_from_playlist", { playlistUri, trackUri }),
  restoreTrackToPlaylist: (playlistUri: string, trackUri: string, index: number | null) =>
    invoke<void>("restore_track_to_playlist", { playlistUri, trackUri, index }),
  countRemovedSyncedTracks: (playlistUri: string) =>
    invoke<number>("count_removed_synced_tracks", { playlistUri }),
  restoreSyncedPlaylistRemovals: (playlistUri: string) =>
    invoke<number>("restore_synced_playlist_removals", { playlistUri }),
  getLocalPlaylistUrisForTrack: (trackUri: string) =>
    invoke<string[]>("get_local_playlist_uris_for_track", { trackUri }),
  hideTrack: (trackUri: string, title: string, artist: string, artworkUrl: string | null) =>
    invoke<void>("hide_track", { trackUri, title, artist, artworkUrl }),
  unhideTrack: (trackUri: string) => invoke<void>("unhide_track", { trackUri }),
  unhideAllTracks: () => invoke<number>("unhide_all_tracks"),
  listHiddenTracks: () => invoke<import("./types").HiddenTrackItem[]>("list_hidden_tracks"),
  startSongRadio: (trackUri: string, title: string, artist: string, ytVideoId: string | null) =>
    invoke<number>("start_song_radio", { trackUri, title, artist, ytVideoId }),
  exportLibraryBackupJson: () => invoke<string>("export_library_backup_json"),
  importLibraryBackupJson: (json: string) =>
    invoke<import("./types").BackupImportReport>("import_library_backup_json", { json }),
  listListeningHistory: (limit = 100) =>
    invoke<import("./types").HistoryTrackItem[]>("list_listening_history", { limit }),
  setTrackAudioPin: (trackUri: string, pinned: boolean) =>
    invoke<boolean>("set_track_audio_pin", { trackUri, pinned }),
  renamePlaylist: (uri: string, name: string) =>
    invoke<void>("rename_playlist", { uri, name }),
  downloadTrack: (trackUri: string) =>
    invoke<boolean>("download_track", { trackUri }),
  downloadPlaylist: (playlistUri: string) =>
    invoke<number>("download_playlist", { playlistUri }),
  cancelPlaylistDownload: (playlistUri: string) =>
    invoke<void>("cancel_playlist_download", { playlistUri }),
  getPlaylistRecommendations: (playlistUri: string, seedOffset: number, limit = 18) =>
    invoke<Track[]>("get_playlist_recommendations", { playlistUri, seedOffset, limit }),
  startRadio: (trackUri: string, playImmediately = true) =>
    invoke<number>("start_radio", { trackUri, playImmediately }),
  getResolverStatus: () => invoke<ResolverStatus>("get_resolver_status"),
  resetRustypipeBreaker: () => invoke<ResolverStatus>("reset_rustypipe_breaker"),
  setDspConfig: (config: DspStudioConfig) =>
    invoke<DspStudioConfig>("set_dsp_config", { config }),
  applyDspPreset: (preset: DspPreset) =>
    invoke<[DspStudioConfig, EqConfig]>("apply_dsp_preset", { preset }),

  // M2B Dark Magic Gold Edition
  setSpectrumSubscription: (windowLabel: string, active: boolean) =>
    invoke<void>("set_spectrum_subscription", { windowLabel, active }),
  banItem: (kind: "track" | "artist", itemKey: string, label: string) =>
    invoke<void>("ban_item", { kind, itemKey, label }),
  unbanItem: (kind: "track" | "artist", itemKey: string) =>
    invoke<void>("unban_item", { kind, itemKey }),
  listBannedItems: () => invoke<BannedItem[]>("list_banned_items"),
  addBookmark: (trackUri: string, positionMs: number, note: string) =>
    invoke<BookmarkItem>("add_bookmark", { trackUri, positionMs, note }),
  listBookmarks: () => invoke<BookmarkItem[]>("list_bookmarks"),
  deleteBookmark: (id: number) => invoke<void>("delete_bookmark", { id }),
  dedupePlaylist: (playlistUri: string) =>
    invoke<DedupeReport>("dedupe_playlist", { playlistUri }),
  scanLocalFolders: (dirs?: string[]) =>
    invoke<LocalScanReport>("scan_local_folders", { dirs: dirs ?? null }),
  getWrappedStats: (range: "7d" | "30d" | "all") =>
    invoke<WrappedStats>("get_wrapped_stats", { range }),
  setScrobbleCredentials: (payload: {
    provider: "listenbrainz" | "lastfm";
    token?: string;
    apiKey?: string;
    apiSecret?: string;
    sessionKey?: string;
  }) => invoke<void>("set_scrobble_credentials", payload),
  toggleMiniPlayer: () => invoke<boolean>("toggle_mini_player"),
  closeMiniPlayer: () => invoke<void>("close_mini_player"),
  preResolveTrack: (trackUri: string) => invoke<boolean>("pre_resolve_track", { trackUri }),
  startLanSyncOffer: () =>
    invoke<{ url: string; pin: string; expiresInSecs: number }>("start_lan_sync_offer"),
  pullLanSyncFromDesktop: (url: string, pin: string) =>
    invoke<{
      tracksImported: number;
      playlistsImported: number;
      bansImported: number;
      bookmarksImported: number;
      authImported: boolean;
    }>("pull_lan_sync_from_desktop", { url, pin }),
};
