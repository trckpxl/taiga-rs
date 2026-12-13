//! The recognition engine, ported from Taiga v1's `track/recognition.cpp`.
//!
//! [`Engine`] owns everything the identification pass needs: the anime
//! database keyed by service id, the three title indexes (user, main and
//! alternative, each in two normalization levels), the precomputed
//! scoring data, the relations table and the small bits of runtime state
//! the scanner fills in.
//!
//! v1 keeps these in a global `Engine Meow` object initialized once; here
//! the engine is built from the caller's anime list with [`Engine::new`]
//! and refreshed with [`Engine::update_titles`].

use std::collections::{BTreeMap, BTreeSet};

use anitomy_ng::ElementKind;
use taiga_core::{
    Anime, Date, SeriesStatus, ServiceId, airing_status, is_valid_episode_count,
    last_episode_number,
};

use crate::episode::Episode;
use crate::normalize::{NormalizeKind, normalize};
use crate::parse::get_title_from_path;
use crate::relations::Relations;
use crate::score::{ScoreStore, bonus_score, collect_trigram_results, decide_winner, score_title};
use crate::validate::{MatchOptions, Validator};

/// Which of the three title containers a title belongs to (v1's
/// `Titles::{user,main,alternative}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    /// Synonyms the user added by hand.
    User,
    /// The canonical title plus its English and Japanese variants.
    Main,
    /// Service synonyms and the year-qualified title.
    Alternative,
}

/// A normalized title to the set of anime that carry it.
type TitleContainer = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Clone, Default)]
struct Titles {
    user: TitleContainer,
    main: TitleContainer,
    alternative: TitleContainer,
}

impl Titles {
    fn get_mut(&mut self, container: Container) -> &mut TitleContainer {
        match container {
            Container::User => &mut self.user,
            Container::Main => &mut self.main,
            Container::Alternative => &mut self.alternative,
        }
    }

    fn get(&self, container: Container) -> &TitleContainer {
        match container {
            Container::User => &self.user,
            Container::Main => &self.main,
            Container::Alternative => &self.alternative,
        }
    }

    fn retain_ids(&mut self, anime_id: &str) {
        for container in [&mut self.user, &mut self.main, &mut self.alternative] {
            container.retain(|_, ids| {
                ids.remove(anime_id);
                !ids.is_empty()
            });
        }
    }
}

/// Recognition engine (v1's `track::recognition::Engine`).
#[derive(Debug, Clone)]
pub struct Engine {
    service: ServiceId,
    /// Anime keyed by their id on `service`.
    anime: BTreeMap<String, Anime>,
    /// Titles normalized for exact lookup.
    titles: Titles,
    /// Titles normalized with [`NormalizeKind::Full`], the fallback index.
    normal_titles: Titles,
    /// Per-anime normalized titles and trigrams for scoring.
    db: BTreeMap<String, ScoreStore>,
    /// Results of the last [`Engine::identify`] or [`Engine::search`] call,
    /// best score first (v1's `Engine::scores_`).
    scores: Vec<(String, f64)>,
    relations: Relations,
    /// `recognition/general/lookup_parent_directories` (default `true`).
    lookup_parent_directories: bool,
    /// Library roots, stripped before walking a file's directory tree.
    library_folders: Vec<String>,
    /// Folder each anime was last seen in, filled by the scanner.
    folders: BTreeMap<String, String>,
    /// Episodes known to be on disk and the file they live in, filled by
    /// the scanner.
    availability: BTreeMap<String, BTreeMap<i32, String>>,
    /// Last episode the user has watched, filled by the list sync.
    watched: BTreeMap<String, u32>,
}

impl Engine {
    /// Builds the engine and indexes every anime that has an id on
    /// `service`; entries without one are ignored.
    pub fn new(service: ServiceId, anime: &[Anime]) -> Self {
        let mut engine = Self {
            service,
            anime: BTreeMap::new(),
            titles: Titles::default(),
            normal_titles: Titles::default(),
            db: BTreeMap::new(),
            scores: Vec::new(),
            relations: Relations::new(service),
            lookup_parent_directories: true,
            library_folders: Vec::new(),
            folders: BTreeMap::new(),
            availability: BTreeMap::new(),
            watched: BTreeMap::new(),
        };

        for item in anime {
            if let Some(id) = item.id_on(service) {
                engine.anime.insert(id.to_string(), item.clone());
            }
        }

        for id in engine.anime.keys().cloned().collect::<Vec<_>>() {
            if let Some(item) = engine.anime.get(&id).cloned() {
                engine.update_titles(&id, &item);
            }
        }

        engine
    }

