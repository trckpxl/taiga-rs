use crate::{MyStatus, ServiceId};

/// The user's list entry for one anime on one service.
///
/// Mirrors the `<library><anime>` nodes of Taiga v1's `user/<account>/anime.xml`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LibraryEntry {
    /// Service the account belongs to.
    pub service: ServiceId,
    /// Anime ID on [`LibraryEntry::service`].
    pub anime_id: String,
    /// The service's own list-entry ID (v1 `<library_id>`).
    pub library_id: String,
    /// Episodes watched (v1 `<progress>`).
    pub progress: u32,
    /// `YYYY-MM-DD`; v1 uses `0000-00-00` for unset.
    pub date_start: Option<String>,
    pub date_end: Option<String>,
    /// Score in v1's 0..100 scale (services store 0..10 or 0..100).
    pub score: u32,
    pub status: MyStatus,
    pub private: bool,
    pub rewatched_times: u32,
    pub rewatching: bool,
    /// Episode number currently being rewatched.
    pub rewatching_ep: u32,
    pub notes: String,
    /// Unix timestamp of the last update reported by the service.
    pub last_updated: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_library_defaults() {
        // First entry of the real qbCassio@anilist/anime.xml.
        let entry = LibraryEntry {
            service: ServiceId::AniList,
            anime_id: "19".into(),
            library_id: "290036481".into(),
            progress: 0,
            date_start: None,
            date_end: None,
            score: 0,
            status: MyStatus::PlanToWatch,
            ..Default::default()
        };
        assert_eq!(entry.status.to_v1(), 5);
        assert_eq!(entry.date_start, None);
    }
}
