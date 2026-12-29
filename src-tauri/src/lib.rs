mod commands;
mod discord_rpc;
mod media_controls;
mod mini_player;
mod secure_store;
mod state;
mod tray;
mod webview_mem;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use spomori_core::SpomoriRuntime;
use tauri::{Manager, WindowEvent};

use discord_rpc::DiscordRpc;
use media_controls::SystemMediaControls;
use secure_store::PlatformSecureStore;
use state::{spawn_event_bridge, spawn_spectrum_bridge, AppState};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "spomori=info,spomori_core=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| dirs::data_local_dir().unwrap_or_default().join("Spomori"));

            let secure_store = Arc::new(PlatformSecureStore::new(&data_dir));
            let media_controls = Arc::new(SystemMediaControls::default());
            let rt_handle = tauri::async_runtime::handle().inner().clone();

            let runtime = SpomoriRuntime::init(
                data_dir,
                secure_store.clone(),
                media_controls.clone(),
                rt_handle,
            )
            .expect("failed to initialize SpomoriRuntime");

            // Attach Windows SMTC using main window HWND (desktop only)
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let Some(win) = app.get_webview_window("main") {
                let hwnd = win.window_handle().ok().and_then(|h| match h.as_raw() {
                    RawWindowHandle::Win32(w) => Some(w.hwnd.get() as *mut std::ffi::c_void),
                    _ => None,
                });
                media_controls.attach(hwnd, runtime.engine.clone());
            }

            let discord_rpc = DiscordRpc::new();
            let spectrum_subs = Arc::new(Mutex::new(HashSet::new()));

            let _ = tray::setup_tray(app.handle(), runtime.clone());
            spawn_event_bridge(
                app.handle().clone(),
                runtime.clone(),
                discord_rpc.clone(),
                secure_store.clone(),
            );
            spawn_spectrum_bridge(app.handle().clone(), runtime.clone(), spectrum_subs.clone());

            app.manage(AppState {
                runtime,
                media_controls,
                discord_rpc,
                secure_store,
                spectrum_subs,
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == mini_player::MINI_PLAYER_LABEL {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    if let Some(st) = window.try_state::<AppState>() {
                        st.set_spectrum_sub(mini_player::MINI_PLAYER_LABEL, false);
                    }
                    let _ = window.destroy();
                }
                return;
            }
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let minimize = window
                    .try_state::<AppState>()
                    .and_then(|st| st.runtime.get_settings().ok())
                    .map(|s| s.minimize_to_tray)
                    .unwrap_or(true);
                if minimize {
                    api.prevent_close();
                    if let Some(st) = window.try_state::<AppState>() {
                        st.set_spectrum_sub("main", false);
                    }
                    if let Some(wv) = window.app_handle().get_webview_window("main") {
                        webview_mem::set_low_memory_mode(&wv, true);
                        let _ = wv.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::login_spotify_ephemeral,
            commands::login_spotify_manual,
            commands::logout_spotify,
            commands::get_auth_status,
            commands::get_home_shelves,
            commands::search_catalog,
            commands::get_playlist_detail,
            commands::get_album_detail,
            commands::get_artist_detail,
            commands::sync_spotify_library,
            commands::query_tracks_window,
            commands::list_playlists,
            commands::create_local_playlist,
            commands::delete_playlist,
            commands::add_tracks_to_playlist,
            commands::remove_playlist_item,
            commands::toggle_like_track,
            commands::get_liked_track_uris,
            commands::get_playlist_track_uris,
            commands::list_saved_albums,
            commands::list_followed_artists,
            commands::dispatch_player_command,
            commands::get_playback_snapshot,
            commands::get_queue_tracks,
            commands::get_eq_config,
            commands::set_eq_config,
            commands::apply_eq_preset,
            commands::set_crossfade_secs,
            commands::set_replaygain_enabled,
            commands::get_match_candidates,
            commands::pin_track_match,
            commands::clear_track_match,
            commands::get_lyrics,
            commands::import_exportify_file,
            commands::import_spotify_gdpr_zip,
            commands::import_public_playlist_url,
            commands::get_settings,
            commands::update_settings,
            commands::get_cache_stats,
            commands::clear_ephemeral_cache,
            commands::get_storage_stats,
            commands::clear_temp_cache,
            commands::play_shared_url,
            commands::remove_track_from_playlist,
            commands::restore_track_to_playlist,
            commands::count_removed_synced_tracks,
            commands::restore_synced_playlist_removals,
            commands::get_local_playlist_uris_for_track,
            commands::hide_track,
            commands::unhide_track,
            commands::unhide_all_tracks,
            commands::list_hidden_tracks,
            commands::start_song_radio,
            commands::export_library_backup_json,
            commands::import_library_backup_json,
            commands::list_listening_history,
            commands::set_track_audio_pin,
            commands::rename_playlist,
            commands::download_track,
            commands::download_playlist,
            commands::cancel_playlist_download,
            commands::get_playlist_recommendations,
            commands::start_radio,
            commands::get_resolver_status,
            commands::reset_rustypipe_breaker,
            commands::set_dsp_config,
            commands::apply_dsp_preset,
            commands::set_spectrum_subscription,
            commands::ban_item,
            commands::unban_item,
            commands::list_banned_items,
            commands::add_bookmark,
            commands::list_bookmarks,
            commands::delete_bookmark,
            commands::dedupe_playlist,
            commands::scan_local_folders,
            commands::get_wrapped_stats,
            commands::set_scrobble_credentials,
            commands::toggle_mini_player,
            commands::close_mini_player,
            commands::pre_resolve_track,
            commands::start_lan_sync_offer,
            commands::pull_lan_sync_from_desktop,
        ])
        .run(tauri::generate_context!())
        .expect("error running Spomori");
}
