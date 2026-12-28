pub mod exportify;
pub mod public_playlist;
pub mod spotify_gdpr;

#[cfg(test)]
mod tests {
    use super::exportify::import_csv_bytes;
    use crate::db::{playlists_repo, tracks_repo, Database};
    use crate::domain::{ImportReport, SortDir, SortField, TrackScope, TrackWindowQuery};

    #[test]
    fn imports_exportify_csv_and_queries_window() {
        let db = Database::open_in_memory().unwrap();
        let csv_data = "\
Track URI,Track Name,Artist Name(s),Album Name,Duration (ms),ISRC,Explicit
spotify:track:1,Blinding Lights,The Weeknd,After Hours,200040,USUG11904206,false
spotify:track:2,Starboy,\"The Weeknd, Daft Punk\",Starboy,230453,USUG11600976,true
";
        let mut report = ImportReport {
            job_id: "test".into(),
            format: "exportify".into(),
            playlists_created: 0,
            tracks_imported: 0,
            liked_tracks_imported: 0,
            skipped: 0,
            warnings: vec![],
        };
        import_csv_bytes(&db, "Night Drive", csv_data.as_bytes(), &mut report).unwrap();
        assert_eq!(report.playlists_created, 1);
        assert_eq!(report.tracks_imported, 2);

        let pls = db.read(playlists_repo::list_playlists).unwrap();
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].name, "Night Drive");

        let page = db
            .read(|conn| {
                tracks_repo::query_window(
                    conn,
                    &TrackWindowQuery {
                        scope: TrackScope::Playlist {
                            uri: pls[0].uri.clone(),
                        },
                        filter: Some("star".into()),
                        sort_by: SortField::Position,
                        sort_dir: SortDir::Asc,
                        offset: 0,
                        limit: 60,
                    },
                )
            })
            .unwrap();
        assert_eq!(page.total_count, 1);
        assert_eq!(page.items[0].title, "Starboy");
        assert!(page.items[0].explicit);
    }
}