    pub fn service(&self) -> ServiceId {
        self.service
    }

    /// The anime known to the engine, keyed by service id.
    pub fn anime(&self) -> &BTreeMap<String, Anime> {
        &self.anime
    }

    /// Results of the most recent scoring pass, best first.
    pub fn scores(&self) -> &[(String, f64)] {
        &self.scores
    }

    pub fn set_lookup_parent_directories(&mut self, enabled: bool) {
        self.lookup_parent_directories = enabled;
    }

    pub fn set_library_folders(&mut self, folders: Vec<String>) {
        self.library_folders = folders;
    }

    /// Library roots, stripped before walking a file's directory tree.
    pub fn library_folders(&self) -> &[String] {
        &self.library_folders
    }

    /// Loads the relations document (v1's `Engine::ReadRelations`).
    pub fn load_relations(&mut self, document: &str) -> bool {
        self.relations.load(document)
    }

    pub fn relations(&self) -> &Relations {
        &self.relations
    }

    /////////////////////////////////////////////////////////////////////
    // Runtime state

    pub fn set_folder(&mut self, anime_id: &str, folder: impl Into<String>) {
        self.folders.insert(anime_id.to_owned(), folder.into());
    }

    pub fn folder(&self, anime_id: &str) -> Option<&str> {
        self.folders.get(anime_id).map(String::as_str)
    }

    /// v1's `anime::ValidateFolder`: a folder that no longer exists is
    /// dropped, along with every episode recorded inside it.
    ///
    /// Returns whether the folder is still usable.
    pub fn validate_folder(&mut self, anime_id: &str) -> bool {
        let Some(folder) = self
            .folders
            .get(anime_id)
            .filter(|f| !f.is_empty())
            .cloned()
        else {
            return false;
        };
        if std::path::Path::new(&folder).is_dir() {
            return true;
        }
        self.folders.remove(anime_id);
        self.availability.remove(anime_id);
        false
    }

    /// Records `episode` as available on disk in `path` (v1's
    /// `Item::SetEpisodeAvailability`).
    pub fn set_episode_available(&mut self, anime_id: &str, episode: i32, path: impl Into<String>) {
        self.availability
            .entry(anime_id.to_owned())
            .or_default()
            .insert(episode, path.into());
    }

    /// Number of distinct episodes recorded as available.
    pub fn available_episode_count(&self, anime_id: &str) -> u32 {
        self.availability
            .get(anime_id)
            .map_or(0, |episodes| episodes.len() as u32)
    }

    pub fn is_episode_available(&self, anime_id: &str, episode: i32) -> bool {
        self.availability
            .get(anime_id)
            .is_some_and(|episodes| episodes.contains_key(&episode))
    }

    /// The file an available episode was found in.
    pub fn episode_path(&self, anime_id: &str, episode: i32) -> Option<&str> {
        self.availability
            .get(anime_id)?
            .get(&episode)
            .map(String::as_str)
    }

    /// v1's `anime::IsAllEpisodesAvailable`: the recorded episodes have to
    /// be a dense run starting at episode 1, and the series has to have a
    /// usable episode count.
    ///
    /// Divergence: v1 sizes that run by the highest episode number it has
    /// ever recorded, which never shrinks; this counts what is recorded
    /// now. The two agree as long as availability is filled in order,
    /// which is what the scanner does.
    pub fn all_episodes_available(&self, anime_id: &str) -> bool {
        let Some(anime) = self.anime.get(anime_id) else {
            return false;
        };
        if !is_valid_episode_count(anime.episode_count) {
            return false;
        }
        let Some(episodes) = self.availability.get(anime_id) else {
            return false;
        };
        let count = episodes.len() as i32;
        count > 0 && (1..=count).all(|episode| episodes.contains_key(&episode))
    }

    /// Forgets every recorded episode of one anime.
    pub fn clear_available(&mut self, anime_id: &str) {
        self.availability.remove(anime_id);
    }

    pub fn set_watched(&mut self, anime_id: &str, episode: u32) {
        self.watched.insert(anime_id.to_owned(), episode);
    }

