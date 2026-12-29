use std::collections::HashMap;
use std::path::PathBuf;

use spomori_core::db::{playlists_repo, tracks_repo};
use spomori_core::domain::*;
use spomori_core::importer;
use tauri::{AppHandle, Emitter, State};

use crate::state::{open_ephemeral_spotify_login, AppState, IpcError};

// --- Auth ---

#[tauri::command]
pub async fn login_spotify_ephemeral(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AuthStatus, IpcError> {
    open_ephemeral_spotify_login(app, state.runtime.clone()).await
}

#[tauri::command]
pub async fn login_spotify_manual(
    app: AppHandle,
    state: State<'_, AppState>,
    sp_dc: String,
) -> Result<AuthStatus, IpcError> {
    state.runtime.spotify.auth.set_sp_dc(&sp_dc).await?;
    let full = state.runtime.auth_status().await;
    let _ = app.emit("spomori://auth-state", &full);
    Ok(full)
}

#[tauri::command]
pub async fn logout_spotify(app: AppHandle, state: State<'_, AppState>) -> Result<(), IpcError> {
    state.runtime.spotify.auth.logout().await?;
    let empty = AuthStatus::default();
    let _ = app.emit("spomori://auth-state", &empty);
    Ok(())
}

#[tauri::command]
pub async fn get_auth_status(state: State<'_, AppState>) -> Result<AuthStatus, IpcError> {
    Ok(state.runtime.auth_status().await)
}

// --- Catalog ---

#[tauri::command]
pub async fn get_home_shelves(state: State<'_, AppState>) -> Result<Vec<HomeShelf>, IpcError> {
    Ok(state.runtime.get_home_shelves().await?)
}

#[tauri::command]
pub async fn search_catalog(
    state: State<'_, AppState>,
    query: String,
    limit: Option<u32>,
) -> Result<SearchResults, IpcError> {
    Ok(state
        .runtime
        .search_catalog(&query, limit.unwrap_or(20))
        .await?)
}

#[tauri::command]
pub async fn get_playlist_detail(
    state: State<'_, AppState>,
    uri: String,
    force_refresh: bool,
) -> Result<PlaylistSummary, IpcError> {
    Ok(state
        .runtime
        .get_playlist_detail(&uri, force_refresh)
        .await?)
}

#[tauri::command]
pub async fn get_album_detail(
    state: State<'_, AppState>,
    uri: String,
) -> Result<AlbumDetail, IpcError> {
    Ok(state.runtime.get_album_detail(&uri).await?)
}

#[tauri::command]
pub async fn get_artist_detail(
    state: State<'_, AppState>,
    uri: String,
) -> Result<ArtistDetail, IpcError> {
    Ok(state.runtime.get_artist_detail(&uri).await?)
}

#[tauri::command]
pub async fn sync_spotify_library(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LibrarySyncStats, IpcError> {
    let stats = state.runtime.sync_spotify_library().await?;
    let _ = app.emit("spomori://library-updated", &stats);
    Ok(stats)
}

// --- Library ---

#[tauri::command]
pub fn query_tracks_window(
    state: State<'_, AppState>,
    query: TrackWindowQuery,
) -> Result<TrackWindowPage, IpcError> {
    Ok(state.runtime.query_tracks_window(&query)?)
}

#[tauri::command]
pub fn list_playlists(state: State<'_, AppState>) -> Result<Vec<PlaylistSummary>, IpcError> {
    Ok(state.runtime.list_playlists()?)
}

#[tauri::command]
pub fn create_local_playlist(
    state: State<'_, AppState>,
    name: String,
    description: Option<String>,
) -> Result<PlaylistSummary, IpcError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(IpcError {
            code: "invalid_input".into(),
            message: "Playlist name cannot be empty".into(),
        });
    }
    let pl = PlaylistSummary {
        uri: format!("spomori:playlist:{}", uuid::Uuid::new_v4().simple()),
        source: "local".into(),
        name: trimmed.to_string(),
        description: description.unwrap_or_default(),
        owner_name: "You".into(),
        artwork_url: None,
        accent_hex: None,
        track_count: 0,
        is_pinned: false,
    };
    state
        .runtime
        .db
        .write(|c| playlists_repo::upsert_playlist(c, &pl, None))?;
    Ok(pl)
}

