//! Title scoring, ported from Taiga v1's `track/recognition_score.cpp`.
//!
//! Scoring happens in two stages: a cheap trigram pass narrows the library
//! down to plausible candidates (v1 only keeps similarities above
//! [`MIN_TRIGRAM_SCORE`]), and the survivors get the full weighted
//! average of Jaro-Winkler, the custom prefix/LCS heuristic, Levenshtein
//! similarity and the trigram coefficient, plus a small bonus for a
//! matching year or series type.
//!
//! Only a unique, near-perfect top score identifies an anime; anything
//! else is left for the caller to disambiguate.

use std::collections::BTreeMap;

use taiga_core::{Anime, Date};

use crate::distance::{
    Trigrams, compare_trigrams, custom_score, get_trigrams, jaro_winkler, levenshtein_similarity,
};
use crate::episode::Episode;
use crate::translate::translate_type;

/// Trigram similarities below this are not worth further work.
pub const MIN_TRIGRAM_SCORE: f64 = 0.1;

/// Final scores below this are dropped entirely.
pub const MIN_SCORE: f64 = 0.3;

/// At most this many results are kept (v1's `resize(20)`).
pub const MAX_SCORES: usize = 20;

/// Score at or above this counts as an exact match, provided the runner-up
/// is not tied with it.
pub const EXACT_SCORE: f64 = 1.0;

/// Precomputed per-anime title data (v1's `Engine::ScoreStore`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoreStore {
    /// Titles normalized with [`crate::NormalizeKind::ForTrigrams`].
    ///
    /// v1's `UpdateTitles` pushes `Normalize(kNormalizeForTrigrams)`, not
    /// the `Full` level that [`crate::normalize`] compares queries at.
    pub normal_titles: Vec<String>,
    /// Trigram multiset of each entry of `normal_titles`, same order.
    pub trigrams: Vec<Trigrams>,
}

impl ScoreStore {
    /// Adds a title and its trigrams (v1's `Engine::UpdateTitle`).
    pub fn push(&mut self, normalized_title: impl Into<String>) {
        let normalized_title = normalized_title.into();
        self.trigrams.push(get_trigrams(&normalized_title));
        self.normal_titles.push(normalized_title);
    }

    pub fn is_empty(&self) -> bool {
        self.normal_titles.is_empty()
    }
}

/// Stage one: compares `query` (already normalized for trigrams) against
/// the trigrams of every candidate, keeping the best similarity per id.
///
/// `candidates` selects which entries of `db` take part; pass `db.keys()`
/// to score the whole library, as v1 does when no id set is available.
pub fn collect_trigram_results<'a>(
    query: &str,
    db: &'a BTreeMap<String, ScoreStore>,
    candidates: impl IntoIterator<Item = &'a String>,
) -> BTreeMap<&'a str, f64> {
    let t1 = get_trigrams(query);
    let mut results = BTreeMap::new();

    for id in candidates {
        let Some(store) = db.get(id) else {
            continue;
        };
        let mut best = 0.0;
        for t2 in &store.trigrams {
            let result = compare_trigrams(&t1, t2);
            if result > best {
                best = result;
            }
        }
        if best > MIN_TRIGRAM_SCORE {
            results.insert(id.as_str(), best);
        }
    }

    results
}

/// Stage two: computes the weighted score for every trigram candidate and
/// returns `(id, score)` pairs sorted by descending score, capped at
/// [`MAX_SCORES`].
///
/// `bonus` is v1's `BonusScore`, injected so the scorer does not have to
/// know how to resolve an id back to an [`Anime`].
pub fn score_title<'a>(
    query: &str,
    db: &'a BTreeMap<String, ScoreStore>,
    trigram_results: &BTreeMap<&'a str, f64>,
    bonus: impl Fn(&str) -> f64,
) -> Vec<(&'a str, f64)> {
    let mut scores: Vec<(&str, f64)> = Vec::new();

    for (&id, &trigram_score) in trigram_results {
        let Some(store) = db.get(id) else {
            continue;
        };

        // The best value across every title of this anime.
        let mut jaro_winkler_score = 0.0_f64;
        let mut levenshtein_score = 0.0_f64;
        let mut custom = 0.0_f64;
        for title in &store.normal_titles {
            jaro_winkler_score = jaro_winkler_score.max(jaro_winkler(title, query));
            levenshtein_score = levenshtein_score.max(levenshtein_similarity(title, query));
            custom = custom.max(custom_score(title, query));
        }

        let score = (((1.0 * jaro_winkler_score)
            + (0.5 * custom.powf(0.66))
            + (0.3 * levenshtein_score.powf(0.8))
            + (0.2 * trigram_score.powf(0.8)))
            / 2.0)
            + bonus(id);

        if score >= MIN_SCORE {
            scores.push((id, score));
        }
    }

    // Stable, so equal scores keep their id order like v1's `std::map` walk.
    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scores.truncate(MAX_SCORES);
    scores
}

/// v1's decision at the end of `ScoreTitle`: the anime is identified only
/// when the best score is perfect and nobody else ties with it.
pub fn decide_winner<'a>(scores: &[(&'a str, f64)]) -> Option<&'a str> {
    let first = scores.first()?;
    let second = scores.get(1).map_or(0.0, |&(_, score)| score);
    if first.1 >= EXACT_SCORE && first.1 != second {
        return Some(first.0);
    }
    None
}

