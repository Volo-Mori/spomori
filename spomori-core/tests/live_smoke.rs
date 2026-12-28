use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};

use reqwest::Client;
use serde_json::json;
use spomori_core::audio::decoder::{run_decode_loop, DecodeParams};
use spomori_core::audio::http_source::HttpRangeMediaSource;
use spomori_core::cache::UnifiedCacheManager;
use spomori_core::db::Database;
use spomori_core::ports::secure_store::MemorySecureStore;
use spomori_core::ports::{AudioResolver, CatalogProvider, SecureStore};
use spomori_core::spotify::auth::KEY_SP_DC;
use spomori_core::spotify::SpotifyCatalogClient;
use spomori_core::ytm::YtmAudioResolver;

#[tokio::test]
#[ignore]
async fn live_spotify_auth_and_catalog() {
    let sp_dc_path = std::path::PathBuf::from("../.neon-sp-dc.local");
    let sp_dc = std::fs::read_to_string(&sp_dc_path)
        .expect("missing ../.neon-sp-dc.local")
        .trim()
        .to_string();

    let db = Database::open_in_memory().unwrap();
    let http = Client::builder()
        .gzip(true)
        .build()
        .unwrap();
    let store: Arc<dyn SecureStore> = Arc::new(MemorySecureStore::default());
    store.set_secret(KEY_SP_DC, &sp_dc).unwrap();

    let client = SpotifyCatalogClient::new(db.clone(), http, store);

    // (a) Token exchange
    let toks = client
        .auth
        .get_valid_tokens(true)
        .await
        .expect("api/token must return HTTP 200 non-anonymous");
    assert!(!toks.is_anonymous, "expected isAnonymous: false");
    println!(
        "TOKEN OK: is_anonymous={} has_client_token={} expires_in_min={}",
        toks.is_anonymous,
        toks.client_token.is_some(),
        (toks.expires_at_unix_ms - chrono::Utc::now().timestamp_millis()) / 60_000
    );

    // (b) Home feed
    let shelves = match client.home_shelves().await {
        Ok(s) => s,
        Err(e) => {
            let raw = client
                .pathfinder
                .query("home", json!({"timeZone":"UTC","sp_t":"","facet":"","sectionItemsLimit":6}), true)
                .await;
            println!("HOME RAW ERR={e} RAW_KEYS={:?}", raw.ok().and_then(|v| v.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>())));
            panic!("home_shelves failed: {e}");
        }
    };
    println!("HOME SHELVES: count={}", shelves.len());
    for s in shelves.iter().take(3) {
        println!("  shelf='{}' items={}", s.title, s.items.len());
    }
    if shelves.is_empty() {
        let raw = client
            .pathfinder
            .query("home", json!({"timeZone":"UTC","sp_t":"","facet":"","sectionItemsLimit":6}), true)
            .await
            .unwrap();
        let keys = raw.pointer("/data/home").and_then(|v| v.as_object()).map(|m| m.keys().cloned().collect::<Vec<_>>());
        println!("HOME DEBUG data.home keys={keys:?}");
    }
    assert!(!shelves.is_empty(), "expected >0 home shelves");

    // (c) Liked Songs (fetchLibraryTracks)
    let liked_raw = client
        .pathfinder
        .query("fetchLibraryTracks", json!({"offset": 0, "limit": 25}), true)
        .await
        .expect("fetchLibraryTracks failed");
    let (liked_tracks, liked_total) = spomori_core::spotify::parsers::parse_library_tracks(&liked_raw);
    println!("LIKED SONGS: parsed={} total={}", liked_tracks.len(), liked_total);
    if liked_tracks.is_empty() {
        let sample = liked_raw.pointer("/data/me/library/tracks/items/0").cloned();
        println!("LIKED DEBUG item[0]={:?}", sample.map(|v| serde_json::to_string(&v).unwrap_or_default().chars().take(400).collect::<String>()));
    }
    assert!(!liked_tracks.is_empty(), "expected >0 liked songs");

    // (d) Playlist (first user playlist or well-known public playlist fallback)
    let lib_raw = client
        .pathfinder
        .query(
            "libraryV3",
            json!({
                "filters": [],
                "order": null,
                "textFilter": "",
                "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
                "limit": 20,
                "offset": 0,
                "flatten": false,
                "expandedFolders": [],
                "folderUri": null,
                "includeFoldersWhenFlattening": true
            }),
            true,
        )
        .await
        .expect("libraryV3 failed");
    let (playlists, albums, artists) = spomori_core::spotify::parsers::parse_library_v3(&lib_raw, 0);
    println!(
        "LIBRARY_V3: playlists={} albums={} artists={}",
        playlists.len(),
        albums.len(),
        artists.len()
    );
    let test_pl_uri = playlists
        .first()
        .map(|p| p.uri.clone())
        .unwrap_or_else(|| "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".to_string());
    let (pl_sum, pl_tracks) = client
        .get_playlist(&test_pl_uri)
        .await
        .expect("get_playlist failed");
    println!(
        "PLAYLIST OK: uri={} name='{}' tracks={}",
        pl_sum.uri,
        pl_sum.name,
        pl_tracks.len()
    );
    assert!(!pl_tracks.is_empty(), "expected >0 playlist tracks");
}