#[tauri::command]
pub fn delete_playlist(state: State<'_, AppState>, uri: String) -> Result<(), IpcError> {
    state
        .runtime
        .db
        .write(|c| playlists_repo::delete_playlist(c, &uri))?;
    Ok(())
}

#[tauri::command]
pub fn add_tracks_to_playlist(
    state: State<'_, AppState>,
    playlist_uri: String,
    track_uris: Vec<String>,
) -> Result<u32, IpcError> {
    let added = state
        .runtime
        .db
        .write(|c| playlists_repo::append_playlist_items(c, &playlist_uri, &track_uris))?;
    Ok(added)
}

#[tauri::command]
pub fn remove_playlist_item(
    state: State<'_, AppState>,
    playlist_uri: String,
    position: u32,
) -> Result<(), IpcError> {
    state
        .runtime
        .db
        .write(|c| playlists_repo::remove_playlist_item(c, &playlist_uri, position))?;
    Ok(())
}

#[tauri::command]
pub fn toggle_like_track(
    state: State<'_, AppState>,
    track_uri: String,
) -> Result<bool, IpcError> {
    Ok(state
        .runtime
        .db
        .write(|c| tracks_repo::toggle_like(c, &track_uri))?)
}

#[tauri::command]
pub fn get_liked_track_uris(state: State<'_, AppState>) -> Result<Vec<String>, IpcError> {
    Ok(state.runtime.db.read(tracks_repo::get_liked_uris)?)
}

#[tauri::command]
pub fn list_saved_albums(state: State<'_, AppState>) -> Result<Vec<SavedAlbum>, IpcError> {
    Ok(state.runtime.list_saved_albums()?)
}

#[tauri::command]
pub fn list_followed_artists(state: State<'_, AppState>) -> Result<Vec<FollowedArtist>, IpcError> {
    Ok(state.runtime.list_followed_artists()?)
}

#[tauri::command]
pub fn get_playlist_track_uris(
    state: State<'_, AppState>,
    uri: String,
) -> Result<Vec<String>, IpcError> {
    Ok(state
        .runtime
        .db
        .read(|c| playlists_repo::get_playlist_track_uris(c, &uri))?)
}

// --- Playback ---

#[tauri::command]
pub fn dispatch_player_command(
    state: State<'_, AppState>,
    cmd: PlayerCommand,
) -> Result<(), IpcError> {
    Ok(state.runtime.engine.dispatch(cmd)?)
}

#[tauri::command]
pub fn get_playback_snapshot(state: State<'_, AppState>) -> Result<PlaybackSnapshot, IpcError> {
    Ok(state.runtime.engine.snapshot())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    pub entries: Vec<QueueEntry>,
    pub tracks: HashMap<String, Track>,
    pub current_index: usize,
    pub workspaces: Vec<QueueSummary>,
    pub active_queue_id: String,
}

#[tauri::command]
pub fn get_queue_tracks(state: State<'_, AppState>) -> Result<QueueView, IpcError> {
    let (entries, current_index) = state.runtime.engine.queue_entries();
    let workspaces = state.runtime.engine.list_queues();
    let active_queue_id = state.runtime.engine.snapshot().active_queue_id;
    let uris: Vec<String> = entries.iter().map(|e| e.track_uri.clone()).collect();
    let tracks_vec = state
        .runtime
        .db
        .read(|c| tracks_repo::get_tracks_by_uris(c, &uris))?;
    let mut tracks = HashMap::with_capacity(tracks_vec.len());
    for t in tracks_vec {
        tracks.insert(t.uri.clone(), t);
    }
    Ok(QueueView {
        entries,
        tracks,
        current_index,
        workspaces,
        active_queue_id,
    })
}

#[tauri::command]
pub fn get_resolver_status(
    state: State<'_, AppState>,
) -> Result<spomori_core::ytm::ResolverStatus, IpcError> {
    Ok(state.runtime.ytm.resolver_status())
}

#[tauri::command]
pub fn reset_rustypipe_breaker(
    state: State<'_, AppState>,
) -> Result<spomori_core::ytm::ResolverStatus, IpcError> {
    Ok(state.runtime.ytm.reset_rustypipe_breaker())
}

