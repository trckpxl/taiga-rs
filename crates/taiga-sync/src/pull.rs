//! One-shot download of a service's library into SQLite.

use taiga_services::Service;
use taiga_storage::Database;

use crate::SyncError;

/// What a [`pull_library`] run produced.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PullReport {
    /// Anime cache entries upserted (metadata included).
    pub anime: usize,
    /// Library rows upserted.
    pub entries: usize,
}

/// Downloads `service`'s full anime list and merges it into `db` under
/// `username`.
///
/// The pull is a **merge**: rows are inserted or updated, never deleted,
/// so local-only data (e.g. entries from another account or a service
/// that is temporarily incomplete) survives. Metadata and list entry are
/// written in one step, exactly like v1's `GetLibraryEntries` handler.
pub fn pull_library(
    service: &dyn Service,
    db: &Database,
    username: &str,
) -> Result<PullReport, SyncError> {
    let items = service.fetch_library()?;
    let mut report = PullReport::default();

    for item in items {
        db.upsert_anime(&item.anime)?;
        report.anime += 1;
        db.upsert_library(username, &item.entry)?;
        report.entries += 1;
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use taiga_core::{Anime, LibraryEntry, MyStatus, ServiceId};
    use taiga_services::LibraryItem;

    use super::*;
    use crate::test_support::FakeService;

    #[test]
    fn pull_merges_and_stays_idempotent() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");
        service.set_library(vec![
            item("19", "MONSTER", MyStatus::Completed),
            item("30", "STEINS;GATE", MyStatus::Watching),
        ]);

        let report = pull_library(&service, &db, "qbCassio").unwrap();
        assert_eq!(report.anime, 2);
        assert_eq!(report.entries, 2);
        assert_eq!(db.anime_count().unwrap(), 2);
        assert_eq!(db.library_count().unwrap(), 2);

        // Re-pulling the same data must not duplicate anything.
        let report = pull_library(&service, &db, "qbCassio").unwrap();
        assert_eq!(report.anime, 2);
        assert_eq!(db.anime_count().unwrap(), 2);
        assert_eq!(db.library_count().unwrap(), 2);

        // The library row resolves against the pulled cache.
        let entry = db
            .find_library(ServiceId::AniList, "qbCassio", "19")
            .unwrap()
            .expect("entry should exist");
        assert_eq!(entry.status, MyStatus::Completed);
        assert!(db.find_anime(ServiceId::AniList, "19").unwrap().is_some());
    }

    #[test]
    fn pull_propagates_service_errors() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");
        service.fail_fetch();
        assert!(pull_library(&service, &db, "qbCassio").is_err());
        assert_eq!(db.library_count().unwrap(), 0);
    }

    fn item(id: &str, title: &str, status: MyStatus) -> LibraryItem {
        let mut ids = BTreeMap::new();
        ids.insert(ServiceId::AniList, id.to_string());
        LibraryItem {
            anime: Anime {
                source: Some(ServiceId::AniList),
                ids,
                title: title.to_string(),
                ..Default::default()
            },
            entry: LibraryEntry {
                service: ServiceId::AniList,
                anime_id: id.to_string(),
                status,
                ..Default::default()
            },
        }
    }
}
