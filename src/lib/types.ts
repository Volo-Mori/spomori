export interface ArtistRef {
  uri: string;
  name: string;
}

export interface Track {
  uri: string;
  source: string;
  sourceId: string;
  title: string;
  artists: ArtistRef[];
  artistsDisplay: string;
  albumUri: string | null;
  albumName: string;
  trackNumber: number | null;
  discNumber: number | null;
  durationMs: number;
  isrc: string | null;
  explicit: boolean;
  artworkUrl: string | null;
  accentHex: string | null;
  loudnessLufs: number | null;
  replaygainDb: number | null;
  isLiked: boolean;
  isPinnedAudio: boolean;
  matchedVideoId: string | null;
}

export interface PlaylistSummary {
  uri: string;
  source: string;
  name: string;
  description: string;
  ownerName: string;
  artworkUrl: string | null;
  accentHex: string | null;
  trackCount: number;
  isPinned: boolean;
}

export interface SavedAlbum {
  uri: string;
  name: string;
  artistsDisplay: string;
  releaseDate: string | null;
  totalTracks: number;
  artworkUrl: string | null;
  accentHex: string | null;
  savedAt: number;
}

export interface FollowedArtist {
  uri: string;
  name: string;
  artworkUrl: string | null;
  accentHex: string | null;
  followers: number | null;
  followedAt: number;
}

export interface ShelfItem {
  uri: string;
  kind: "playlist" | "album" | "artist" | "track" | string;
  title: string;
  subtitle: string;
  artworkUrl: string | null;
  accentHex: string | null;
}

export interface HomeShelf {
  id: string;
  title: string;
  items: ShelfItem[];
}

export interface SearchResults {
  tracks: Track[];
  albums: ShelfItem[];
  artists: ShelfItem[];
  playlists: ShelfItem[];
  source: string;
}

export interface AlbumDetail {
  uri: string;
  name: string;
  artists: ArtistRef[];
  artistsDisplay: string;
  releaseDate: string | null;
  copyright: string | null;
  artworkUrl: string | null;
  accentHex: string | null;
  totalTracks: number;
  tracks: Track[];
}

export interface ArtistDetail {
  uri: string;
  name: string;
  artworkUrl: string | null;
  accentHex: string | null;
  monthlyListeners: number | null;
  followers: number | null;
  bio: string | null;
  topTracks: Track[];
  albums: ShelfItem[];
  singles: ShelfItem[];
  relatedArtists: ShelfItem[];
}

export interface LibrarySyncStats {
  likedTracks: number;
  playlists: number;
  savedAlbums: number;
  followedArtists: number;
}

export interface AuthStatus {
  authenticated: boolean;
  userName: string | null;
  userUri: string | null;
  avatarUrl: string | null;
  expiresAtUnixMs: number | null;
  hasClientToken: boolean;
}

export type PlaybackStatus = "stopped" | "buffering" | "playing" | "paused";
export type RepeatMode = "off" | "all" | "one";
export type EqPreset =
  | "flat"
  | "bassBoost"
  | "vocal"
  | "electronic"
  | "rock"
  | "treble"
  | "lateNight"
  | "hiFiClarity"
  | "deepPunch"
  | "custom";

export const EQ_FREQUENCIES = [
  "32",
  "64",
  "125",
  "250",
  "500",
  "1k",
  "2k",
  "4k",
  "8k",
  "16k",
];

export interface EqConfig {
  enabled: boolean;
  preset: EqPreset;
  bandsDb: number[];
  autoPreamp: boolean;
  manualPreampDb: number;
}

export type DspPreset =
  | "normal"
  | "slowedReverb"
  | "nightcore"
  | "deepBass"
  | "studioClean"
  | "custom";

export interface DspStudioConfig {
  preset: DspPreset;
  speed: number;
  pitchSemitones: number;
  tapeLinked: boolean;
  reverbWet: number;
  reverbRoomSize: number;
}

export type SleepTimerMode =
  | { kind: "off" }
  | { kind: "minutes"; minutes: number }
  | { kind: "endOfTrack" };

export interface QueueSummary {
  id: string;
  name: string;
  trackCount: number;
  isActive: boolean;
}

export interface ResolverStatus {
  rustypipeBypassed: boolean;
  consecutiveFailures: number;
  lastFailure: string | null;
}

export interface QueueEntry {
  uid: string;
  trackUri: string;
  isUserQueued: boolean;
}

export interface PlaybackSnapshot {
  status: PlaybackStatus;
  currentTrack: Track | null;
  contextUri: string | null;
  positionMs: number;
  durationMs: number;
  bufferedMs: number;
  volume: number;
  muted: boolean;
  shuffle: boolean;
  repeatMode: RepeatMode;
  crossfadeSecs: number;
  replaygainEnabled: boolean;
  eq: EqConfig;
  dsp: DspStudioConfig;
  loopAMs: number | null;
  loopBMs: number | null;
  sleepTimerActive: boolean;
  sleepTimerEndOfTrack: boolean;
  sleepTimerRemainingMs: number | null;
  activeQueueId: string;
  queueIndex: number;
  queueLen: number;
  audioCodec: string | null;
  playbackGen?: number;
}

export interface QueueView {
  entries: QueueEntry[];
  tracks: Record<string, Track>;
  currentIndex: number;
  workspaces: QueueSummary[];
  activeQueueId: string;
}

