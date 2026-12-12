use std::collections::BTreeMap;

use crate::{AgeRating, SeriesStatus, SeriesType, ServiceId};

/// Metadata about an anime series, cached from the online services.
///
/// Field semantics and integer encodings follow Taiga v1's `anime.xml`
/// (`<database><anime>` nodes) so the importer can map them directly.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Anime {
    /// Service this entry's data came from (v1 `<source>`).
    pub source: Option<ServiceId>,
    /// IDs of this anime on every service, keyed by service.
    ///
    /// The entry for the current service doubles as the primary key in
    /// Taiga v1; here the map is authoritative and lookups go through
    /// [`Anime::id_on`].
    pub ids: BTreeMap<ServiceId, String>,
    pub title: String,
    pub english_title: Option<String>,
    pub japanese_title: Option<String>,
    pub synonyms: Vec<String>,
    pub series_type: SeriesType,
    pub airing_status: SeriesStatus,
    pub age_rating: AgeRating,
    /// Genres/tags/producers/studios are stored as comma-separated lists in
    /// v1; they are split into vectors here.
    pub genres: Vec<String>,
    pub tags: Vec<String>,
    pub producers: Vec<String>,
    pub studios: Vec<String>,
    pub synopsis: String,
    /// `YYYY-MM-DD` (v1 uses `0000-00-00` for unset dates).
    pub date_start: Option<String>,
    pub date_end: Option<String>,
    pub episode_count: u32,
    /// Minutes per episode.
    pub episode_length: u32,
    /// Mean score reported by the source service (v1 stores 0..10).
    pub score: f64,
    pub popularity: u32,
    pub image_url: String,
    pub trailer_id: String,
    /// URL slug of the series on the source service (v1 `<slug>`).
    pub slug: String,
    pub last_aired_episode: u32,
    /// Unix timestamp of the next episode's air time, if known.
    pub next_episode_time: Option<i64>,
    /// Unix timestamp of the last modification of this cache entry.
    pub last_modified: Option<i64>,
}

impl Anime {
    /// The anime's ID on the given service, if known.
    pub fn id_on(&self, service: ServiceId) -> Option<&str> {
        self.ids.get(&service).map(String::as_str)
    }

    /// The ID on the service this entry was sourced from.
    pub fn canonical_id(&self) -> Option<&str> {
        self.source.and_then(|s| self.id_on(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Anime {
        let mut ids = BTreeMap::new();
        ids.insert(ServiceId::AniList, "19".into());
        ids.insert(ServiceId::MyAnimeList, "19".into());
        Anime {
            source: Some(ServiceId::AniList),
            ids,
            title: "MONSTER".into(),
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::FinishedAiring,
            episode_count: 74,
            episode_length: 24,
            score: 8.8,
            ..Default::default()
        }
    }

    #[test]
    fn id_lookup() {
        let anime = sample();
        assert_eq!(anime.id_on(ServiceId::AniList), Some("19"));
        assert_eq!(anime.canonical_id(), Some("19"));
        assert_eq!(anime.id_on(ServiceId::MyAnimeList), Some("19"));
    }

    #[test]
    fn no_ids_is_none() {
        let anime = Anime::default();
        assert_eq!(anime.canonical_id(), None);
    }
}
