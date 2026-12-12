//! The [`Service`] abstraction shared by AniList and MyAnimeList.

use taiga_core::{Anime, LibraryEntry, MyStatus, ServiceId};

use crate::error::Result;

/// One anime together with the user's list entry for it.
///
/// Both services return metadata and list state in the same response
/// (AniList's `MediaListCollection`, MAL's `animelist` with
/// `list_status`), so a single fetch yields these pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryItem {
    pub anime: Anime,
    pub entry: LibraryEntry,
}

/// Partial update applied to a library entry.
///
/// `None` means "leave untouched". Score uses Taiga's internal 0..100
/// scale (`taiga_core::LibraryEntry::score`); clients convert to their
/// native scale (AniList `POINT_100` needs no conversion, MAL uses 0..10).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EntryUpdate {
    pub progress: Option<u32>,
    pub score: Option<u32>,
    pub status: Option<MyStatus>,
    /// `YYYY-MM-DD`; v1-style partial dates (`2011-00-00`) are accepted.
    pub date_start: Option<String>,
    pub date_end: Option<String>,
    pub notes: Option<String>,
    pub private: Option<bool>,
    pub rewatching: Option<bool>,
    pub rewatched_times: Option<u32>,
}

impl EntryUpdate {
    /// Whether there is nothing to send.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Read/write access to the user's library on one online service.
///
/// Implementations are synchronous; callers are expected to run them on
/// a worker thread. Implementations refresh expired tokens themselves
/// where the service supports it (MyAnimeList).
pub trait Service: Send + Sync {
    /// Which service this client talks to.
    fn id(&self) -> ServiceId;

    /// Account name the client is authenticated as.
    fn username(&self) -> &str;

    /// Downloads the full anime list, including metadata for each entry.
    fn fetch_library(&self) -> Result<Vec<LibraryItem>>;

    /// Downloads metadata for a single anime by its ID on this service.
    fn fetch_anime(&self, id: &str) -> Result<Anime>;

    /// Searches by title and returns matching metadata.
    fn search_anime(&self, title: &str) -> Result<Vec<Anime>>;

    /// Creates or updates the list entry for `anime_id`.
    ///
    /// `entry_id` is the service's own list-entry ID when known (AniList
    /// keys saves by it when present; MAL always keys by anime ID).
    /// A missing `status` on a *new* entry defaults to
    /// [`MyStatus::PlanToWatch`].
    fn save_entry(
        &self,
        anime_id: &str,
        entry_id: Option<&str>,
        update: &EntryUpdate,
    ) -> Result<LibraryEntry>;

    /// Removes `anime_id` from the list.
    fn delete_entry(&self, anime_id: &str, entry_id: Option<&str>) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_update_is_empty() {
        assert!(EntryUpdate::default().is_empty());
        assert!(
            !EntryUpdate {
                progress: Some(1),
                ..Default::default()
            }
            .is_empty()
        );
    }

    #[test]
    fn trait_is_object_safe_and_threadable() {
        fn assert_send_sync<T: Service + Send + Sync>() {}
        assert_send_sync::<crate::anilist::AniListClient>();
        assert_send_sync::<crate::myanimelist::MalClient>();
    }
}