#[tauri::command]
pub fn set_dsp_config(
    state: State<'_, AppState>,
    config: DspStudioConfig,
) -> Result<DspStudioConfig, IpcError> {
    Ok(state.runtime.engine.set_dsp(config)?)
}

#[tauri::command]
pub fn apply_dsp_preset(
    state: State<'_, AppState>,
    preset: DspPreset,
) -> Result<(DspStudioConfig, EqConfig), IpcError> {
    Ok(state.runtime.engine.apply_dsp_preset(preset)?)
}

// --- DSP / EQ ---

#[tauri::command]
pub fn get_eq_config(state: State<'_, AppState>) -> Result<EqConfig, IpcError> {
    Ok(state.runtime.engine.snapshot().eq)
}

#[tauri::command]
pub fn set_eq_config(state: State<'_, AppState>, config: EqConfig) -> Result<EqConfig, IpcError> {
    Ok(state.runtime.engine.set_eq(config)?)
}

#[tauri::command]
pub fn apply_eq_preset(state: State<'_, AppState>, preset: EqPreset) -> Result<EqConfig, IpcError> {
    let mut eq = state.runtime.engine.snapshot().eq;
    eq.preset = preset;
    eq.bands_db = preset.gains_db();
    eq.enabled = preset != EqPreset::Flat;
    Ok(state.runtime.engine.set_eq(eq)?)
}

#[tauri::command]
pub fn set_crossfade_secs(state: State<'_, AppState>, seconds: f32) -> Result<f32, IpcError> {
    let clamped = seconds.clamp(0.0, 12.0);
    state
        .runtime
        .engine
        .dispatch(PlayerCommand::SetCrossfade { seconds: clamped })?;
    Ok(clamped)
}

#[tauri::command]
pub fn set_replaygain_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, IpcError> {
    state
        .runtime
        .engine
        .dispatch(PlayerCommand::SetReplayGain { enabled })?;
    Ok(enabled)
}

// --- Matcher ---

#[tauri::command]
pub async fn get_match_candidates(
    state: State<'_, AppState>,
    track_uri: String,
    custom_query: Option<String>,
) -> Result<Vec<MatchCandidate>, IpcError> {
    Ok(state
        .runtime
        .get_match_candidates(&track_uri, custom_query.as_deref())
        .await?)
}

