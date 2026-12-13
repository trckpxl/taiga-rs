//! Anime state helpers ported from Taiga v1's `media/anime_util.cpp`.
//!
//! Everything here is a pure function of [`Anime`] plus the current date
//! (and, where v1 reads per-user local state, explicit parameters), so the
//! recognition engine, the scanner and the UI can share one definition of
//! "is this airing", "how many episodes are there" and friends.

use crate::date::Date;
use crate::{Anime, SeriesStatus, SeriesType};

/// v1's `kMaxEpisodeCount`: episode counts at or above this are bogus.
pub const MAX_EPISODE_COUNT: u32 = 1900;

/// v1's `IsValidEpisodeCount`: a usable, non-zero, sane episode count.
pub fn is_valid_episode_count(number: u32) -> bool {
    number > 0 && number < MAX_EPISODE_COUNT
}

/// v1's free `GetAiringStatus`: derives the status from the cached value
/// and the airing dates (dates win over a stale "airing" flag, while a
/// cached "finished" is trusted outright).
pub fn airing_status(anime: &Anime, today: Date) -> SeriesStatus {
    // The service is trustworthy when it says something happened in the
    // past (but not the opposite, because the information might be stale).
    if anime.airing_status == SeriesStatus::FinishedAiring {
        return SeriesStatus::FinishedAiring;
    }

    let date_start = anime.date_start.as_deref().and_then(Date::parse);
    let date_end = anime.date_end.as_deref().and_then(Date::parse);

    // An anime with unknown dates has not aired yet.
    if date_start.is_none() && date_end.is_none() {
        return SeriesStatus::NotYetAired;
    }

    if date_end.is_some_and(|date| date < today) {
        return SeriesStatus::FinishedAiring;
    }
    if date_start.is_some_and(|date| date <= today) {
        return SeriesStatus::Airing;
    }

    SeriesStatus::NotYetAired
}

/// v1's `IsAiredYet`: true when the anime has started airing, based on
/// either the cached status or the dates.
pub fn is_aired_yet(anime: &Anime, today: Date) -> bool {
    matches!(
        anime.airing_status,
        SeriesStatus::FinishedAiring | SeriesStatus::Airing
    ) || matches!(
        airing_status(anime, today),
        SeriesStatus::FinishedAiring | SeriesStatus::Airing
    )
}

/// v1's two-argument `IsValidEpisodeNumber`.
pub fn is_valid_episode_number(number: i32, total: u32) -> bool {
    number >= 0 && (number as u32 <= total || !is_valid_episode_count(total))
}

/// v1's three-argument `IsValidEpisodeNumber` (also requires the episode to
/// be ahead of what the user has already watched).
pub fn is_valid_episode_number_watched(number: i32, total: u32, watched: u32) -> bool {
    let watched = watched as i32;
    is_valid_episode_number(number, total)
        && number >= watched
        && !(number == watched && total != 1)
}

/// v1's `EstimateLastAiredEpisodeNumber`: weekly extrapolation for TV
/// series whose episode count is unknown or not yet reached.
pub fn estimate_last_aired_episode(anime: &Anime, today: Date) -> u32 {
    // Can't estimate for other types of anime.
    if anime.series_type != SeriesType::Tv {
        return 0;
    }

    let Some(date_start) = anime.date_start.as_deref().and_then(Date::parse) else {
        return 0;
    };
    if date_start.year == 0 || date_start.month == 0 || date_start.day == 0 {
        return 0;
    }

    // Compensate for not knowing the airing hour by subtracting one day.
    let date_diff = today.days_since(date_start) - 1;
    if date_diff < 0 {
        return 0;
    }

    let episode_count = anime.episode_count;
    let number_of_weeks = (date_diff / 7) as u32;
    if !is_valid_episode_count(episode_count) || number_of_weeks < episode_count {
        // Not reliable for longer series.
        if number_of_weeks < 13 {
            return number_of_weeks + 1;
        }
    } else {
        return episode_count;
    }
    0
}

