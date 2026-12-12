//! MyAnimeList REST response shapes and their mapping onto taiga-core
//! domain types.
//!
//! Parity with Taiga v1's parser (`sync/myanimelist.cpp`,
//! `sync/myanimelist_util.cpp`), including its score scaling
//! (`TranslateMyRatingFrom`/`To`: 0..10 ↔ 0..100 by ×10) and its date
//! padding (`2011` → `2011-00-00`).

use serde::Deserialize;
use taiga_core::{AgeRating, Anime, LibraryEntry, MyStatus, SeriesStatus, SeriesType, ServiceId};

use crate::service::LibraryItem;

// ------------------------------------------------------------- raw shapes

#[derive(Debug, Default, Deserialize)]
pub(super) struct AnimeNode {
    pub id: i64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub main_picture: Option<MainPicture>,
    #[serde(default)]
    pub alternative_titles: Option<AlternativeTitles>,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
    #[serde(default)]
    pub mean: Option<f64>,
    #[serde(default)]
    pub popularity: Option<u64>,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub num_episodes: Option<u32>,
    /// Seconds per episode (v1 divides by 60).
    #[serde(default)]
    pub average_episode_duration: Option<u32>,
    #[serde(default)]
    pub rating: Option<String>,
    #[serde(default)]
    pub synopsis: Option<String>,
    #[serde(default)]
    pub genres: Option<Vec<Name>>,
    #[serde(default)]
    pub studios: Option<Vec<Name>>,
}