/// v1's `BonusScore`: a matching premiere year or series type nudges the
/// candidate up by a tenth each.
pub fn bonus_score(episode: &Episode, anime: &Anime) -> f64 {
    let mut score = 0.0;

    let anime_year = episode.anime_year();
    let start_year = anime
        .date_start
        .as_deref()
        .and_then(Date::parse)
        .map(|date| date.year);
    if anime_year != 0 && Some(anime_year) == start_year {
        score += 0.1;
    }

    let anime_type = translate_type(episode.anime_type());
    if anime_type != taiga_core::SeriesType::Unknown && anime_type == anime.series_type {
        score += 0.1;
    }

    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use taiga_core::{SeriesStatus, SeriesType};

    fn db_with(titles: &[(&str, &[&str])]) -> BTreeMap<String, ScoreStore> {
        titles
            .iter()
            .map(|(id, names)| {
                let mut store = ScoreStore::default();
                for name in *names {
                    store.push(*name);
                }
                ((*id).to_string(), store)
            })
            .collect()
    }

    #[test]
    fn store_keeps_titles_and_trigrams_in_sync() {
        let mut store = ScoreStore::default();
        store.push("steins gate");
        store.push("steins gate 0");
        assert_eq!(store.normal_titles.len(), 2);
        assert_eq!(store.trigrams.len(), 2);
        assert!(!store.is_empty());
        assert!(ScoreStore::default().is_empty());
    }

    #[test]
    fn trigram_stage_filters_weak_candidates() {
        let db = db_with(&[
            ("1", &["steins gate"]),
            ("2", &["toradora"]),
            ("3", &["abc"]),
        ]);
        let results = collect_trigram_results("steins gate", &db, db.keys());
        assert!(results.contains_key("1"));
        assert!(!results.contains_key("3"), "{results:?}");
        for &score in results.values() {
            assert!(score > MIN_TRIGRAM_SCORE);
        }
    }

    #[test]
    fn trigram_stage_honours_the_candidate_subset() {
        let db = db_with(&[("1", &["steins gate"]), ("2", &["steins gate"])]);
        let subset = [String::from("1")];
        let only_first = collect_trigram_results("steins gate", &db, subset.iter());
        assert_eq!(only_first.len(), 1);
        assert!(only_first.contains_key("1"));
    }

    #[test]
    fn exact_match_identifies_the_anime() {
        // v1 stores titles normalized at the `ForTrigrams` level, but this
        // test pushes the query itself so that an exact hit scores 1.0.
        let query = crate::normalize::normalize(
            "Steins;Gate",
            crate::normalize::NormalizeKind::Full,
            false,
        );
        let mut db = db_with(&[("2", &["toradora"])]);
        db.insert(String::from("1"), {
            let mut store = ScoreStore::default();
            store.push(query.clone());
            store
        });

        let trigrams = collect_trigram_results(&query, &db, db.keys());
        let scores = score_title(&query, &db, &trigrams, |_| 0.0);

        assert_eq!(decide_winner(&scores), Some("1"));
        assert!((scores[0].1 - 1.0).abs() < 1e-12, "{scores:?}");
        // Sorted descending and capped.
        assert!(scores.iter().all(|&(_, score)| score >= MIN_SCORE));
        assert!(scores.len() <= MAX_SCORES);
    }

    #[test]
    fn tied_top_scores_are_not_identified() {
        let db = db_with(&[("1", &["steins gate"]), ("2", &["steins gate"])]);
        let query = "steins gate";
        let trigrams = collect_trigram_results(query, &db, db.keys());
        let scores = score_title(query, &db, &trigrams, |_| 0.0);

        assert_eq!(scores.len(), 2);
        assert!((scores[0].1 - scores[1].1).abs() < 1e-12);
        assert_eq!(decide_winner(&scores), None);
    }

    #[test]
    fn mediocre_matches_are_rejected() {
        let db = db_with(&[("1", &["steins gate"]), ("2", &["toradora"])]);
        let query = "something completely different";
        let trigrams = collect_trigram_results(query, &db, db.keys());
        let scores = score_title(query, &db, &trigrams, |_| 0.0);
        assert!(scores.is_empty(), "{scores:?}");
        assert_eq!(decide_winner(&scores), None);
    }

    #[test]
    fn bonus_adds_tenths_for_year_and_type() {
        let mut anime = Anime {
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::Airing,
            date_start: Some("2009-04-05".into()),
            ..Default::default()
        };

        let mut episode = Episode::new();
        episode.set(anitomy_ng::ElementKind::Year, "2009");
        episode.set(anitomy_ng::ElementKind::Type, "tv");
        assert!((bonus_score(&episode, &anime) - 0.2).abs() < 1e-12);

        // Only the type matches.
        anime.date_start = Some("2010-04-05".into());
        assert!((bonus_score(&episode, &anime) - 0.1).abs() < 1e-12);

        // Nothing matches, and unknown values never count.
        episode.set(anitomy_ng::ElementKind::Year, "0");
        episode.set(anitomy_ng::ElementKind::Type, "oad");
        assert_eq!(bonus_score(&episode, &anime), 0.0);
    }

    #[test]
    fn bonus_is_zero_without_anime_year() {
        let anime = Anime::default();
        let mut episode = Episode::new();
        episode.set(anitomy_ng::ElementKind::Year, "2009");
        assert_eq!(bonus_score(&episode, &anime), 0.0);
    }
}