export type PlayerCommand =
  | { type: "playTrack"; trackUri: string }
  | { type: "playContext"; contextUri: string; trackUris: string[]; startIndex: number }
  | { type: "play" }
  | { type: "pause" }
  | { type: "togglePlayPause" }
  | { type: "next" }
  | { type: "previous" }
  | { type: "seek"; positionMs: number }
  | { type: "setVolume"; volume: number }
  | { type: "setMute"; muted: boolean }
  | { type: "setShuffle"; enabled: boolean }
  | { type: "setRepeat"; mode: RepeatMode }
  | { type: "setCrossfade"; seconds: number }
  | { type: "setReplayGain"; enabled: boolean }
  | { type: "setEq"; config: EqConfig }
  | { type: "setDsp"; config: DspStudioConfig }
  | { type: "applyDspPreset"; preset: DspPreset }
  | { type: "setLoopA"; ms: number | null }
  | { type: "setLoopB"; ms: number | null }
  | { type: "clearLoop" }
  | { type: "setSleepTimer"; mode: SleepTimerMode }
  | { type: "enqueueNext"; trackUri: string }
  | { type: "enqueueEnd"; trackUri: string }
  | { type: "removeQueueItem"; uid: string }
  | { type: "reorderQueue"; fromIndex: number; toIndex: number }
  | { type: "jumpToQueueIndex"; index: number }
  | { type: "switchQueue"; id: string }
  | { type: "createQueue"; name: string }
  | { type: "deleteQueue"; id: string }
  | { type: "clearUpNext" }
  | { type: "reloadCurrentTrackStream" };

export type TrackScope =
  | { kind: "liked" }
  | { kind: "playlist"; uri: string }
  | { kind: "album"; uri: string }
  | { kind: "history" }
  | { kind: "downloads" };

export type SortField =
  | "position"
  | "title"
  | "artist"
  | "album"
  | "duration"
  | "addedAt"
  | "playCount";
export type SortDir = "asc" | "desc";

export interface TrackWindowQuery {
  scope: TrackScope;
  filter: string | null;
  sortBy: SortField;
  sortDir: SortDir;
  offset: number;
  limit: number;
}

export interface TrackWindowPage {
  totalCount: number;
  offset: number;
  items: Track[];
}

export interface MatchCandidate {
  videoId: string;
  title: string;
  artist: string;
  album: string | null;
  durationMs: number;
  isAtv: boolean;
  thumbnailUrl: string | null;
  score: number;
  durationDeltaMs: number;
}

export interface LyricWord {
  timeMs: number;
  text: string;
}

export interface LyricLine {
  timeMs: number;
  text: string;
  words?: LyricWord[];
}

export interface LyricsDoc {
  trackUri: string;
  synced: boolean;
  instrumental: boolean;
  lines: LyricLine[];
  plainLyrics: string | null;
  source: string;
}

export interface ImportReport {
  jobId: string;
  format: string;
  playlistsCreated: number;
  tracksImported: number;
  likedTracksImported: number;
  skipped: number;
  warnings: string[];
}

export interface CacheStats {
  audioEphemeralBytes: number;
  audioPinnedBytes: number;
  artworkBytes: number;
  totalBytes: number;
  budgetBytes: number;
  pinnedTrackCount: number;
  cachedTrackCount: number;
}

export interface StorageStats {
  downloadsBytes: number;
  downloadsCount: number;
  tempCacheBytes: number;
  tempCacheCount: number;
  maxCacheMb: number;
}

export interface AppSettings {
  cacheBudgetMb: number;
  crossfadeSecs: number;
  replaygainEnabled: boolean;
  ytdlpPath: string | null;
  minimizeToTray: boolean;
  preferOpus: boolean;
  autoHealPathfinder: boolean;
  pathfinderHashCount: number;
  sponsorblockEnabled: boolean;
  trimSilence: boolean;
  skipSilence?: boolean;
  discordRpcEnabled: boolean;
  lastfmEnabled: boolean;
  listenbrainzEnabled: boolean;
  localMusicDirs: string[];
}

export interface BannedItem {
  kind: "track" | "artist" | string;
  itemKey: string;
  label: string;
  createdAt: number;
}

export interface HiddenTrackItem {
  trackUri: string;
  title: string;
  artist: string;
  artworkUrl: string | null;
  hiddenAt: number;
}

export interface BackupImportReport {
  playlistsRestored: number;
  hiddenTracksRestored: number;
  removalsRestored: number;
  artistsRestored: number;
  historyRestored: number;
}

export interface HistoryTrackItem {
  track: Track;
  playedAt: number;
}

export interface BookmarkItem {
  id: number;
  trackUri: string;
  trackTitle: string;
  artistsDisplay: string;
  artworkUrl: string | null;
  positionMs: number;
  note: string;
  createdAt: number;
}

export interface DedupeReport {
  removedCount: number;
  remainingCount: number;
}

export interface LocalScanReport {
  foldersScanned: number;
  filesFound: number;
  tracksImported: number;
  errors: number;
}

export interface WrappedTopTrack {
  uri: string;
  title: string;
  artistsDisplay: string;
  artworkUrl: string | null;
  playCount: number;
  listenedMs: number;
}

export interface WrappedTopArtist {
  name: string;
  playCount: number;
  listenedMs: number;
}

export interface WrappedStats {
  range: string;
  totalMinutes: number;
  totalPlays: number;
  currentStreakDays: number;
  hourlyPlays: number[];
  topTracks: WrappedTopTrack[];
  topArtists: WrappedTopArtist[];
  mostSkipped: WrappedTopTrack[];
}

export type Route =
  | { view: "home" }
  | { view: "search"; query?: string }
  | { view: "liked" }
  | { view: "downloads" }
  | { view: "history" }
  | { view: "albums" }
  | { view: "artists" }
  | { view: "library" }
  | { view: "wrapped" }
  | { view: "playlist"; uri: string }
  | { view: "album"; uri: string }
  | { view: "artist"; uri: string }
  | { view: "settings" };

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "0:00";
  const totalSec = Math.floor(ms / 1000);
  const m = Math.floor(totalSec / 60);
  const s = totalSec % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}