    /// Last episode the user has watched (v1's `my_last_watched`).
    pub fn watched_episode(&self, anime_id: &str) -> u32 {
        self.watched.get(anime_id).copied().unwrap_or_default()
    }

    /////////////////////////////////////////////////////////////////////
    // Title index

    /// Re-indexes one anime (v1's `Engine::UpdateTitles`).
    pub fn update_titles(&mut self, anime_id: &str, anime: &Anime) {
        self.clear_titles(anime_id);

        self.add_title(anime_id, &anime.title, Container::Main);
        if let Some(title) = &anime.english_title {
            self.add_title(anime_id, title, Container::Main);
        }
        if let Some(title) = &anime.japanese_title {
            self.add_title(anime_id, title, Container::Main);
        }

        // Anime that share a title are told apart by their premiere year.
        if let Some(date) = anime.date_start.as_deref().and_then(Date::parse) {
            let year = date.year.to_string();
            if !anime.title.contains(&year) {
                let title = format!("{} ({year})", anime.title);
                self.add_title(anime_id, &title, Container::Alternative);
            }
        }

        for synonym in &anime.synonyms {
            self.add_title(anime_id, synonym, Container::Alternative);
        }
    }

    /// Replaces the user's synonyms for one anime (v1 has no separate
    /// store for these: they arrive as part of the item).
    pub fn set_user_synonyms(&mut self, anime_id: &str, user_titles: &[String]) {
        let Some(anime) = self.anime.get(anime_id).cloned() else {
            return;
        };
        self.update_titles(anime_id, &anime);
        for title in user_titles {
            self.add_title(anime_id, title, Container::User);
        }
    }

    fn clear_titles(&mut self, anime_id: &str) {
        self.db.remove(anime_id);
        self.titles.retain_ids(anime_id);
        self.normal_titles.retain_ids(anime_id);
    }

    /// v1's `update_title` lambda: one title contributes its trigram form
    /// to the score store, its lookup form to the exact index and its full
    /// form to the fallback index.
    fn add_title(&mut self, anime_id: &str, title: &str, container: Container) {
        if title.is_empty() {
            return;
        }

        let normalized = normalize(title, NormalizeKind::ForTrigrams, false);
        self.db
            .entry(anime_id.to_owned())
            .or_default()
            .push(normalized.as_str());

        let lookup = normalize(&normalized, NormalizeKind::ForLookup, true);
        self.titles
            .get_mut(container)
            .entry(lookup.clone())
            .or_default()
            .insert(anime_id.to_owned());

        let full = normalize(&lookup, NormalizeKind::Full, true);
        self.normal_titles
            .get_mut(container)
            .entry(full)
            .or_default()
            .insert(anime_id.to_owned());
    }

    /// v1's `Engine::LookUpTitle`: exact lookup first at the
    /// [`NormalizeKind::ForLookup`] level, then at [`NormalizeKind::Full`].
    ///
    /// The search stops as soon as a single id is known; anything else
    /// accumulates in `anime_ids` for the caller to disambiguate.
    pub fn look_up_title(&self, title: &str, anime_ids: &mut BTreeSet<String>) -> Option<String> {
        let mut resolved: Option<String> = None;

        let lookup = normalize(title, NormalizeKind::ForLookup, false);
        for container in [Container::User, Container::Main, Container::Alternative] {
            if resolved.is_some() {
                break;
            }
            resolved = find_in(self.titles.get(container), &lookup, anime_ids);
        }

        if anime_ids.len() == 1 {
            return resolved;
        }

        let full = normalize(&lookup, NormalizeKind::Full, true);
        for container in [Container::User, Container::Main, Container::Alternative] {
            if resolved.is_some() {
                break;
            }
            resolved = find_in(self.normal_titles.get(container), &full, anime_ids);
        }

        resolved
    }

    /////////////////////////////////////////////////////////////////////
    // Identification