/// v1's `GetLastEpisodeNumber`: the highest episode we can reasonably
/// expect to exist, combining the user's progress, locally available
/// files, the service's "last aired" value and the weekly estimate.
///
/// `my_last_watched` and `available_episode_count` come from the user's
/// list entry and the scanner respectively (v1 reads them off the item).
pub fn last_episode_number(
    anime: &Anime,
    today: Date,
    my_last_watched: u32,
    available_episode_count: u32,
) -> u32 {
    if airing_status(anime, today) == SeriesStatus::FinishedAiring {
        return anime.episode_count;
    }

    let mut number = my_last_watched;
    if available_episode_count != anime.episode_count {
        number = number.max(available_episode_count);
    }
    number = number.max(anime.last_aired_episode);
    number = number.max(estimate_last_aired_episode(anime, today));
    number
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Anime {
        Anime {
            title: "Sample".into(),
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::Airing,
            date_start: Some("2024-01-07".into()),
            date_end: Some("2024-03-31".into()),
            episode_count: 12,
            last_aired_episode: 5,
            ..Default::default()
        }
    }

    #[test]
    fn airing_status_prefers_cached_finished() {
        let mut anime = sample();
        anime.airing_status = SeriesStatus::FinishedAiring;
        // Even with dates still claiming "airing".
        anime.date_end = Some("2099-01-01".into());
        assert_eq!(
            airing_status(&anime, Date::parse("2024-02-01").unwrap()),
            SeriesStatus::FinishedAiring
        );
    }

    #[test]
    fn airing_status_from_dates() {
        let anime = sample();
        assert_eq!(
            airing_status(&anime, Date::parse("2024-02-01").unwrap()),
            SeriesStatus::Airing
        );
        assert_eq!(
            airing_status(&anime, Date::parse("2025-01-01").unwrap()),
            SeriesStatus::FinishedAiring
        );
        assert_eq!(
            airing_status(&anime, Date::parse("2023-01-01").unwrap()),
            SeriesStatus::NotYetAired
        );
    }

    #[test]
    fn airing_status_without_dates_is_not_yet_aired() {
        let mut anime = sample();
        anime.airing_status = SeriesStatus::Airing;
        anime.date_start = None;
        anime.date_end = None;
        assert_eq!(
            airing_status(&anime, Date::parse("2024-02-01").unwrap()),
            SeriesStatus::NotYetAired
        );
    }

    #[test]
    fn aired_yet_checks_cache_first() {
        let mut anime = sample();
        anime.airing_status = SeriesStatus::NotYetAired;
        anime.date_start = Some("2099-01-01".into());
        anime.date_end = Some("2099-06-01".into());
        assert!(!is_aired_yet(&anime, Date::parse("2024-02-01").unwrap()));

        anime.airing_status = SeriesStatus::Airing;
        assert!(is_aired_yet(&anime, Date::parse("2024-02-01").unwrap()));
    }

    #[test]
    fn episode_count_and_number_validation() {
        assert!(is_valid_episode_count(12));
        assert!(!is_valid_episode_count(0));
        assert!(!is_valid_episode_count(1900));
        assert!(!is_valid_episode_count(5000));

        assert!(is_valid_episode_number(5, 12));
        assert!(is_valid_episode_number(0, 12)); // episode 0 exists
        assert!(!is_valid_episode_number(-1, 12));
        assert!(!is_valid_episode_number(13, 12));
        // Unknown totals accept anything non-negative.
        assert!(is_valid_episode_number(99, 0));

        assert!(is_valid_episode_number_watched(5, 12, 4));
        assert!(!is_valid_episode_number_watched(4, 12, 4));
        // Single-episode anime may re-report episode 1.
        assert!(is_valid_episode_number_watched(1, 1, 1));
    }

    #[test]
    fn estimate_only_applies_to_tv() {
        let mut anime = sample();
        anime.episode_count = 0;
        let today = Date::parse("2024-01-15").unwrap();
        // Week 1 after the premiere: 8 days - 1 = 7 -> 1 week -> episode 2.
        assert_eq!(estimate_last_aired_episode(&anime, today), 2);

        anime.series_type = SeriesType::Ova;
        assert_eq!(estimate_last_aired_episode(&anime, today), 0);
    }

    #[test]
    fn estimate_gives_up_after_thirteen_weeks() {
        let mut anime = sample();
        anime.episode_count = 0;
        let today = Date::parse("2024-06-01").unwrap(); // ~20 weeks later
        assert_eq!(estimate_last_aired_episode(&anime, today), 0);
    }

    #[test]
    fn estimate_returns_count_once_weeks_surpass_it() {
        let anime = sample();
        let today = Date::parse("2024-04-07").unwrap(); // 12 weeks after the premiere
        // 91 days - 1 = 90 -> 12 weeks == episode count, so the count wins.
        assert_eq!(estimate_last_aired_episode(&anime, today), 12);
    }

    #[test]
    fn last_episode_number_for_finished_series_is_the_count() {
        let mut anime = sample();
        anime.airing_status = SeriesStatus::FinishedAiring;
        let today = Date::parse("2024-02-01").unwrap();
        assert_eq!(last_episode_number(&anime, today, 3, 4), 12);
    }

    #[test]
    fn last_episode_number_combines_sources() {
        let anime = sample();
        let today = Date::parse("2024-02-01").unwrap();
        // last_aired_episode (5) beats the early estimate and no progress.
        assert_eq!(last_episode_number(&anime, today, 0, 0), 5);
        // User progress can be ahead of the service.
        assert_eq!(last_episode_number(&anime, today, 8, 0), 8);
        // Locally available files count too, unless they match the total.
        assert_eq!(last_episode_number(&anime, today, 0, 7), 7);
        assert_eq!(last_episode_number(&anime, today, 0, 12), 5);
    }
}
