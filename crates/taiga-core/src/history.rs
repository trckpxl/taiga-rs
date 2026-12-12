use crate::{MyStatus, ServiceId};

/// One "watched episode" event, as stored in v1's `history.xml` `<items>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    /// Service the account belongs to.
    pub service: ServiceId,
    /// Anime ID on [`HistoryItem::service`].
    pub anime_id: String,
    pub episode: u32,
    /// `YYYY-MM-DD HH:MM:SS`, verbatim from v1.
    pub time: String,
}

/// A pending change waiting to be pushed to the service (v1's queue).
///
/// Optional fields mirror v1's `QueueItem`: only the fields relevant to the
/// queued mode are set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueItem {
    pub service: ServiceId,
    pub anime_id: String,
    pub mode: crate::QueueMode,
    /// `YYYY-MM-DD HH:MM:SS` creation time, verbatim from v1.
    pub time: String,
    pub episode: Option<u32>,
    pub score: Option<u32>,
    pub status: Option<MyStatus>,
    pub enable_rewatching: Option<bool>,
    pub rewatched_times: Option<u32>,
    pub notes: Option<String>,
    pub date_start: Option<String>,
    pub date_finish: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_item_fields() {
        let item = HistoryItem {
            service: ServiceId::AniList,
            anime_id: "156891".into(),
            episode: 12,
            time: "2024-03-29 23:21:10".into(),
        };
        assert_eq!(item.episode, 12);
        assert!(item.time.contains(':'));
    }

    #[test]
    fn queue_item_defaults_to_update() {
        let item = QueueItem {
            service: ServiceId::MyAnimeList,
            anime_id: "30".into(),
            mode: crate::QueueMode::default(),
            time: "2024-04-02 22:53:47".into(),
            episode: Some(26),
            score: None,
            status: Some(MyStatus::Completed),
            enable_rewatching: None,
            rewatched_times: None,
            notes: None,
            date_start: None,
            date_finish: None,
        };
        assert_eq!(item.mode, crate::QueueMode::Update);
        assert_eq!(item.episode, Some(26));
    }
}