#[tauri::command]
pub fn pin_track_match(
    state: State<'_, AppState>,
    track_uri: String,
    candidate: MatchCandidate,
    replay_if_active: bool,
) -> Result<(), IpcError> {
    state
        .runtime
        .matcher
        .pin_manual_match(&track_uri, &candidate)?;
    if replay_if_active {
        let is_active = state
            .runtime
            .engine
            .snapshot()
            .current_track
            .as_ref()
            .map(|t| t.uri == track_uri)
            .unwrap_or(false);
        if is_active {
            let _ = state
                .runtime
                .engine
                .dispatch(PlayerCommand::ReloadCurrentTrackStream);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn clear_track_match(state: State<'_, AppState>, track_uri: String) -> Result<(), IpcError> {
    Ok(state.runtime.matcher.clear_match(&track_uri)?)
}

// --- Lyrics ---

#[tauri::command]
pub async fn get_lyrics(
    state: State<'_, AppState>,
    track_uri: String,
) -> Result<LyricsDoc, IpcError> {
    Ok(state.runtime.get_lyrics(&track_uri).await?)
}

// --- Importers ---

#[tauri::command]
pub async fn import_exportify_file(
    state: State<'_, AppState>,
    path: String,
) -> Result<ImportReport, IpcError> {
    let db = state.runtime.db.clone();
    let p = PathBuf::from(path);
    tokio::task::spawn_blocking(move || importer::exportify::import_exportify_path(&db, &p))
        .await
        .map_err(|e| IpcError {
            code: "import".into(),
            message: e.to_string(),
        })?
        .map_err(Into::into)
}

#[tauri::command]
pub async fn import_spotify_gdpr_zip(
    state: State<'_, AppState>,
    path: String,
) -> Result<ImportReport, IpcError> {
    let db = state.runtime.db.clone();
    let p = PathBuf::from(path);
    tokio::task::spawn_blocking(move || importer::spotify_gdpr::import_gdpr_zip(&db, &p))
        .await
        .map_err(|e| IpcError {
            code: "import".into(),
            message: e.to_string(),
        })?
        .map_err(Into::into)
}

#[tauri::command]
pub async fn import_public_playlist_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<ImportReport, IpcError> {
    Ok(state.runtime.import_public_playlist(&url).await?)
}

// --- Settings / Cache ---

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, IpcError> {
    Ok(state.runtime.get_settings()?)
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    patch: AppSettings,
) -> Result<AppSettings, IpcError> {
    Ok(state.runtime.update_settings(patch)?)
}

#[tauri::command]
pub fn get_cache_stats(state: State<'_, AppState>) -> Result<CacheStats, IpcError> {
    Ok(state.runtime.cache_stats()?)
}

#[tauri::command]
pub fn clear_ephemeral_cache(state: State<'_, AppState>) -> Result<CacheStats, IpcError> {
    Ok(state.runtime.clear_ephemeral_cache()?)
}

#[tauri::command]
pub fn get_storage_stats(
    state: State<'_, AppState>,
) -> Result<spomori_core::domain::StorageStats, IpcError> {
    Ok(state.runtime.get_storage_stats()?)
}

#[tauri::command]
pub fn clear_temp_cache(
    state: State<'_, AppState>,
) -> Result<spomori_core::domain::StorageStats, IpcError> {
    Ok(state.runtime.clear_temp_cache()?)
}

#[tauri::command]
pub async fn play_shared_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<String, IpcError> {
    Ok(state.runtime.play_shared_url(&url).await?)
}

#[tauri::command]
pub fn remove_track_from_playlist(
    state: State<'_, AppState>,
    playlist_uri: String,
    track_uri: String,
) -> Result<Option<usize>, IpcError> {
    Ok(state
        .runtime
        .remove_track_from_playlist(&playlist_uri, &track_uri)?)
}

#[tauri::command]
pub fn restore_track_to_playlist(
    state: State<'_, AppState>,
    playlist_uri: String,
    track_uri: String,
    index: Option<usize>,
) -> Result<(), IpcError> {
    Ok(state
        .runtime
        .restore_track_to_playlist(&playlist_uri, &track_uri, index)?)
}

#[tauri::command]
pub fn count_removed_synced_tracks(
    state: State<'_, AppState>,
    playlist_uri: String,
) -> Result<u32, IpcError> {
    Ok(state
        .runtime
        .count_removed_synced_tracks(&playlist_uri)?)
}

#[tauri::command]
pub fn restore_synced_playlist_removals(
    state: State<'_, AppState>,
    playlist_uri: String,
) -> Result<u32, IpcError> {
    Ok(state
        .runtime
        .restore_synced_playlist_removals(&playlist_uri)?)
}

#[tauri::command]
pub fn get_local_playlist_uris_for_track(
    state: State<'_, AppState>,
    track_uri: String,
) -> Result<Vec<String>, IpcError> {
    Ok(state
        .runtime
        .get_local_playlist_uris_for_track(&track_uri)?)
}

#[tauri::command]
pub fn hide_track(
    state: State<'_, AppState>,
    track_uri: String,
    title: String,
    artist: String,
    artwork_url: Option<String>,
) -> Result<(), IpcError> {
    Ok(state
        .runtime
        .hide_track(&track_uri, &title, &artist, artwork_url.as_deref())?)
}

#[tauri::command]
pub fn unhide_track(state: State<'_, AppState>, track_uri: String) -> Result<(), IpcError> {
    Ok(state.runtime.unhide_track(&track_uri)?)
}

#[tauri::command]
pub fn unhide_all_tracks(state: State<'_, AppState>) -> Result<u32, IpcError> {
    Ok(state.runtime.unhide_all_tracks()?)
}

#[tauri::command]
pub fn list_hidden_tracks(
    state: State<'_, AppState>,
) -> Result<Vec<spomori_core::domain::HiddenTrackItem>, IpcError> {
    Ok(state.runtime.list_hidden_tracks()?)
}

#[tauri::command]
pub async fn start_song_radio(
    state: State<'_, AppState>,
    track_uri: String,
    title: String,
    artist: String,
    yt_video_id: Option<String>,
) -> Result<u32, IpcError> {
    Ok(state
        .runtime
        .start_song_radio(&track_uri, &title, &artist, yt_video_id)
        .await?)
}

#[tauri::command]
pub fn export_library_backup_json(state: State<'_, AppState>) -> Result<String, IpcError> {
    Ok(state.runtime.export_library_backup_json()?)
}

#[tauri::command]
pub fn import_library_backup_json(
    state: State<'_, AppState>,
    json: String,
) -> Result<spomori_core::domain::BackupImportReport, IpcError> {
    Ok(state.runtime.import_library_backup_json(&json)?)
}

#[tauri::command]
pub fn list_listening_history(
    state: State<'_, AppState>,
    limit: u32,
) -> Result<Vec<spomori_core::domain::HistoryTrackItem>, IpcError> {
    Ok(state.runtime.list_listening_history(limit)?)
}

#[tauri::command]
pub fn set_track_audio_pin(
    state: State<'_, AppState>,
    track_uri: String,
    pinned: bool,
) -> Result<bool, IpcError> {
    Ok(state.runtime.cache.set_track_pin(&track_uri, pinned)?)
}

#[tauri::command]
pub fn rename_playlist(
    state: State<'_, AppState>,
    uri: String,
    name: String,
) -> Result<(), IpcError> {
    Ok(state
        .runtime
        .db
        .write(|c| playlists_repo::rename_playlist(c, &uri, &name))?)
}

#[tauri::command]
pub async fn download_track(
    state: State<'_, AppState>,
    track_uri: String,
) -> Result<bool, IpcError> {
    Ok(state.runtime.download_track(&track_uri).await?)
}

#[tauri::command]
pub fn download_playlist(
    state: State<'_, AppState>,
    playlist_uri: String,
) -> Result<u32, IpcError> {
    Ok(state.runtime.download_playlist(&playlist_uri)?)
}

#[tauri::command]
pub async fn start_radio(
    state: State<'_, AppState>,
    track_uri: String,
    play_immediately: bool,
) -> Result<u32, IpcError> {
    Ok(state
        .runtime
        .start_radio(&track_uri, play_immediately)
        .await?)
}

// --- M2B Dark Magic Gold Edition IPC ---

#[tauri::command]
pub fn set_spectrum_subscription(
    state: State<'_, AppState>,
    window_label: String,
    active: bool,
) -> Result<(), IpcError> {
    state.set_spectrum_sub(&window_label, active);
    Ok(())
}

#[tauri::command]
pub fn ban_item(
    state: State<'_, AppState>,
    kind: String,
    item_key: String,
    label: String,
) -> Result<(), IpcError> {
    Ok(state.runtime.ban_item(&kind, &item_key, &label)?)
}

#[tauri::command]
pub fn unban_item(
    state: State<'_, AppState>,
    kind: String,
    item_key: String,
) -> Result<(), IpcError> {
    Ok(state.runtime.unban_item(&kind, &item_key)?)
}

#[tauri::command]
pub fn list_banned_items(
    state: State<'_, AppState>,
) -> Result<Vec<spomori_core::domain::BannedItem>, IpcError> {
    Ok(state.runtime.list_banned_items()?)
}

#[tauri::command]
pub fn add_bookmark(
    state: State<'_, AppState>,
    track_uri: String,
    position_ms: u64,
    note: String,
) -> Result<spomori_core::domain::BookmarkItem, IpcError> {
    Ok(state.runtime.add_bookmark(&track_uri, position_ms, &note)?)
}

#[tauri::command]
pub fn list_bookmarks(
    state: State<'_, AppState>,
) -> Result<Vec<spomori_core::domain::BookmarkItem>, IpcError> {
    Ok(state.runtime.list_bookmarks()?)
}

#[tauri::command]
pub fn delete_bookmark(state: State<'_, AppState>, id: i64) -> Result<(), IpcError> {
    Ok(state.runtime.delete_bookmark(id)?)
}

#[tauri::command]
pub fn dedupe_playlist(
    state: State<'_, AppState>,
    playlist_uri: String,
) -> Result<spomori_core::domain::DedupeReport, IpcError> {
    Ok(state.runtime.dedupe_playlist(&playlist_uri)?)
}

#[tauri::command]
pub fn scan_local_folders(
    state: State<'_, AppState>,
    dirs: Option<Vec<String>>,
) -> Result<spomori_core::domain::LocalScanReport, IpcError> {
    Ok(state.runtime.scan_local_folders(dirs)?)
}

#[tauri::command]
pub fn get_wrapped_stats(
    state: State<'_, AppState>,
    range: String,
) -> Result<spomori_core::domain::WrappedStats, IpcError> {
    Ok(state.runtime.get_wrapped_stats(&range)?)
}

#[tauri::command]
pub fn set_scrobble_credentials(
    state: State<'_, AppState>,
    provider: String,
    token: Option<String>,
    api_key: Option<String>,
    api_secret: Option<String>,
    session_key: Option<String>,
) -> Result<(), IpcError> {
    match provider.as_str() {
        "listenbrainz" => {
            if let Some(t) = token {
                let _ = state.secure_store.set_secret("listenbrainz_token", t.trim());
            }
        }
        "lastfm" => {
            if let Some(k) = api_key {
                let _ = state.secure_store.set_secret("lastfm_api_key", k.trim());
            }
            if let Some(s) = api_secret {
                let _ = state.secure_store.set_secret("lastfm_api_secret", s.trim());
            }
            if let Some(sk) = session_key {
                let _ = state.secure_store.set_secret("lastfm_session_key", sk.trim());
            }
        }
        _ => {}
    }
    Ok(())
}

#[tauri::command]
pub async fn toggle_mini_player(app: tauri::AppHandle) -> Result<bool, IpcError> {
    crate::mini_player::toggle_mini_player(&app).map_err(|e| IpcError {
        code: "mini_player".into(),
        message: e,
    })
}

#[tauri::command]
pub async fn close_mini_player(app: tauri::AppHandle) -> Result<(), IpcError> {
    crate::mini_player::close_mini_player(&app);
    Ok(())
}

#[tauri::command]
pub async fn pre_resolve_track(
    state: State<'_, AppState>,
    track_uri: String,
) -> Result<bool, IpcError> {
    Ok(state.runtime.pre_resolve_track(&track_uri).await?)
}

#[tauri::command]
pub fn cancel_playlist_download(state: State<'_, AppState>, playlist_uri: String) {
    state.runtime.cancel_playlist_download(&playlist_uri);
}

#[tauri::command]
pub async fn get_playlist_recommendations(
    state: State<'_, AppState>,
    playlist_uri: String,
    seed_offset: u32,
    limit: Option<u32>,
) -> Result<Vec<spomori_core::domain::Track>, IpcError> {
    let lim = limit.unwrap_or(18).clamp(1, 30) as usize;
    Ok(state
        .runtime
        .get_playlist_recommendations(&playlist_uri, seed_offset, lim)
        .await?)
}

// --- M3 Android: 1-Tap Desktop <-> Android LAN Sync ---

#[tauri::command]
pub fn start_lan_sync_offer(
    state: State<'_, AppState>,
) -> Result<spomori_core::lan_sync::LanSyncOffer, IpcError> {
    let sp_dc = state
        .secure_store
        .get_secret("spotify_sp_dc")
        .ok()
        .flatten();
    let payload = spomori_core::lan_sync::export_payload(&state.runtime.db, sp_dc)?;
    Ok(spomori_core::lan_sync::start_one_shot_lan_server(payload)?)
}

#[tauri::command]
pub async fn pull_lan_sync_from_desktop(
    state: State<'_, AppState>,
    url: String,
    pin: String,
) -> Result<spomori_core::lan_sync::LanSyncImportReport, IpcError> {
    let payload =
        spomori_core::lan_sync::fetch_from_desktop(&state.runtime.http, &url, &pin).await?;
    if let Some(ref dc) = payload.sp_dc
        && !dc.trim().is_empty() {
            let _ = state.runtime.spotify.auth.set_sp_dc(dc).await;
        }
    Ok(spomori_core::lan_sync::import_payload(
        &state.runtime.db,
        payload,
    )?)
}