    /// v1's `Engine::Identify`: finds the anime behind a parsed file.
    ///
    /// `give_score` keeps the scoring pass around even when nothing is
    /// identified, so the UI can offer candidates to the user.
    pub fn identify(
        &mut self,
        episode: &mut Episode,
        give_score: bool,
        match_options: MatchOptions,
    ) -> Option<String> {
        let today = Date::today_jst();
        let mut anime_ids: BTreeSet<String> = BTreeSet::new();

        if !match_options.streaming_media {
            // Look up "title + episode number + episode title".
            if episode.has(ElementKind::Episode) && episode.has(ElementKind::EpisodeTitle) {
                self.look_up_merged_title(
                    episode,
                    &[ElementKind::Episode, ElementKind::EpisodeTitle],
                    match_options,
                    today,
                    &mut anime_ids,
                );
            }
            // Look up "title + episode number".
            if episode.has(ElementKind::Episode)
                && (episode.file_extension().is_empty() || episode.has(ElementKind::Type))
            {
                self.look_up_merged_title(
                    episode,
                    &[ElementKind::Episode],
                    match_options,
                    today,
                    &mut anime_ids,
                );
            }
        }

        // Look up the anime title.
        if anime_ids.is_empty() {
            let title = episode.anime_title().to_owned();
            self.look_up_title(&title, &mut anime_ids);
            self.validate_ids(episode, &mut anime_ids, match_options, today, true);
        }

        // Look up parent directories.
        if anime_ids.is_empty()
            && !episode.folder.is_empty()
            && self.lookup_parent_directories
            && episode.anime_type().is_empty()
        {
            let mut from_directory = episode.clone();
            from_directory.remove(ElementKind::Title);
            if get_title_from_path(&mut from_directory, &self.library_folders) {
                let title = from_directory.anime_title().to_owned();
                self.look_up_title(&title, &mut anime_ids);
                self.validate_ids(
                    &mut from_directory,
                    &mut anime_ids,
                    match_options,
                    today,
                    true,
                );
                if !anime_ids.is_empty() {
                    *episode = from_directory;
                }
            }
        }

        // Figure out which ID is the one we're looking for.
        if let Some(id) = episode.anime_id.clone() {
            // A redirection happened while validating; the destination has
            // to exist in the database to stick.
            episode.anime_id = self.anime.contains_key(&id).then_some(id);
        } else if anime_ids.len() == 1 {
            episode.anime_id = anime_ids.iter().next().cloned();
        } else if anime_ids.len() > 1 {
            episode.anime_id = self.score(episode, &anime_ids, match_options, today);
        } else if give_score {
            self.score(episode, &anime_ids, match_options, today);
        }

        // Post-processing
        if let Some(id) = episode.anime_id.clone() {
            // Here we check the element rather than episode_number(), in
            // order to prevent overwriting episode 0.
            if !episode.has(ElementKind::Episode) {
                if !episode.file_extension().is_empty() {
                    episode.set_episode_number(1);
                } else if !episode.has(ElementKind::Volume) {
                    let last_episode =
                        self.anime
                            .get(&id)
                            .map(|anime| match airing_status(anime, today) {
                                SeriesStatus::FinishedAiring => anime.episode_count,
                                SeriesStatus::Airing => last_episode_number(
                                    anime,
                                    today,
                                    self.watched_episode(&id),
                                    self.available_episode_count(&id),
                                ),
                                _ => 0,
                            });
                    if let Some(last_episode) = last_episode
                        && last_episode > 0
                    {
                        episode.set_episode_number_range((1, last_episode as i32));
                    }
                }
            }
        }

        episode.anime_id.clone()
    }

    /// v1's `look_up_merged_title` lambda: appends `kinds` to the title,
    /// looks the combination up and, on success, replaces `episode` with
    /// the merged copy.
    fn look_up_merged_title(
        &self,
        episode: &mut Episode,
        kinds: &[ElementKind],
        match_options: MatchOptions,
        today: Date,
        anime_ids: &mut BTreeSet<String>,
    ) {
        let mut merged = episode.clone();

        let mut title = episode.anime_title().to_owned();
        for &kind in kinds {
            title.push(' ');
            title.push_str(episode.value(kind));
            merged.remove(kind);
        }
        merged.set_anime_title(title);

        self.look_up_title(merged.anime_title(), anime_ids);
        self.validate_ids(&mut merged, anime_ids, match_options, today, true);

        if !anime_ids.is_empty() {
            *episode = merged;
        }
    }

    /// v1's `valide_ids` lambda: drops every candidate that fails
    /// [`Validator::validate`].
    fn validate_ids(
        &self,
        episode: &mut Episode,
        anime_ids: &mut BTreeSet<String>,
        match_options: MatchOptions,
        today: Date,
        redirect: bool,
    ) {
        let validator = Validator::new(today, match_options, &self.relations);
        let anime = &self.anime;
        anime_ids.retain(|id| {
            anime
                .get(id)
                .is_some_and(|item| validator.validate(episode, id, item, redirect))
        });
    }

