//! AniList GraphQL response shapes and their mapping onto taiga-core
//! domain types.
//!
//! Field-by-field parity with Taiga v1's parser (`sync/anilist.cpp`,
//! `sync/anilist_util.cpp`) is kept where it matters:
//!
//! * `title` comes from `romaji` (v1 overwrites its `userPreferred`
//!   default with `romaji` in `ParseMediaTitleObject`),
//! * `averageScore` is 0..100 and is scaled to 0..10,
//! * `REPEATING` reads as `Watching` + `rewatching = true`,
//! * `studios.edges` splits into studios (`isMain`) and producers.

use std::collections::BTreeMap;

use serde::Deserialize;
use taiga_core::{AgeRating, Anime, LibraryEntry, MyStatus, SeriesStatus, SeriesType, ServiceId};

use crate::service::LibraryItem;

// ------------------------------------------------------------- raw shapes

#[derive(Debug, Deserialize)]
pub(super) struct GraphQlResponse<T> {
    // `Option` fields are optional in serde by default; no `#[serde(default)]`
    // here because it would add a spurious `T: Default` bound.
    pub data: Option<T>,
    pub errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GraphQlError {
    pub message: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Viewer {
    #[serde(default)]
    pub name: Option<String>,
}

// GraphQL wraps every query's payload in a `data` object keyed by the
// operation's root field; these wrappers unwrap it.

#[derive(Debug, Default, Deserialize)]
pub(super) struct ViewerData {
    #[serde(rename = "Viewer", default)]
    pub viewer: Option<Viewer>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CollectionData {
    #[serde(default)]
    pub media_list_collection: Option<MediaListCollection>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct MediaData {
    #[serde(rename = "Media", default)]
    pub media: Option<Media>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct PageData {
    #[serde(rename = "Page", default)]
    pub page: Option<Page>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Media {
    pub id: i64,
    #[serde(default)]
    pub id_mal: Option<i64>,
    #[serde(default)]
    pub title: Title,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub rating: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub start_date: Option<FuzzyDate>,
    #[serde(default)]
    pub end_date: Option<FuzzyDate>,
    #[serde(default)]
    pub episodes: Option<u32>,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub cover_image: Option<CoverImage>,
    #[serde(default)]
    pub genres: Option<Vec<String>>,
    #[serde(default)]
    pub synonyms: Option<Vec<String>>,
    #[serde(default)]
    pub average_score: Option<i32>,
    #[serde(default)]
    pub popularity: Option<u64>,
    #[serde(default)]
    pub studios: Option<StudioEdges>,
    #[serde(default)]
    pub next_airing_episode: Option<NextAiringEpisode>,
    #[serde(default)]
    pub trailer: Option<Trailer>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Title {
    #[serde(default)]
    pub romaji: Option<String>,
    #[serde(default)]
    pub english: Option<String>,
    #[serde(default)]
    pub native: Option<String>,
    #[serde(default)]
    pub user_preferred: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FuzzyDate {
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CoverImage {
    #[serde(default)]
    pub large: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StudioEdges {
    #[serde(default)]
    pub edges: Vec<StudioEdge>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StudioEdge {
    #[serde(default)]
    pub is_main: bool,
    #[serde(default)]
    pub node: Option<StudioNode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StudioNode {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NextAiringEpisode {
    #[serde(default)]
    pub airing_at: Option<i64>,
    #[serde(default)]
    pub episode: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Trailer {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MediaList {
    pub id: i64,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub progress: Option<u32>,
    #[serde(default)]
    pub repeat: Option<u32>,
    #[serde(default)]
    pub private: Option<bool>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub started_at: Option<FuzzyDate>,
    #[serde(default)]
    pub completed_at: Option<FuzzyDate>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub media: Option<Media>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MediaListCollection {
    #[serde(default)]
    pub lists: Vec<MediaListCollectionList>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MediaListCollectionList {
    #[serde(default)]
    pub entries: Vec<MediaList>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Page {
    #[serde(default)]
    pub media: Vec<Media>,
}

#[derive(Debug, Deserialize)]
pub(super) struct SaveMediaListEntryData {
    #[serde(rename = "SaveMediaListEntry", default)]
    pub save_media_list_entry: Option<MediaList>,
}

#[derive(Debug, Deserialize)]
pub(super) struct DeleteMediaListEntryData {
    #[serde(rename = "DeleteMediaListEntry", default)]
    pub delete_media_list_entry: Option<DeletedEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DeletedEntry {
    #[serde(default)]
    pub deleted: Option<bool>,
}

// ------------------------------------------------------------- mapping

/// Builds a [`LibraryItem`] from a `MediaList` node (metadata + entry).
pub(super) fn media_list_to_item(list: MediaList) -> Option<LibraryItem> {
    let media = list.media?;
    let anime = media_to_anime(media);

    let (status, rewatching) = status_from_anilist(list.status.as_deref().unwrap_or(""));
    let entry = LibraryEntry {
        service: ServiceId::AniList,
        anime_id: anime
            .id_on(ServiceId::AniList)
            .unwrap_or_default()
            .to_string(),
        library_id: list.id.to_string(),
        progress: list.progress.unwrap_or(0),
        date_start: list.started_at.and_then(fuzzy_to_date),
        date_end: list.completed_at.and_then(fuzzy_to_date),
        score: list.score.unwrap_or(0.0).round().clamp(0.0, 100.0) as u32,
        status,
        private: list.private.unwrap_or(false),
        rewatched_times: list.repeat.unwrap_or(0),
        rewatching,
        rewatching_ep: 0,
        notes: list.notes.unwrap_or_default(),
        last_updated: list.updated_at,
    };

    Some(LibraryItem { anime, entry })
}

/// Maps a `Media` node onto [`Anime`].
pub(super) fn media_to_anime(media: Media) -> Anime {
    let mut ids = BTreeMap::new();
    ids.insert(ServiceId::AniList, media.id.to_string());
    if let Some(mal_id) = media.id_mal {
        ids.insert(ServiceId::MyAnimeList, mal_id.to_string());
    }

    let title = media
        .title
        .romaji
        .clone()
        .or_else(|| media.title.user_preferred.clone())
        .unwrap_or_default();

    let (studios, producers) = media
        .studios
        .map(|edges| {
            let mut studios = Vec::new();
            let mut producers = Vec::new();
            for edge in edges.edges {
                let Some(name) = edge.node.and_then(|node| node.name) else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                if edge.is_main {
                    studios.push(name);
                } else {
                    producers.push(name);
                }
            }
            (studios, producers)
        })
        .unwrap_or_default();

    let next_airing = media.next_airing_episode;

    Anime {
        source: Some(ServiceId::AniList),
        ids,
        title,
        english_title: non_empty(media.title.english),
        japanese_title: non_empty(media.title.native),
        synonyms: media.synonyms.unwrap_or_default(),
        series_type: series_type_from(media.format.as_deref().unwrap_or("")),
        airing_status: series_status_from(media.status.as_deref().unwrap_or("")),
        age_rating: age_rating_from(media.rating.as_deref().unwrap_or("")),
        genres: media.genres.unwrap_or_default(),
        tags: Vec::new(),
        producers,
        studios,
        synopsis: media.description.unwrap_or_default(),
        date_start: media.start_date.and_then(fuzzy_to_date),
        date_end: media.end_date.and_then(fuzzy_to_date),
        episode_count: media.episodes.unwrap_or(0),
        episode_length: media.duration.unwrap_or(0),
        // AniList reports 0..100; taiga-core stores 0..10 (v1's
        // TranslateSeriesRatingFrom divides by 10).
        score: media.average_score.unwrap_or(0) as f64 / 10.0,
        popularity: media.popularity.unwrap_or(0).min(u32::MAX as u64) as u32,
        image_url: media
            .cover_image
            .and_then(|cover| cover.large)
            .unwrap_or_default(),
        trailer_id: match media.trailer {
            Some(trailer) if trailer.site.as_deref() == Some("youtube") => {
                trailer.id.unwrap_or_default()
            }
            _ => String::new(),
        },
        slug: String::new(),
        // v1: last aired = next airing episode number minus one.
        last_aired_episode: next_airing
            .as_ref()
            .and_then(|next| next.episode)
            .map(|episode| episode.saturating_sub(1))
            .unwrap_or(0),
        next_episode_time: next_airing.and_then(|next| next.airing_at),
        last_modified: media.updated_at,
    }
}

/// AniList `MediaListStatus` → (status, rewatching).
///
/// `REPEATING` is `Watching` with the rewatching flag, exactly like v1's
/// `ParseMediaListObject`.
pub(super) fn status_from_anilist(value: &str) -> (MyStatus, bool) {
    match value {
        "CURRENT" => (MyStatus::Watching, false),
        "COMPLETED" => (MyStatus::Completed, false),
        "PAUSED" => (MyStatus::OnHold, false),
        "DROPPED" => (MyStatus::Dropped, false),
        "PLANNING" => (MyStatus::PlanToWatch, false),
        "REPEATING" => (MyStatus::Watching, true),
        _ => (MyStatus::NotInList, false),
    }
}

/// (status, rewatching) → AniList `MediaListStatus`.
pub(super) fn status_to_anilist(status: MyStatus, rewatching: bool) -> &'static str {
    match status {
        MyStatus::Watching if rewatching => "REPEATING",
        MyStatus::Watching => "CURRENT",
        MyStatus::Completed => "COMPLETED",
        MyStatus::OnHold => "PAUSED",
        MyStatus::Dropped => "DROPPED",
        MyStatus::PlanToWatch => "PLANNING",
        MyStatus::NotInList => "PLANNING",
    }
}

/// AniList `format` → [`SeriesType`] (table from `anilist_util.cpp`).
pub(super) fn series_type_from(value: &str) -> SeriesType {
    match value {
        "TV" | "TV_SHORT" => SeriesType::Tv,
        "MOVIE" => SeriesType::Movie,
        "SPECIAL" => SeriesType::Special,
        "OVA" => SeriesType::Ova,
        "ONA" => SeriesType::Ona,
        "MUSIC" => SeriesType::Music,
        _ => SeriesType::Unknown,
    }
}

/// AniList `status` → [`SeriesStatus`] (table from `anilist_util.cpp`,
/// including `CANCELLED` → `NotYetAired`).
pub(super) fn series_status_from(value: &str) -> SeriesStatus {
    match value {
        "FINISHED" => SeriesStatus::FinishedAiring,
        "RELEASING" => SeriesStatus::Airing,
        "NOT_YET_RELEASED" | "CANCELLED" => SeriesStatus::NotYetAired,
        _ => SeriesStatus::Unknown,
    }
}

/// AniList `rating` → [`AgeRating`].
pub(super) fn age_rating_from(value: &str) -> AgeRating {
    match value {
        "G" => AgeRating::G,
        "PG" => AgeRating::Pg,
        "PG13" => AgeRating::Pg13,
        "R" => AgeRating::R17,
        "R18" => AgeRating::R18,
        _ => AgeRating::Unknown,
    }
}

/// `FuzzyDate` → `YYYY-MM-DD`, with v1's `00` placeholders for unknown
/// parts (`2011` → `2011-00-00`).
pub(super) fn fuzzy_to_date(date: FuzzyDate) -> Option<String> {
    let year = date.year?;
    Some(format!(
        "{year:04}-{:02}-{:02}",
        date.month.unwrap_or(0),
        date.day.unwrap_or(0)
    ))
}

/// `YYYY-MM-DD` (possibly partial) → `FuzzyDateInput` JSON, dropping
/// zero components the same way v1's `TranslateFuzzyDateTo` does.
pub(super) fn date_to_fuzzy_json(value: &str) -> Option<serde_json::Value> {
    let mut parts = value.split('-');
    let year: i32 = parts.next()?.trim().parse().ok()?;
    if year <= 0 {
        return None;
    }
    let mut json = serde_json::json!({ "year": year });
    if let Some(month) = parts.next().and_then(|m| m.trim().parse::<u32>().ok())
        && month > 0
    {
        json["month"] = serde_json::json!(month);
        if let Some(day) = parts.next().and_then(|d| d.trim().parse::<u32>().ok())
            && day > 0
        {
            json["day"] = serde_json::json!(day);
        }
    }
    Some(json)
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEDIA_JSON: &str = r#"{
        "id": 19,
        "idMal": 19,
        "title": {"romaji": "Monster", "english": "Monster", "native": "MONSTER", "userPreferred": "Monster"},
        "format": "TV",
        "status": "FINISHED",
        "rating": "R",
        "description": "Dr. Kenzo Tenma.",
        "startDate": {"year": 2004, "month": 4, "day": 7},
        "endDate": {"year": 2005, "month": 9, "day": 28},
        "episodes": 74,
        "duration": 24,
        "updatedAt": 1797094627,
        "coverImage": {"large": "https://example.org/cover.jpg"},
        "genres": ["Drama", "Horror"],
        "synonyms": ["?????"],
        "averageScore": 88,
        "popularity": 356033,
        "studios": {"edges": [
            {"isMain": true, "node": {"name": "MADHOUSE"}},
            {"isMain": false, "node": {"name": "VAP"}}
        ]},
        "nextAiringEpisode": null,
        "trailer": {"id": "abc", "site": "youtube"}
    }"#;

    #[test]
    fn parses_media_into_anime() {
        let media: Media = serde_json::from_str(MEDIA_JSON).unwrap();
        let anime = media_to_anime(media);

        assert_eq!(anime.source, Some(ServiceId::AniList));
        assert_eq!(anime.id_on(ServiceId::AniList), Some("19"));
        assert_eq!(anime.id_on(ServiceId::MyAnimeList), Some("19"));
        assert_eq!(anime.title, "Monster"); // v1 uses romaji
        assert_eq!(anime.english_title.as_deref(), Some("Monster"));
        assert_eq!(anime.japanese_title.as_deref(), Some("MONSTER"));
        assert_eq!(anime.series_type, SeriesType::Tv);
        assert_eq!(anime.airing_status, SeriesStatus::FinishedAiring);
        assert_eq!(anime.age_rating, AgeRating::R17);
        assert_eq!(anime.episode_count, 74);
        assert_eq!(anime.episode_length, 24);
        assert_eq!(anime.date_start.as_deref(), Some("2004-04-07"));
        assert!((anime.score - 8.8).abs() < f64::EPSILON);
        assert_eq!(anime.studios, vec!["MADHOUSE"]);
        assert_eq!(anime.producers, vec!["VAP"]);
        assert_eq!(anime.trailer_id, "abc");
        assert_eq!(anime.last_modified, Some(1797094627));
    }

    #[test]
    fn non_youtube_trailer_is_dropped() {
        let json = r#"{"id": 1, "title": {}, "trailer": {"id": "x", "site": "dailymotion"}}"#;
        let media: Media = serde_json::from_str(json).unwrap();
        assert_eq!(media_to_anime(media).trailer_id, "");
    }

    #[test]
    fn next_airing_sets_last_aired_and_time() {
        let json = r#"{"id": 1, "title": {}, "nextAiringEpisode": {"airingAt": 1700000000, "episode": 13}}"#;
        let media: Media = serde_json::from_str(json).unwrap();
        let anime = media_to_anime(media);
        assert_eq!(anime.last_aired_episode, 12);
        assert_eq!(anime.next_episode_time, Some(1700000000));
    }

    #[test]
    fn parses_media_list_entry() {
        let json = r#"{
            "id": 290036481,
            "status": "PLANNING",
            "score": 0,
            "progress": 0,
            "repeat": 0,
            "private": false,
            "notes": "",
            "startedAt": {"year": null, "month": null, "day": null},
            "completedAt": {"year": null, "month": null, "day": null},
            "updatedAt": 1722315820,
            "media": {"id": 19, "title": {"romaji": "Monster"}}
        }"#;
        let list: MediaList = serde_json::from_str(json).unwrap();
        let item = media_list_to_item(list).unwrap();

        assert_eq!(item.entry.anime_id, "19");
        assert_eq!(item.entry.library_id, "290036481");
        assert_eq!(item.entry.status, MyStatus::PlanToWatch);
        assert_eq!(item.entry.date_start, None);
        assert_eq!(item.entry.last_updated, Some(1722315820));
        assert_eq!(item.anime.title, "Monster");
    }

    #[test]
    fn repeating_reads_as_watching_and_rewatching() {
        let (status, rewatching) = status_from_anilist("REPEATING");
        assert_eq!(status, MyStatus::Watching);
        assert!(rewatching);
        // ...and writes back as REPEATING.
        assert_eq!(status_to_anilist(status, rewatching), "REPEATING");
    }

    #[test]
    fn status_roundtrip() {
        for status in [
            MyStatus::Watching,
            MyStatus::Completed,
            MyStatus::OnHold,
            MyStatus::Dropped,
            MyStatus::PlanToWatch,
        ] {
            let wire = status_to_anilist(status, false);
            assert_eq!(status_from_anilist(wire), (status, false));
        }
        assert_eq!(status_from_anilist("bogus"), (MyStatus::NotInList, false));
    }

    #[test]
    fn enum_tables_match_v1() {
        assert_eq!(series_type_from("TV_SHORT"), SeriesType::Tv);
        assert_eq!(series_type_from("ONA"), SeriesType::Ona);
        assert_eq!(series_type_from("manga"), SeriesType::Unknown);
        assert_eq!(series_status_from("CANCELLED"), SeriesStatus::NotYetAired);
        assert_eq!(series_status_from("HIATUS"), SeriesStatus::Unknown);
        assert_eq!(age_rating_from("PG13"), AgeRating::Pg13);
        assert_eq!(age_rating_from("R"), AgeRating::R17);
    }

    #[test]
    fn fuzzy_date_parsing() {
        let date: FuzzyDate =
            serde_json::from_str(r#"{"year": 2011, "month": null, "day": null}"#).unwrap();
        assert_eq!(fuzzy_to_date(date).as_deref(), Some("2011-00-00"));
        assert_eq!(fuzzy_to_date(FuzzyDate::default()), None);
    }

    #[test]
    fn date_to_fuzzy_json_drops_zero_parts() {
        assert_eq!(
            date_to_fuzzy_json("2011-00-00"),
            Some(serde_json::json!({"year": 2011}))
        );
        assert_eq!(
            date_to_fuzzy_json("2011-04-00"),
            Some(serde_json::json!({"year": 2011, "month": 4}))
        );
        assert_eq!(
            date_to_fuzzy_json("2011-04-07"),
            Some(serde_json::json!({"year": 2011, "month": 4, "day": 7}))
        );
        assert_eq!(date_to_fuzzy_json("0000-00-00"), None);
        assert_eq!(date_to_fuzzy_json("nonsense"), None);
    }
}
