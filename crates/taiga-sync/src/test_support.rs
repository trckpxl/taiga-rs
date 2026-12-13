//! Test doubles shared by the engine's test modules.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use taiga_core::{Anime, LibraryEntry, MyStatus, ServiceId};
use taiga_services::{EntryUpdate, LibraryItem, Service};

/// One recorded `save_entry` call.
pub(crate) type SavedCall = (String, Option<String>, EntryUpdate);

/// One recorded `delete_entry` call.
pub(crate) type DeletedCall = (String, Option<String>);

/// In-memory [`Service`] double: serves a canned library, records writes
/// and can be told to fail on demand.
pub(crate) struct FakeService {
    id: ServiceId,
    username: String,
    library: Mutex<Vec<LibraryItem>>,
    saved: Mutex<Vec<SavedCall>>,
    deleted: Mutex<Vec<DeletedCall>>,
    /// `Some(n)` → the `(n+1)`-th save fails.
    fail_save_after: Mutex<Option<usize>>,
    fail_fetch: AtomicBool,
    fail_delete: AtomicBool,
}

impl FakeService {
    pub(crate) fn new(id: ServiceId, username: &str) -> Self {
        Self {
            id,
            username: username.to_string(),
            library: Mutex::new(Vec::new()),
            saved: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
            fail_save_after: Mutex::new(None),
            fail_fetch: AtomicBool::new(false),
            fail_delete: AtomicBool::new(false),
        }
    }

    pub(crate) fn set_library(&self, items: Vec<LibraryItem>) {
        *self.library.lock().unwrap() = items;
    }

    pub(crate) fn fail_fetch(&self) {
        self.fail_fetch.store(true, Ordering::SeqCst);
    }

    pub(crate) fn fail_save_after(&self, successes: usize) {
        *self.fail_save_after.lock().unwrap() = Some(successes);
    }

    pub(crate) fn fail_delete(&self) {
        self.fail_delete.store(true, Ordering::SeqCst);
    }

    pub(crate) fn saved(&self) -> Vec<SavedCall> {
        self.saved.lock().unwrap().clone()
    }

    pub(crate) fn deleted(&self) -> Vec<DeletedCall> {
        self.deleted.lock().unwrap().clone()
    }
}

impl Service for FakeService {
    fn id(&self) -> ServiceId {
        self.id
    }

    fn username(&self) -> &str {
        &self.username
    }

    fn fetch_library(&self) -> taiga_services::Result<Vec<LibraryItem>> {
        if self.fail_fetch.load(Ordering::SeqCst) {
            return Err(taiga_services::Error::Service("fake fetch failure".into()));
        }
        Ok(self.library.lock().unwrap().clone())
    }

    fn fetch_anime(&self, id: &str) -> taiga_services::Result<Anime> {
        Ok(Anime {
            source: Some(self.id),
            ids: std::iter::once((self.id, id.to_string())).collect(),
            ..Default::default()
        })
    }

    fn search_anime(&self, _title: &str) -> taiga_services::Result<Vec<Anime>> {
        Ok(Vec::new())
    }

    fn save_entry(
        &self,
        anime_id: &str,
        entry_id: Option<&str>,
        update: &EntryUpdate,
    ) -> taiga_services::Result<LibraryEntry> {
        let mut saved = self.saved.lock().unwrap();
        if let Some(limit) = *self.fail_save_after.lock().unwrap()
            && saved.len() >= limit
        {
            return Err(taiga_services::Error::Service("fake save failure".into()));
        }
        saved.push((
            anime_id.to_string(),
            entry_id.map(str::to_string),
            update.clone(),
        ));

        Ok(LibraryEntry {
            service: self.id,
            anime_id: anime_id.to_string(),
            library_id: entry_id.unwrap_or_default().to_string(),
            progress: update.progress.unwrap_or(0),
            score: update.score.unwrap_or(0),
            status: update.status.unwrap_or(MyStatus::PlanToWatch),
            date_start: update.date_start.clone(),
            date_end: update.date_end.clone(),
            notes: update.notes.clone().unwrap_or_default(),
            rewatching: update.rewatching.unwrap_or(false),
            rewatched_times: update.rewatched_times.unwrap_or(0),
            ..Default::default()
        })
    }

    fn delete_entry(&self, anime_id: &str, entry_id: Option<&str>) -> taiga_services::Result<()> {
        if self.fail_delete.load(Ordering::SeqCst) {
            return Err(taiga_services::Error::Service("fake delete failure".into()));
        }
        self.deleted
            .lock()
            .unwrap()
            .push((anime_id.to_string(), entry_id.map(str::to_string)));
        Ok(())
    }
}
