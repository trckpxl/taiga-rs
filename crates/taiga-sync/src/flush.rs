//! Push of pending sync events to the service.

use taiga_core::{MyStatus, QueueItem, QueueMode};
use taiga_services::{EntryUpdate, Service};
use taiga_storage::Database;

use crate::SyncError;

/// What a [`flush_queue`] run produced.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FlushReport {
    /// Events applied and removed from the queue.
    pub applied: usize,
    /// Events still queued (either not reached or left after a failure).
    pub remaining: usize,
}

/// The flush stopped early; everything up to `applied` was persisted and
/// the rest stays queued for the next attempt.
#[derive(Debug, thiserror::Error)]
#[error("flush stopped after {applied} item(s); {remaining} still queued: {source}")]
pub struct FlushError {
    pub applied: usize,
    pub remaining: usize,
    #[source]
    pub source: SyncError,
}

/// Pushes an account's pending [`QueueItem`]s to `service`, oldest first,
/// and removes each event from `sync_queue` only after it was applied
/// remotely *and* the local library row was updated.
///
/// On the first failure the flush stops: later events may depend on
/// earlier state, and transient errors (network, rate limits) should not
/// burn through the whole queue. The error carries how far it got.
///
/// Local state after a successful event:
/// - `add`/`update` → the service's response replaces the local
///   [`taiga_core::LibraryEntry`] (fresh `library_id`, `last_updated`),
/// - `delete` → the local row is removed.
pub fn flush_queue(
    db: &Database,
    service: &dyn Service,
    username: &str,
) -> Result<FlushReport, FlushError> {
    let queue = db
        .list_queue(service.id(), username)
        .map_err(|error| FlushError {
            applied: 0,
            remaining: 0,
            source: error.into(),
        })?;

    let total = queue.len();
    let mut applied = 0;

    for (id, item) in queue {
        if let Err(source) = apply_item(db, service, username, &item) {
            return Err(FlushError {
                applied,
                remaining: total - applied,
                source,
            });
        }
        db.delete_queue_item(id).map_err(|error| FlushError {
            applied,
            remaining: total - applied,
            source: error.into(),
        })?;
        applied += 1;
    }

    Ok(FlushReport {
        applied,
        remaining: total - applied,
    })
}

/// Applies one queued event to the service and mirrors the result locally.
fn apply_item(
    db: &Database,
    service: &dyn Service,
    username: &str,
    item: &QueueItem,
) -> Result<(), SyncError> {
    // The local row carries the service's list-entry ID, which AniList
    // needs for updates and deletes.
    let local = db.find_library(service.id(), username, &item.anime_id)?;
    let entry_id = local
        .as_ref()
        .map(|entry| entry.library_id.as_str())
        .filter(|id| !id.is_empty());

    match item.mode {
        QueueMode::Delete => {
            service.delete_entry(&item.anime_id, entry_id)?;
            db.delete_library(service.id(), username, &item.anime_id)?;
        }
        QueueMode::Add | QueueMode::Update => {
            let saved = service.save_entry(&item.anime_id, entry_id, &entry_update(item))?;
            db.upsert_library(username, &saved)?;
        }
    }
    Ok(())
}

/// Turns a queued event into the partial update sent to the service.
///
/// `add` events without an explicit status become `PlanToWatch` (both
/// services default to planning/require a status on creation); `update`
/// events leave the status untouched unless the queue recorded one.
fn entry_update(item: &QueueItem) -> EntryUpdate {
    let status = item.status.or(if item.mode == QueueMode::Add {
        Some(MyStatus::PlanToWatch)
    } else {
        None
    });

    EntryUpdate {
        progress: item.episode,
        score: item.score,
        status,
        date_start: item.date_start.clone(),
        date_end: item.date_finish.clone(),
        notes: item.notes.clone(),
        private: None,
        rewatching: item.enable_rewatching,
        rewatched_times: item.rewatched_times,
    }
}

#[cfg(test)]
mod tests {
    use taiga_core::{LibraryEntry, ServiceId};

    use super::*;
    use crate::test_support::FakeService;

    fn seed_queue(db: &Database, username: &str, items: &[QueueItem]) {
        for item in items {
            db.insert_queue_item(username, item).unwrap();
        }
    }

    fn queue_item(mode: QueueMode, anime_id: &str, time: &str) -> QueueItem {
        QueueItem {
            service: ServiceId::AniList,
            anime_id: anime_id.to_string(),
            mode,
            time: time.to_string(),
            episode: Some(12),
            score: None,
            status: if mode == QueueMode::Update {
                Some(MyStatus::Watching)
            } else {
                None
            },
            enable_rewatching: None,
            rewatched_times: None,
            notes: None,
            date_start: None,
            date_finish: None,
        }
    }