    /// v1's `Engine::ScoreTitle`: scores `episode` against `anime_ids`, or
    /// against the whole library when the set is empty, and keeps the
    /// result in [`Engine::scores`].
    ///
    /// Returns the identified id, if the top score is unique and perfect.
    fn score(
        &mut self,
        episode: &mut Episode,
        anime_ids: &BTreeSet<String>,
        match_options: MatchOptions,
        today: Date,
    ) -> Option<String> {
        let query = normalize(episode.anime_title(), NormalizeKind::ForTrigrams, false);

        let candidates: Vec<String> = if anime_ids.is_empty() {
            let validator = Validator::new(today, match_options, &self.relations);
            let mut found = Vec::new();
            for (id, item) in &self.anime {
                if validator.validate(episode, id, item, false) {
                    found.push(id.clone());
                }
            }
            found
        } else {
            anime_ids.iter().cloned().collect()
        };

        let trigram_results = collect_trigram_results(&query, &self.db, candidates.iter());
        let bonus = |id: &str| {
            self.anime
                .get(id)
                .map_or(0.0, |item| bonus_score(episode, item))
        };

        let ranked: Vec<(&str, f64)> = score_title(&query, &self.db, &trigram_results, bonus);
        let winner = decide_winner(&ranked).map(str::to_owned);
        self.scores = ranked
            .into_iter()
            .map(|(id, score)| (id.to_owned(), score))
            .collect();

        winner
    }

    /// v1's `Engine::Search`: scores a bare title against the whole
    /// library and returns the ids of every candidate that made the cut,
    /// best first.
    pub fn search(&mut self, title: &str) -> Vec<String> {
        let mut episode = Episode::new();
        episode.set_anime_title(title);

        let anime_ids = BTreeSet::new();
        self.score(
            &mut episode,
            &anime_ids,
            MatchOptions::default(),
            Date::today_jst(),
        );

        self.scores.iter().map(|(id, _)| id.clone()).collect()
    }
}