#[tokio::test]
#[ignore]
async fn live_ytm_resolve_and_symphonia_decode() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    let cache = UnifiedCacheManager::new(db, dir.path().join("cache")).unwrap();
    let http = Client::builder().gzip(true).build().unwrap();
    let ytm = Arc::new(YtmAudioResolver::new(dir.path().join("rp"), None));

    let cands = ytm
        .search_candidates("Daft Punk Get Lucky", 5)
        .await
        .expect("YTM search failed");
    assert!(!cands.is_empty(), "expected YTM search candidates");
    let top = &cands[0];
    println!(
        "YTM TOP MATCH: id={} title='{}' artist='{}' dur_ms={} atv={}",
        top.video_id, top.title, top.artist, top.duration_ms, top.is_atv
    );

    let resolved = ytm
        .resolve_stream(&top.video_id, true)
        .await
        .expect("resolve_stream failed");
    println!(
        "STREAM RESOLVED: backend={} mime={} bitrate_kbps={} itag={:?} len={:?}",
        resolved.source_backend,
        resolved.mime_type,
        resolved.bitrate_kbps,
        resolved.itag,
        resolved.content_length
    );

    let ext = if resolved.mime_type.contains("webm") || resolved.mime_type.contains("opus") {
        "webm"
    } else {
        "m4a"
    };
    let rt = tokio::runtime::Handle::current();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_t = cancel.clone();
    let track_uri = format!("ytm:track:{}", top.video_id);
    let hint_ext = Some(ext.to_string());

    let (decoded_frames, codec_label) = tokio::task::spawn_blocking(move || {
        let (src, _buf) = HttpRangeMediaSource::open_remote(
            track_uri,
            resolved,
            true,
            512 * 1024 * 1024,
            false,
            cache,
            ytm,
            http,
            rt,
            cancel_t.clone(),
        )
        .expect("HttpRangeMediaSource::open_remote failed");

        let (mut pcm_tx, mut pcm_rx) = rtrb::RingBuffer::<[f32; 2]>::new(96_000);
        let frames_counter = Arc::new(AtomicU64::new(0));
        let dur_out = Arc::new(AtomicU64::new(0));
        let codec_slot = Arc::new(std::sync::Mutex::new(String::new()));
        let codec_cb = codec_slot.clone();
        let fc = frames_counter.clone();

        // Drain PCM frames concurrently and cancel after 60,000 frames (~1.25s audio)
        let cancel_drain = cancel_t.clone();
        let drainer = std::thread::spawn(move || {
            let mut got = 0u64;
            let mut non_zero = 0u64;
            while got < 60_000 {
                match pcm_rx.pop() {
                    Ok(frame) => {
                        got += 1;
                        if frame[0].abs() > 1e-6 || frame[1].abs() > 1e-6 {
                            non_zero += 1;
                        }
                    }
                    Err(_) => {
                        if cancel_drain.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
            cancel_drain.store(true, Ordering::Release);
            (got, non_zero)
        });

        let res = run_decode_loop(
            Box::new(src),
            DecodeParams {
                hint_ext,
                output_rate: 48_000,
                start_position_ms: 0,
                gain_linear: 1.0,
                trim_silence: false,
            },
            &mut pcm_tx,
            cancel_t,
            fc,
            dur_out,
            move |lbl| *codec_cb.lock().unwrap() = lbl,
        );
        let (got, non_zero) = drainer.join().unwrap();
        let label = codec_slot.lock().unwrap().clone();
        println!("DECODE RESULT: res={res:?} codec='{label}' drained_frames={got} non_zero={non_zero}");
        assert!(res.is_ok(), "decode error: {res:?}");
        assert!(got >= 50_000, "expected >= 50,000 decoded frames, got {got}");
        (got, label)
    })
    .await
    .unwrap();

    println!("LIVE AUDIO PASS: frames={decoded_frames} codec='{codec_label}'");
}