    fn library_row(anime_id: &str, library_id: &str) -> LibraryEntry {
        LibraryEntry {
            service: ServiceId::AniList,
            anime_id: anime_id.to_string(),
            library_id: library_id.to_string(),
            progress: 11,
            status: MyStatus::Watching,
            ..Default::default()
        }
    }

    #[test]
    fn flush_applies_in_order_and_empties_queue() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");

        db.upsert_library("qbCassio", &library_row("19", "lib-19"))
            .unwrap();
        db.upsert_library("qbCassio", &library_row("30", "lib-30"))
            .unwrap();

        seed_queue(
            &db,
            "qbCassio",
            &[
                queue_item(QueueMode::Add, "19", "2024-04-02 22:00:00"),
                queue_item(QueueMode::Update, "19", "2024-04-02 22:01:00"),
                queue_item(QueueMode::Delete, "30", "2024-04-02 22:02:00"),
            ],
        );

        let report = flush_queue(&db, &service, "qbCassio").unwrap();
        assert_eq!(report.applied, 3);
        assert_eq!(report.remaining, 0);
        assert_eq!(db.queue_count().unwrap(), 0);

        // The add defaulted to PlanToWatch, the update kept its status.
        let saved = service.saved();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].0, "19");
        assert_eq!(saved[0].2.status, Some(MyStatus::PlanToWatch));
        assert_eq!(saved[1].0, "19");
        assert_eq!(saved[1].2.status, Some(MyStatus::Watching));

        // The delete used the local list-entry ID and removed the row.
        assert_eq!(
            service.deleted(),
            vec![("30".to_string(), Some("lib-30".to_string()))]
        );
        assert!(
            db.find_library(ServiceId::AniList, "qbCassio", "30")
                .unwrap()
                .is_none()
        );
        // The untouched row survived.
        assert!(
            db.find_library(ServiceId::AniList, "qbCassio", "19")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn flush_stops_on_error_and_keeps_remaining() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");
        // First save succeeds, the second one fails.
        service.fail_save_after(1);

        seed_queue(
            &db,
            "qbCassio",
            &[
                queue_item(QueueMode::Update, "19", "2024-04-02 22:00:00"),
                queue_item(QueueMode::Update, "30", "2024-04-02 22:01:00"),
                queue_item(QueueMode::Update, "51", "2024-04-02 22:02:00"),
            ],
        );

        let error = flush_queue(&db, &service, "qbCassio").unwrap_err();
        assert_eq!(error.applied, 1);
        assert_eq!(error.remaining, 2);

        // The applied event is gone; the failed one and the untouched one
        // are still queued.
        assert_eq!(db.queue_count().unwrap(), 2);
        let remaining: Vec<_> = db
            .list_queue(ServiceId::AniList, "qbCassio")
            .unwrap()
            .into_iter()
            .map(|(_, item)| item.anime_id)
            .collect();
        assert_eq!(remaining, vec!["30", "51"]);
    }

    #[test]
    fn flush_empty_queue_is_a_noop() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");
        let report = flush_queue(&db, &service, "qbCassio").unwrap();
        assert_eq!(report, FlushReport::default());
        assert!(service.saved().is_empty());
    }

    #[test]
    fn flush_delete_without_local_row_passes_no_entry_id() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");

        seed_queue(
            &db,
            "qbCassio",
            &[queue_item(QueueMode::Delete, "9999", "2024-04-02 22:00:00")],
        );

        let report = flush_queue(&db, &service, "qbCassio").unwrap();
        assert_eq!(report.applied, 1);
        assert_eq!(service.deleted(), vec![("9999".to_string(), None)]);
    }

    #[test]
    fn flush_forwards_service_errors() {
        let db = Database::open_in_memory().unwrap();
        let service = FakeService::new(ServiceId::AniList, "qbCassio");
        service.fail_delete();

        seed_queue(
            &db,
            "qbCassio",
            &[queue_item(QueueMode::Delete, "19", "2024-04-02 22:00:00")],
        );

        let error = flush_queue(&db, &service, "qbCassio").unwrap_err();
        assert_eq!(error.applied, 0);
        assert_eq!(error.remaining, 1);
        assert!(error.to_string().contains("fake delete failure"));
        assert_eq!(db.queue_count().unwrap(), 1);
    }
}
