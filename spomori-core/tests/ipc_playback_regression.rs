use serde_json::json;
use spomori_core::db::{tracks_repo, Database};
use spomori_core::domain::{ArtistRef, PlayerCommand, Track};

/// Reproduces the exact Svelte 5 -> Tauri IPC payload sent when clicking Play on any track.
#[test]
fn player_command_deserializes_camel_case_from_svelte() {
    let play_track = json!({
        "type": "playTrack",
        "trackUri": "spotify:track:4D7u5KF7SP8"
    });
    let parsed: PlayerCommand = serde_json::from_value(play_track)
        .expect("PlayerCommand::PlayTrack must accept camelCase trackUri");
    assert!(matches!(parsed, PlayerCommand::PlayTrack { .. }));

    let play_ctx = json!({
        "type": "playContext",
        "contextUri": "spotify:playlist:03yIkfQh2z2Iow4VNHDkcu",
        "trackUris": ["spotify:track:1", "spotify:track:2"],
        "startIndex": 1
    });
    let parsed: PlayerCommand = serde_json::from_value(play_ctx)
        .expect("PlayerCommand::PlayContext must accept camelCase contextUri/trackUris/startIndex");
    assert!(matches!(parsed, PlayerCommand::PlayContext { start_index: 1, .. }));

    let seek = json!({ "type": "seek", "positionMs": 42000 });
    let parsed: PlayerCommand =
        serde_json::from_value(seek).expect("PlayerCommand::Seek must accept camelCase positionMs");
    assert!(matches!(parsed, PlayerCommand::Seek { position_ms: 42000 }));

    let enq = json!({ "type": "enqueueNext", "trackUri": "spotify:track:9" });
    assert!(serde_json::from_value::<PlayerCommand>(enq).is_ok());

    let enq_end = json!({ "type": "enqueueEnd", "trackUri": "spotify:track:9" });
    assert!(serde_json::from_value::<PlayerCommand>(enq_end).is_ok());

    let reorder = json!({ "type": "reorderQueue", "fromIndex": 0, "toIndex": 3 });
    assert!(serde_json::from_value::<PlayerCommand>(reorder).is_ok());

    // Ensure snake_case aliases remain backwards-compatible
    let snake = json!({ "type": "playTrack", "track_uri": "spotify:track:legacy" });
    assert!(serde_json::from_value::<PlayerCommand>(snake).is_ok());
}

/// Proves that batch-upserting liked tracks sets is_liked = 1 and populates get_liked_uris().
#[test]
fn liked_tracks_batch_populates_sidebar_count() {
    let db = Database::open_in_memory().unwrap();
    let tracks: Vec<Track> = (0..172)
        .map(|i| Track {
            uri: format!("spotify:track:liked_{i}"),
            source: "spotify".into(),
            source_id: format!("liked_{i}"),
            title: format!("Liked {i}"),
            artists: vec![ArtistRef {
                uri: "spotify:artist:1".into(),
                name: "Artist".into(),
            }],
            artists_display: "Artist".into(),
            album_uri: None,
            album_name: "Album".into(),
            track_number: Some(1),
            disc_number: Some(1),
            duration_ms: 200_000,
            isrc: None,
            explicit: false,
            artwork_url: None,
            accent_hex: None,
            loudness_lufs: None,
            replaygain_db: None,
            is_liked: false, // Even if caller forgot flag, mark_liked = true MUST flip it!
            is_pinned_audio: false,
            matched_video_id: None,
        })
        .collect();
    db.write(|c| tracks_repo::upsert_tracks_batch(c, &tracks, true)).unwrap();
    let liked = db.read(tracks_repo::get_liked_uris).unwrap();
    assert_eq!(liked.len(), 172);
}