#[derive(Debug, Deserialize)]
pub(super) struct MainPicture {
    #[serde(default)]
    pub medium: Option<String>,
    #[serde(default)]
    pub large: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct AlternativeTitles {
    #[serde(default)]
    pub synonyms: Option<Vec<String>>,
    #[serde(default)]
    pub en: Option<String>,
    #[serde(default)]
    pub ja: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Name {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ListStatus {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub score: Option<u32>,
    #[serde(default)]
    pub num_watched_episodes: Option<u32>,
    #[serde(default)]
    pub is_rewatching: Option<bool>,
    #[serde(default)]
    pub num_times_rewatched: Option<u32>,
    #[serde(default)]
    pub comments: Option<String>,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub finish_date: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Paging {
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct AnimeListResponse {
    #[serde(default)]
    pub data: Vec<AnimeListObject>,
    #[serde(default)]
    pub paging: Paging,
}

#[derive(Debug, Deserialize)]
pub(super) struct AnimeListObject {
    pub node: AnimeNode,
    #[serde(rename = "list_status", default)]
    pub list_status: Option<ListStatus>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct SearchResponse {
    #[serde(default)]
    pub data: Vec<AnimeListObject>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ListStatusResponse {
    #[serde(rename = "list_status", default)]
    pub list_status: Option<ListStatus>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct UserResponse {
    #[serde(default)]
    pub name: Option<String>,
}

// ------------------------------------------------------------- mapping

/// Builds a [`LibraryItem`] from a list object (`node` + `list_status`).
pub(super) fn list_object_to_item(object: AnimeListObject) -> Option<LibraryItem> {
    let status = object.list_status?;
    let anime = node_to_anime(object.node);
    let anime_id = anime.id_on(ServiceId::MyAnimeList)?.to_string();
    let entry = list_status_to_entry(&status, &anime_id);
    Some(LibraryItem { anime, entry })
}

/// Maps an anime node onto [`Anime`].
pub(super) fn node_to_anime(node: AnimeNode) -> Anime {
    let mut ids = std::collections::BTreeMap::new();
    ids.insert(ServiceId::MyAnimeList, node.id.to_string());

    let (genres, studios) = split_names(node.genres, node.studios);

    Anime {
        source: Some(ServiceId::MyAnimeList),
        ids,
        title: node.title.unwrap_or_default(),
        english_title: node
            .alternative_titles
            .as_ref()
            .and_then(|titles| titles.en.clone())
            .filter(|title| !title.is_empty()),
        japanese_title: node
            .alternative_titles
            .as_ref()
            .and_then(|titles| titles.ja.clone())
            .filter(|title| !title.is_empty()),
        synonyms: node
            .alternative_titles
            .and_then(|titles| titles.synonyms)
            .unwrap_or_default(),
        series_type: series_type_from(node.media_type.as_deref().unwrap_or("")),
        airing_status: series_status_from(node.status.as_deref().unwrap_or("")),
        age_rating: age_rating_from(node.rating.as_deref().unwrap_or("")),
        genres,
        tags: Vec::new(),
        producers: Vec::new(),
        studios,
        synopsis: node.synopsis.unwrap_or_default(),
        date_start: node.start_date.and_then(normalize_date),
        date_end: node.end_date.and_then(normalize_date),
        episode_count: node.num_episodes.unwrap_or(0),
        // MAL reports seconds; taiga-core stores minutes.
        episode_length: node.average_episode_duration.unwrap_or(0) / 60,
        score: node.mean.unwrap_or(0.0),
        popularity: node.popularity.unwrap_or(0).min(u32::MAX as u64) as u32,
        image_url: node
            .main_picture
            .and_then(|picture| picture.large.or(picture.medium))
            .unwrap_or_default(),
        trailer_id: String::new(),
        slug: String::new(),
        last_aired_episode: 0,
        next_episode_time: None,
        // MAL's anime node carries no `updated_at`; the cache timestamp is
        // recorded by the storage layer instead.
        last_modified: None,
    }
}

/// Maps `list_status` onto a [`LibraryEntry`].
pub(super) fn list_status_to_entry(status: &ListStatus, anime_id: &str) -> LibraryEntry {
    LibraryEntry {
        service: ServiceId::MyAnimeList,
        anime_id: anime_id.to_string(),
        // MAL list entries have no service-side entry ID.
        library_id: String::new(),
        progress: status.num_watched_episodes.unwrap_or(0),
        date_start: status.start_date.clone().and_then(normalize_date),
        date_end: status.finish_date.clone().and_then(normalize_date),
        // MAL reports 0..10; taiga-core stores 0..100 (v1's
        // TranslateMyRatingFrom multiplies by 10).
        score: status.score.unwrap_or(0) * 10,
        status: my_status_from_mal(status.status.as_deref().unwrap_or("")),
        private: false,
        rewatched_times: status.num_times_rewatched.unwrap_or(0),
        rewatching: status.is_rewatching.unwrap_or(false),
        rewatching_ep: 0,
        notes: status.comments.clone().unwrap_or_default(),
        last_updated: status.updated_at.as_deref().and_then(rfc3339_to_unix),
    }
}

/// MAL `list_status.status` → [`MyStatus`] (table from
/// `myanimelist_util.cpp`).
pub(super) fn my_status_from_mal(value: &str) -> MyStatus {
    match value {
        "watching" => MyStatus::Watching,
        "completed" => MyStatus::Completed,
        "on_hold" => MyStatus::OnHold,
        "dropped" => MyStatus::Dropped,
        "plan_to_watch" => MyStatus::PlanToWatch,
        _ => MyStatus::NotInList,
    }
}

/// [`MyStatus`] → MAL `list_status.status`.
pub(super) fn my_status_to_mal(status: MyStatus) -> Option<&'static str> {
    match status {
        MyStatus::Watching => Some("watching"),
        MyStatus::Completed => Some("completed"),
        MyStatus::OnHold => Some("on_hold"),
        MyStatus::Dropped => Some("dropped"),
        MyStatus::PlanToWatch => Some("plan_to_watch"),
        MyStatus::NotInList => None,
    }
}

/// taiga-core 0..100 score → MAL 0..10 (v1's `TranslateMyRatingTo`).
pub(super) fn score_to_mal(score: u32) -> u32 {
    (score.min(100) * 10) / 100
}

/// MAL `media_type` → [`SeriesType`].
pub(super) fn series_type_from(value: &str) -> SeriesType {
    match value {
        "tv" => SeriesType::Tv,
        "movie" => SeriesType::Movie,
        "ova" => SeriesType::Ova,
        "special" | "tv_special" => SeriesType::Special,
        "ona" => SeriesType::Ona,
        "music" => SeriesType::Music,
        _ => SeriesType::Unknown,
    }
}

/// MAL `status` (airing) → [`SeriesStatus`] (table from
/// `myanimelist_util.cpp`).
pub(super) fn series_status_from(value: &str) -> SeriesStatus {
    match value {
        "currently_airing" => SeriesStatus::Airing,
        "finished_airing" => SeriesStatus::FinishedAiring,
        "not_yet_aired" => SeriesStatus::NotYetAired,
        _ => SeriesStatus::Unknown,
    }
}

/// MAL `rating` (age) → [`AgeRating`] (table from `myanimelist_util.cpp`,
/// including v1's `r+` → `R17` and `rx` → `R18`).
pub(super) fn age_rating_from(value: &str) -> AgeRating {
    match value {
        "g" => AgeRating::G,
        "pg" => AgeRating::Pg,
        "pg_13" => AgeRating::Pg13,
        "r" | "r+" => AgeRating::R17,
        "rx" => AgeRating::R18,
        _ => AgeRating::Unknown,
    }
}

/// Pads MAL's partial dates the way v1's `TranslateDateFrom` does:
/// `2011` → `2011-00-00`, `2011-04` → `2011-04-00`.
pub(super) fn normalize_date(value: String) -> Option<String> {
    match value.len() {
        0 => None,
        4 => Some(format!("{value}-00-00")),
        7 => Some(format!("{value}-00")),
        _ => Some(value),
    }
}

/// Inverse of [`normalize_date`] for outgoing updates: strips v1-style
/// zero parts (`2011-00-00` → `2011`) and rejects unset dates.
pub(super) fn trim_zero_date(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.is_empty() || value.starts_with("0000") {
        return None;
    }
    Some(value.trim_end_matches("-00"))
}

/// Parses MAL's RFC3339 timestamps (`2024-04-02T22:53:47+00:00`) into a
/// Unix timestamp without pulling in a date-time crate.
pub(super) fn rfc3339_to_unix(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let year: i64 = value.get(0..4)?.parse().ok()?;
    let month: i64 = value.get(5..7)?.parse().ok()?;
    let day: i64 = value.get(8..10)?.parse().ok()?;
    let hour: i64 = value.get(11..13)?.parse().ok()?;
    let minute: i64 = value.get(14..16)?.parse().ok()?;
    let second: i64 = value.get(17..19)?.parse().ok()?;

    let mut offset = 0;
    if bytes.len() >= 20 {
        match bytes[19] {
            b'Z' | b'z' => {}
            b'+' | b'-' => {
                if bytes.len() < 25 {
                    return None;
                }
                let sign = if bytes[19] == b'-' { -1 } else { 1 };
                let hours: i64 = value.get(20..22)?.parse().ok()?;
                let minutes: i64 = value.get(23..25)?.parse().ok()?;
                offset = sign * (hours * 3600 + minutes * 60);
            }
            _ => return None,
        }
    }

    Some(days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second - offset)
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn split_names(
    genres: Option<Vec<Name>>,
    studios: Option<Vec<Name>>,
) -> (Vec<String>, Vec<String>) {
    let collect = |names: Option<Vec<Name>>| -> Vec<String> {
        names
            .unwrap_or_default()
            .into_iter()
            .filter_map(|name| name.name)
            .filter(|name| !name.is_empty())
            .collect()
    };
    (collect(genres), collect(studios))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anime_node() {
        let json = r#"{
            "id": 30,
            "title": "Steins;Gate",
            "main_picture": {"medium": "m.jpg", "large": "l.jpg"},
            "alternative_titles": {"synonyms": ["シュタインズ・ゲート"], "en": "Steins;Gate", "ja": "シュタインズ・ゲート"},
            "start_date": "2011-04-06",
            "end_date": "2011-09-14",
            "mean": 9.0,
            "popularity": 123456,
            "media_type": "tv",
            "status": "finished_airing",
            "num_episodes": 24,
            "average_episode_duration": 1440,
            "rating": "pg_13",
            "synopsis": "A group of friends.",
            "genres": [{"name": "Sci-Fi"}, {"name": "Thriller"}],
            "studios": [{"name": "WHITE FOX"}]
        }"#;
        let node: AnimeNode = serde_json::from_str(json).unwrap();
        let anime = node_to_anime(node);

        assert_eq!(anime.source, Some(ServiceId::MyAnimeList));
        assert_eq!(anime.id_on(ServiceId::MyAnimeList), Some("30"));
        assert_eq!(anime.title, "Steins;Gate");
        assert_eq!(anime.english_title.as_deref(), Some("Steins;Gate"));
        assert_eq!(
            anime.japanese_title.as_deref(),
            Some("シュタインズ・ゲート")
        );
        assert_eq!(anime.synonyms, vec!["シュタインズ・ゲート"]);
        assert_eq!(anime.series_type, SeriesType::Tv);
        assert_eq!(anime.airing_status, SeriesStatus::FinishedAiring);
        assert_eq!(anime.age_rating, AgeRating::Pg13);
        assert_eq!(anime.episode_count, 24);
        assert_eq!(anime.episode_length, 24); // 1440 s → 24 min
        assert_eq!(anime.studios, vec!["WHITE FOX"]);
        assert!((anime.score - 9.0).abs() < f64::EPSILON);
        assert_eq!(anime.image_url, "l.jpg");
        assert_eq!(anime.date_start.as_deref(), Some("2011-04-06"));
    }

    #[test]
    fn parses_list_status() {
        let json = r#"{
            "node": {"id": 30, "title": "Steins;Gate"},
            "list_status": {
                "status": "completed",
                "score": 10,
                "num_watched_episodes": 26,
                "is_rewatching": false,
                "num_times_rewatched": 6,
                "comments": "rewatched 6 times",
                "start_date": "2020-03-13",
                "finish_date": "2020-04-02",
                "updated_at": "2024-07-31T15:43:41+00:00"
            }
        }"#;
        let object: AnimeListObject = serde_json::from_str(json).unwrap();
        let item = list_object_to_item(object).unwrap();

        assert_eq!(item.entry.anime_id, "30");
        assert_eq!(item.entry.status, MyStatus::Completed);
        assert_eq!(item.entry.score, 100); // 10 → 100
        assert_eq!(item.entry.progress, 26);
        assert_eq!(item.entry.rewatched_times, 6);
        assert_eq!(item.entry.notes, "rewatched 6 times");
        assert_eq!(item.entry.date_end.as_deref(), Some("2020-04-02"));
        assert_eq!(item.entry.last_updated, Some(1722440621));
        assert_eq!(item.anime.title, "Steins;Gate");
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
            let wire = my_status_to_mal(status).unwrap();
            assert_eq!(my_status_from_mal(wire), status);
        }
        assert_eq!(my_status_to_mal(MyStatus::NotInList), None);
        assert_eq!(my_status_from_mal(""), MyStatus::NotInList);
    }

    #[test]
    fn score_scaling_matches_v1() {
        assert_eq!(score_to_mal(0), 0);
        assert_eq!(score_to_mal(95), 9);
        assert_eq!(score_to_mal(100), 10);
        // Inverse: MAL 0..10 → taiga 0..100.
        assert_eq!(9 * 10, 90);
    }

    #[test]
    fn enum_tables_match_v1() {
        assert_eq!(series_type_from("tv"), SeriesType::Tv);
        assert_eq!(series_type_from("tv_special"), SeriesType::Special);
        assert_eq!(series_type_from("other"), SeriesType::Unknown);
        assert_eq!(series_status_from("currently_airing"), SeriesStatus::Airing);
        assert_eq!(age_rating_from("r+"), AgeRating::R17);
        assert_eq!(age_rating_from("rx"), AgeRating::R18);
    }

    #[test]
    fn partial_dates_are_padded_and_trimmed() {
        assert_eq!(
            normalize_date("2011".to_string()).as_deref(),
            Some("2011-00-00")
        );
        assert_eq!(
            normalize_date("2011-04".to_string()).as_deref(),
            Some("2011-04-00")
        );
        assert_eq!(normalize_date(String::new()), None);

        assert_eq!(trim_zero_date("2011-00-00"), Some("2011"));
        assert_eq!(trim_zero_date("2011-04-00"), Some("2011-04"));
        assert_eq!(trim_zero_date("2011-04-07"), Some("2011-04-07"));
        assert_eq!(trim_zero_date("0000-00-00"), None);
        assert_eq!(trim_zero_date(""), None);
    }

    #[test]
    fn rfc3339_parsing() {
        assert_eq!(
            rfc3339_to_unix("2024-01-01T00:00:00+00:00"),
            Some(1704067200)
        );
        assert_eq!(
            rfc3339_to_unix("2024-04-02T22:53:47+00:00"),
            Some(1712098427)
        );
        assert_eq!(rfc3339_to_unix("2024-01-01T00:00:00Z"), Some(1704067200));
        // One hour ahead of UTC → one hour less.
        assert_eq!(
            rfc3339_to_unix("2024-01-01T01:00:00+01:00"),
            Some(1704067200)
        );
        assert_eq!(rfc3339_to_unix("not a date"), None);
        assert_eq!(rfc3339_to_unix("2024-01-01"), None);
    }
}