/// v1's `find_title` lambda inside `LookUpTitle`.
fn find_in(
    container: &TitleContainer,
    title: &str,
    anime_ids: &mut BTreeSet<String>,
) -> Option<String> {
    let found = container.get(title)?;
    anime_ids.extend(found.iter().cloned());
    if anime_ids.len() == 1 {
        anime_ids.iter().next().cloned()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{ParseOptions, parse};
    use taiga_core::SeriesType;

    fn anime(id: &str, title: &str) -> Anime {
        Anime {
            ids: [(ServiceId::MyAnimeList, id.to_string())].into(),
            title: title.to_string(),
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::FinishedAiring,
            date_start: Some("2009-04-05".into()),
            episode_count: 26,
            ..Default::default()
        }
    }

    fn engine() -> Engine {
        let items = [
            anime("1", "Fullmetal Alchemist"),
            anime("2", "Fullmetal Alchemist: Brotherhood"),
            anime("3", "Steins;Gate"),
        ];
        Engine::new(ServiceId::MyAnimeList, &items)
    }

    fn episode_for(input: &str) -> Episode {
        let mut episode = Episode::new();
        assert!(
            parse(input, ParseOptions::file(), &mut episode),
            "failed to parse {input}"
        );
        episode
    }

    #[test]
    fn new_indexes_only_the_current_service() {
        let mut with_other = anime("99", "Solo Anime");
        with_other.ids.insert(ServiceId::AniList, "19".into());

        let engine = Engine::new(ServiceId::MyAnimeList, std::slice::from_ref(&with_other));
        assert!(engine.anime().contains_key("99"));

        let engine = Engine::new(ServiceId::AniList, std::slice::from_ref(&with_other));
        assert!(engine.anime().contains_key("19"));
        assert!(!engine.anime().contains_key("99"));
    }

    #[test]
    fn exact_title_lookup_finds_the_anime() {
        let engine = engine();

        let mut ids = BTreeSet::new();
        assert_eq!(
            engine.look_up_title("Steins;Gate", &mut ids),
            Some("3".to_string())
        );
        assert_eq!(ids, ["3".to_string()].into_iter().collect());

        let mut ids = BTreeSet::new();
        assert_eq!(engine.look_up_title("Nonexistent", &mut ids), None);
        assert!(ids.is_empty());
    }

    #[test]
    fn year_qualified_titles_are_indexed_as_alternatives() {
        let engine = engine();
        let mut ids = BTreeSet::new();
        assert_eq!(
            engine.look_up_title("Fullmetal Alchemist (2009)", &mut ids),
            Some("1".to_string())
        );
    }

    #[test]
    fn synonyms_are_indexed_as_alternatives() {
        let mut item = anime("4", "Hagane no Renkinjutsushi");
        item.synonyms.push("Steel Alchemist".into());
        let engine = Engine::new(ServiceId::MyAnimeList, std::slice::from_ref(&item));

        let mut ids = BTreeSet::new();
        assert_eq!(
            engine.look_up_title("Steel Alchemist", &mut ids),
            Some("4".to_string())
        );
    }

    #[test]
    fn user_synonyms_win_over_the_main_title() {
        let mut engine = engine();
        engine.set_user_synonyms("3", &["Gates of Steins".to_string()]);

        let mut ids = BTreeSet::new();
        assert_eq!(
            engine.look_up_title("Gates of Steins", &mut ids),
            Some("3".to_string())
        );

        // The main title is still indexed.
        let mut ids = BTreeSet::new();
        assert_eq!(
            engine.look_up_title("Steins;Gate", &mut ids),
            Some("3".to_string())
        );
    }

    #[test]
    fn identify_matches_a_plain_filename() {
        let mut engine = engine();
        let mut episode = episode_for("Steins;Gate - 01.mkv");

        let options = MatchOptions::for_files();
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("3".to_string())
        );
        assert_eq!(episode.anime_id.as_deref(), Some("3"));
        assert_eq!(episode.episode_number(), 1);
    }

    #[test]
    fn identify_falls_back_to_the_parent_directory() {
        let mut engine = engine();
        // The filename carries no usable title; the directory does.
        let mut episode = episode_for(r"C:\Anime\Steins;Gate\01 - Opening.mkv");
        episode.set_anime_title("");

        let options = MatchOptions::for_files();
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("3".to_string())
        );
        assert_eq!(episode.anime_title(), "Steins;Gate");
    }

    #[test]
    fn parent_directory_lookup_can_be_turned_off() {
        let mut engine = engine();
        engine.set_lookup_parent_directories(false);

        let mut episode = episode_for(r"C:\Anime\Steins;Gate\01 - Opening.mkv");
        episode.set_anime_title("");

        let options = MatchOptions::for_files();
        assert_eq!(engine.identify(&mut episode, false, options), None);
        assert!(engine.scores().is_empty(), "no scoring without candidates");
    }

    #[test]
    fn identify_returns_none_for_unknown_titles() {
        let mut engine = engine();
        let mut episode = episode_for("Completely Different Show - 01.mkv");

        let options = MatchOptions::for_files();
        assert_eq!(engine.identify(&mut episode, false, options), None);
    }

    #[test]
    fn give_score_keeps_candidates_for_the_ui() {
        let mut engine = engine();
        let mut episode = episode_for("Fullmetal - 01.mkv");

        let options = MatchOptions::for_files();
        assert_eq!(engine.identify(&mut episode, true, options), None);
        assert!(!engine.scores().is_empty(), "{:?}", engine.scores());
    }

    #[test]
    fn single_candidate_is_accepted_without_scoring() {
        let item = anime("7", "Only Candidate");
        let mut engine = Engine::new(ServiceId::MyAnimeList, std::slice::from_ref(&item));
        let mut episode = episode_for("Only Candidate - 01.mkv");

        let options = MatchOptions::for_files();
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("7".to_string())
        );
        assert!(engine.scores().is_empty());
    }

    #[test]
    fn a_file_with_an_extension_defaults_to_episode_one() {
        let mut engine = engine();
        let mut episode = episode_for("Steins;Gate.mkv");

        // v1 refuses to guess an episode number during validation, so the
        // file only identifies when the caller relaxes that check.
        let options = MatchOptions {
            check_episode_number: false,
            ..MatchOptions::for_files()
        };
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("3".to_string())
        );
        assert_eq!(episode.episode_number(), 1);
    }

    #[test]
    fn a_batch_without_an_extension_gets_the_whole_range() {
        let mut engine = engine();
        // No extension and no volume: the batch covers everything that
        // aired, which for a finished series is the full episode count.
        let mut episode = episode_for("Steins;Gate");

        let options = MatchOptions::for_files();
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("3".to_string())
        );
        assert_eq!(episode.episode_number_range(), (1, 26));
    }

    #[test]
    fn batch_releases_are_left_alone() {
        let mut engine = engine();
        let mut episode = episode_for("Steins;Gate Batch");
        episode.set(ElementKind::Volume, "1");

        let options = MatchOptions::for_files();
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("3".to_string())
        );
        assert!(!episode.has(ElementKind::Episode));
    }

    #[test]
    fn search_returns_every_candidate_best_first() {
        let mut engine = engine();
        let ids = engine.search("Fullmetal Alchemist");

        assert!(!ids.is_empty(), "{ids:?}");
        assert_eq!(ids.len(), 2, "both series share a title: {ids:?}");
        assert!(engine.scores()[0].1 >= engine.scores()[1].1);
    }

    #[test]
    fn search_on_an_unknown_title_is_empty() {
        let mut engine = engine();
        assert!(engine.search("Nothing Like This At All").is_empty());
        assert!(engine.scores().is_empty());
    }

    #[test]
    fn update_titles_reindexes_after_a_change() {
        let mut engine = engine();
        let mut item = anime("3", "Different Show");
        item.synonyms.push("Renamed Show".into());
        engine.update_titles("3", &item);

        let mut ids = BTreeSet::new();
        assert_eq!(
            engine.look_up_title("Renamed Show", &mut ids),
            Some("3".into())
        );

        // The old title is gone.
        let mut ids = BTreeSet::new();
        assert_eq!(engine.look_up_title("Steins;Gate", &mut ids), None);
        assert!(ids.is_empty());
    }

    #[test]
    fn folders_and_availability_are_recorded() {
        let mut engine = engine();
        assert_eq!(engine.folder("3"), None);

        engine.set_folder("3", "/anime/steins-gate/");
        engine.set_episode_available("3", 1, "/anime/steins-gate/01.mkv");
        engine.set_episode_available("3", 2, "/anime/steins-gate/02.mkv");
        engine.set_watched("3", 5);

        assert_eq!(engine.folder("3"), Some("/anime/steins-gate/"));
        assert_eq!(engine.available_episode_count("3"), 2);
        assert!(engine.is_episode_available("3", 1));
        assert!(!engine.is_episode_available("3", 3));
        assert_eq!(
            engine.episode_path("3", 2),
            Some("/anime/steins-gate/02.mkv")
        );
        assert_eq!(engine.watched_episode("3"), 5);

        // v1's `IsAllEpisodesAvailable` walks 1..=number of recorded
        // episodes, so a dense run from episode 1 reads as complete even
        // though the series has 26 of them.
        assert!(engine.all_episodes_available("3"));
        engine.set_episode_available("3", 3, "/anime/steins-gate/03.mkv");
        assert!(engine.all_episodes_available("3"), "1, 2 and 3");

        // A gap in the run breaks it.
        engine.clear_available("3");
        engine.set_episode_available("3", 1, "/anime/steins-gate/01.mkv");
        engine.set_episode_available("3", 3, "/anime/steins-gate/03.mkv");
        assert!(!engine.all_episodes_available("3"), "episode 2 is missing");

        assert_eq!(engine.available_episode_count("9"), 0);
        assert!(!engine.all_episodes_available("9"));
        assert_eq!(engine.watched_episode("9"), 0);

        engine.clear_available("3");
        assert_eq!(engine.available_episode_count("3"), 0);
    }

    #[test]
    fn relations_can_be_loaded() {
        let mut engine = engine();
        assert!(engine.load_relations("::rules\n1:27-52 -> 2:1-26\n"));
        assert_eq!(engine.relations().service(), ServiceId::MyAnimeList);
    }

    #[test]
    fn a_redirect_rewrites_the_episode_to_the_sequel() {
        let mut engine = engine();
        assert!(engine.load_relations("::rules\n1:27-52 -> 2:1-26\n"));

        let mut episode = episode_for("Fullmetal Alchemist - 30.mkv");
        let options = MatchOptions::for_files();
        assert_eq!(
            engine.identify(&mut episode, false, options),
            Some("2".to_string())
        );
        assert_eq!(episode.episode_number_range(), (4, 4));
    }
}
