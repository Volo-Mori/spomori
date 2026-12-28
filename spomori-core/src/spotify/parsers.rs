use serde_json::Value;

use crate::domain::{
    AlbumDetail, ArtistDetail, ArtistRef, FollowedArtist, HomeShelf, PlaylistSummary, SavedAlbum,
    SearchResults, ShelfItem, Track,
};

fn pick_best_image(val: &Value) -> Option<String> {
    let sources = val
        .get("sources")
        .or_else(|| val.pointer("/coverArt/sources"))
        .or_else(|| val.pointer("/visuals/avatarImage/sources"))
        .or_else(|| val.pointer("/images/items/0/sources"))
        .and_then(|v| v.as_array())?;
    sources
        .iter()
        .max_by_key(|s| s.get("width").and_then(|w| w.as_u64()).unwrap_or(0))
        .and_then(|s| s.get("url").and_then(|u| u.as_str()))
        .map(str::to_string)
}

fn pick_accent_hex(val: &Value) -> Option<String> {
    val.pointer("/coverArt/extractedColors/colorDark/hex")
        .or_else(|| val.pointer("/coverArt/extractedColors/colorRaw/hex"))
        .or_else(|| val.pointer("/visuals/avatarImage/extractedColors/colorDark/hex"))
        .or_else(|| val.pointer("/images/items/0/extractedColors/colorDark/hex"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

fn extract_id_from_uri(uri: &str) -> String {
    uri.rsplit(':').next().unwrap_or(uri).to_string()
}

pub fn parse_track_node(node: &Value, fallback_album: Option<(&str, &str, Option<&str>)>) -> Option<Track> {
    let data = node.get("track").or_else(|| node.get("data")).unwrap_or(node);
    let uri = data
        .get("uri")
        .or_else(|| data.get("_uri"))
        .or_else(|| node.get("uri"))
        .or_else(|| node.get("_uri"))
        .or_else(|| node.pointer("/track/_uri"))
        .or_else(|| node.pointer("/track/uri"))
        .and_then(|v| v.as_str())?;
    if !uri.starts_with("spotify:track:") {
        return None;
    }
    let title = data
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown Track")
        .to_string();

    let mut artists = Vec::new();
    if let Some(items) = data.pointer("/artists/items").and_then(|v| v.as_array()) {
        for item in items {
            let a_uri = item
                .get("uri")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let a_name = item
                .pointer("/profile/name")
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !a_name.is_empty() {
                artists.push(ArtistRef {
                    uri: a_uri,
                    name: a_name,
                });
            }
        }
    }
    let artists_display = artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    let album_of_track = data.get("albumOfTrack").or_else(|| data.get("album"));
    let album_uri = album_of_track
        .and_then(|a| a.get("uri").and_then(|v| v.as_str()))
        .map(str::to_string)
        .or_else(|| fallback_album.map(|f| f.0.to_string()));
    let album_name = album_of_track
        .and_then(|a| a.get("name").and_then(|v| v.as_str()))
        .map(str::to_string)
        .or_else(|| fallback_album.map(|f| f.1.to_string()))
        .unwrap_or_default();
    let artwork_url = album_of_track
        .and_then(pick_best_image)
        .or_else(|| fallback_album.and_then(|f| f.2.map(str::to_string)));
    let accent_hex = album_of_track.and_then(pick_accent_hex);

    let duration_ms = data
        .pointer("/duration/totalMilliseconds")
        .or_else(|| data.pointer("/trackDuration/totalMilliseconds"))
        .or_else(|| data.get("duration_ms"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let explicit = data
        .pointer("/contentRating/label")
        .and_then(|v| v.as_str())
        .map(|s| s.eq_ignore_ascii_case("EXPLICIT"))
        .unwrap_or(false);

    let isrc = data
        .pointer("/externalIds/isrc")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Some(Track {
        uri: uri.to_string(),
        source: "spotify".into(),
        source_id: extract_id_from_uri(uri),
        title,
        artists,
        artists_display,
        album_uri,
        album_name,
        track_number: data.get("trackNumber").and_then(|v| v.as_u64()).map(|v| v as u32),
        disc_number: data.get("discNumber").and_then(|v| v.as_u64()).map(|v| v as u32),
        duration_ms,
        isrc,
        explicit,
        artwork_url,
        accent_hex,
        loudness_lufs: None,
        replaygain_db: None,
        is_liked: false,
        is_pinned_audio: false,
        matched_video_id: None,
    })
}

pub fn parse_home_shelves(root: &Value) -> Vec<HomeShelf> {
    let mut shelves = Vec::new();
    let Some(sections) = root
        .pointer("/data/home/sectionContainer/sections/items")
        .and_then(|v| v.as_array())
    else {
        return shelves;
    };

    for (idx, sec) in sections.iter().enumerate() {
        let title = sec
            .pointer("/data/title/transformedLabel")
            .or_else(|| sec.pointer("/data/title/text"))
            .and_then(|v| v.as_str())
            .unwrap_or("For You")
            .to_string();
        let uri_id = sec
            .get("uri")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("shelf-{idx}"));

        let mut items = Vec::new();
        if let Some(sec_items) = sec.pointer("/sectionItems/items").and_then(|v| v.as_array()) {
            for entry in sec_items {
                let data = entry.pointer("/content/data").unwrap_or(entry);
                let typename = data.get("__typename").and_then(|v| v.as_str()).unwrap_or("");
                // Zero podcasts / audiobooks clutter on Home feed
                if typename.contains("Podcast") || typename.contains("Episode") || typename.contains("Audiobook") {
                    continue;
                }
                let Some(uri) = data.get("uri").and_then(|v| v.as_str()) else {
                    continue;
                };
                let kind = if uri.contains(":playlist:") {
                    "playlist"
                } else if uri.contains(":album:") {
                    "album"
                } else if uri.contains(":artist:") {
                    "artist"
                } else if uri.contains(":track:") {
                    "track"
                } else {
                    continue;
                };
                let item_title = data
                    .get("name")
                    .or_else(|| data.pointer("/profile/name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if item_title.is_empty() {
                    continue;
                }
                let subtitle = data
                    .get("description")
                    .or_else(|| data.pointer("/ownerV2/data/name"))
                    .or_else(|| data.pointer("/artists/items/0/profile/name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                items.push(ShelfItem {
                    uri: uri.to_string(),
                    kind: kind.to_string(),
                    title: item_title,
                    subtitle,
                    artwork_url: pick_best_image(data),
                    accent_hex: pick_accent_hex(data),
                });
            }
        }
        if !items.is_empty() {
            shelves.push(HomeShelf {
                id: uri_id,
                title,
                items,
            });
        }
    }
    shelves
}

pub fn parse_search_results(root: &Value) -> SearchResults {
    let mut out = SearchResults {
        source: "spotify".into(),
        ..Default::default()
    };
    let Some(sv2) = root.pointer("/data/searchV2") else {
        return out;
    };

    if let Some(items) = sv2.pointer("/tracksV2/items").and_then(|v| v.as_array()) {
        for item in items {
            if let Some(t) = parse_track_node(item.pointer("/item/data").unwrap_or(item), None) {
                out.tracks.push(t);
            }
        }
    }
    if let Some(items) = sv2.pointer("/albumsV2/items").and_then(|v| v.as_array()) {
        for item in items {
            let d = item.get("data").unwrap_or(item);
            if let (Some(uri), Some(name)) = (
                d.get("uri").and_then(|v| v.as_str()),
                d.get("name").and_then(|v| v.as_str()),
            ) {
                let subtitle = d
                    .pointer("/artists/items/0/profile/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                out.albums.push(ShelfItem {
                    uri: uri.to_string(),
                    kind: "album".into(),
                    title: name.to_string(),
                    subtitle,
                    artwork_url: pick_best_image(d),
                    accent_hex: pick_accent_hex(d),
                });
            }
        }
    }
    if let Some(items) = sv2.pointer("/artists/items").and_then(|v| v.as_array()) {
        for item in items {
            let d = item.get("data").unwrap_or(item);
            if let (Some(uri), Some(name)) = (
                d.get("uri").and_then(|v| v.as_str()),
                d.pointer("/profile/name").and_then(|v| v.as_str()),
            ) {
                out.artists.push(ShelfItem {
                    uri: uri.to_string(),
                    kind: "artist".into(),
                    title: name.to_string(),
                    subtitle: "Artist".into(),
                    artwork_url: pick_best_image(d),
                    accent_hex: pick_accent_hex(d),
                });
            }
        }
    }
    if let Some(items) = sv2.pointer("/playlists/items").and_then(|v| v.as_array()) {
        for item in items {
            let d = item.get("data").unwrap_or(item);
            if let (Some(uri), Some(name)) = (
                d.get("uri").and_then(|v| v.as_str()),
                d.get("name").and_then(|v| v.as_str()),
            ) {
                let subtitle = d
                    .pointer("/ownerV2/data/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Playlist")
                    .to_string();
                out.playlists.push(ShelfItem {
                    uri: uri.to_string(),
                    kind: "playlist".into(),
                    title: name.to_string(),
                    subtitle,
                    artwork_url: pick_best_image(d),
                    accent_hex: pick_accent_hex(d),
                });
            }
        }
    }
    out
}

pub fn parse_playlist(root: &Value, uri: &str) -> (PlaylistSummary, Vec<Track>, u32) {
    let pv2 = root.pointer("/data/playlistV2").unwrap_or(&Value::Null);
    let name = pv2
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Playlist")
        .to_string();
    let description = pv2
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let owner_name = pv2
        .pointer("/ownerV2/data/name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let artwork_url = pick_best_image(pv2);
    let accent_hex = pick_accent_hex(pv2);
    let total_count = pv2
        .pointer("/content/totalCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;

    let mut tracks = Vec::new();
    if let Some(items) = pv2.pointer("/content/items").and_then(|v| v.as_array()) {
        for item in items {
            if let Some(node) = item.get("itemV2") {
                if let Some(t) = parse_track_node(node, None) {
                    tracks.push(t);
                }
            }
        }
    }

    let summary = PlaylistSummary {
        uri: uri.to_string(),
        source: "spotify".into(),
        name,
        description,
        owner_name,
        artwork_url,
        accent_hex,
        track_count: total_count.max(tracks.len() as u32),
        is_pinned: false,
    };
    (summary, tracks, total_count)
}

pub fn parse_album(root: &Value, uri: &str) -> AlbumDetail {
    let a = root.pointer("/data/albumUnion").unwrap_or(&Value::Null);
    let name = a
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Album")
        .to_string();
    let artwork_url = pick_best_image(a);
    let accent_hex = pick_accent_hex(a);
    let release_date = a
        .pointer("/date/isoString")
        .and_then(|v| v.as_str())
        .map(|s| s.chars().take(10).collect::<String>());
    let copyright = a
        .pointer("/copyright/items/0/text")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let mut artists = Vec::new();
    if let Some(items) = a.pointer("/artists/items").and_then(|v| v.as_array()) {
        for item in items {
            let a_uri = item.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let a_name = item
                .pointer("/profile/name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !a_name.is_empty() {
                artists.push(ArtistRef { uri: a_uri, name: a_name });
            }
        }
    }
    let artists_display = artists.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ");
    let mut tracks = Vec::new();
    if let Some(items) = a.pointer("/tracksV2/items").or_else(|| a.pointer("/tracks/items")).and_then(|v| v.as_array()) {
        for item in items {
            let node = item.get("track").unwrap_or(item);
            if let Some(mut t) = parse_track_node(node, Some((uri, &name, artwork_url.as_deref()))) {
                if t.accent_hex.is_none() {
                    t.accent_hex = accent_hex.clone();
                }
                tracks.push(t);
            }
        }
    }
    let total_tracks = a
        .pointer("/tracksV2/totalCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(tracks.len() as u64) as u32;

    AlbumDetail {
        uri: uri.to_string(),
        name,
        artists,
        artists_display,
        release_date,
        copyright,
        artwork_url,
        accent_hex,
        total_tracks,
        tracks,
    }
}

pub fn parse_artist(root: &Value, uri: &str) -> ArtistDetail {
    let a = root.pointer("/data/artistUnion").unwrap_or(&Value::Null);
    let name = a
        .pointer("/profile/name")
        .and_then(|v| v.as_str())
        .unwrap_or("Artist")
        .to_string();
    let artwork_url = pick_best_image(a);
    let accent_hex = pick_accent_hex(a);
    let monthly_listeners = a.pointer("/stats/monthlyListeners").and_then(|v| v.as_u64());
    let followers = a.pointer("/stats/followers").and_then(|v| v.as_u64());
    let bio = a
        .pointer("/profile/biography/text")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let mut top_tracks = Vec::new();
    if let Some(items) = a.pointer("/discography/topTracks/items").and_then(|v| v.as_array()) {
        for item in items {
            if let Some(t) = parse_track_node(item.get("track").unwrap_or(item), None) {
                top_tracks.push(t);
            }
        }
    }

    let parse_release_shelf = |path: &str| -> Vec<ShelfItem> {
        let mut out = Vec::new();
        if let Some(items) = a.pointer(path).and_then(|v| v.as_array()) {
            for item in items {
                let rel = item.pointer("/releases/items/0").unwrap_or(item);
                if let (Some(u), Some(n)) = (rel.get("uri").and_then(|v| v.as_str()), rel.get("name").and_then(|v| v.as_str())) {
                    let yr = rel.pointer("/date/year").and_then(|v| v.as_u64()).map(|y| y.to_string()).unwrap_or_default();
                    out.push(ShelfItem {
                        uri: u.to_string(),
                        kind: "album".into(),
                        title: n.to_string(),
                        subtitle: yr,
                        artwork_url: pick_best_image(rel),
                        accent_hex: pick_accent_hex(rel),
                    });
                }
            }
        }
        out
    };

    let albums = parse_release_shelf("/discography/albums/items");
    let singles = parse_release_shelf("/discography/singles/items");

    let mut related_artists = Vec::new();
    if let Some(items) = a.pointer("/relatedContent/relatedArtists/items").and_then(|v| v.as_array()) {
        for item in items {
            if let (Some(u), Some(n)) = (
                item.get("uri").and_then(|v| v.as_str()),
                item.pointer("/profile/name").and_then(|v| v.as_str()),
            ) {
                related_artists.push(ShelfItem {
                    uri: u.to_string(),
                    kind: "artist".into(),
                    title: n.to_string(),
                    subtitle: "Artist".into(),
                    artwork_url: pick_best_image(item),
                    accent_hex: pick_accent_hex(item),
                });
            }
        }
    }

    ArtistDetail {
        uri: uri.to_string(),
        name,
        artwork_url,
        accent_hex,
        monthly_listeners,
        followers,
        bio,
        top_tracks,
        albums,
        singles,
        related_artists,
    }
}

pub fn parse_library_v3(root: &Value, ts_ms: i64) -> (Vec<PlaylistSummary>, Vec<SavedAlbum>, Vec<FollowedArtist>) {
    let mut playlists = Vec::new();
    let mut albums = Vec::new();
    let mut artists = Vec::new();

    if let Some(items) = root.pointer("/data/me/libraryV3/items").and_then(|v| v.as_array()) {
        for item in items {
            let d = item.pointer("/item/data").unwrap_or(item);
            let uri = item.pointer("/item/_uri").or_else(|| d.get("uri")).and_then(|v| v.as_str()).unwrap_or("");
            if uri.starts_with("spotify:playlist:") {
                let name = d.get("name").and_then(|v| v.as_str()).unwrap_or("Playlist").to_string();
                let owner_name = d.pointer("/ownerV2/data/name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                playlists.push(PlaylistSummary {
                    uri: uri.to_string(),
                    source: "spotify".into(),
                    name,
                    description: d.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    owner_name,
                    artwork_url: pick_best_image(d),
                    accent_hex: pick_accent_hex(d),
                    track_count: d.pointer("/content/totalCount").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    is_pinned: false,
                });
            } else if uri.starts_with("spotify:album:") {
                let name = d.get("name").and_then(|v| v.as_str()).unwrap_or("Album").to_string();
                let artists_display = d
                    .pointer("/artists/items/0/profile/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                albums.push(SavedAlbum {
                    uri: uri.to_string(),
                    name,
                    artists_display,
                    release_date: d.pointer("/date/year").and_then(|v| v.as_u64()).map(|y| y.to_string()),
                    total_tracks: d.pointer("/tracks/totalCount").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    artwork_url: pick_best_image(d),
                    accent_hex: pick_accent_hex(d),
                    saved_at: ts_ms,
                });
            } else if uri.starts_with("spotify:artist:") {
                let name = d.pointer("/profile/name").and_then(|v| v.as_str()).unwrap_or("Artist").to_string();
                artists.push(FollowedArtist {
                    uri: uri.to_string(),
                    name,
                    artwork_url: pick_best_image(d),
                    accent_hex: pick_accent_hex(d),
                    followers: None,
                    followed_at: ts_ms,
                });
            }
        }
    }
    (playlists, albums, artists)
}

pub fn parse_library_tracks(root: &Value) -> (Vec<Track>, u32) {
    let total = root
        .pointer("/data/me/library/tracks/totalCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let mut out = Vec::new();
    if let Some(items) = root.pointer("/data/me/library/tracks/items").and_then(|v| v.as_array()) {
        for item in items {
            if let Some(mut t) = parse_track_node(
                item.get("track").unwrap_or(item),
                None,
            ) {
                t.is_liked = true;
                out.push(t);
            }
        }
    }
    (out, total)
}
