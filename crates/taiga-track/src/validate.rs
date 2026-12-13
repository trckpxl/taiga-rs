//! Candidate validation, ported from Taiga v1's
//! `track/recognition_validate.cpp`.
//!
//! Two kinds of checks live here: the [`MatchOptions`] gates that decide
//! whether an anime may be considered a match for a parsed file, and the
//! small keyword predicates (`is_batch_release`, `is_valid_anime_type`,
//! `is_valid_file_extension`) that answer "is this even a plausible media
//! file?".
//!
//! v1 asks Anitomy's private `keyword_manager` whether a keyword is known
//! and valid; `anitomy-ng` does not expose that table, so the keyword sets
//! below are transcribed from upstream Anitomy's `keyword.cpp`.

use anitomy_ng::ElementKind;
use taiga_core::{Anime, Date, is_aired_yet, is_valid_episode_count};

use crate::episode::Episode;
use crate::relations::Relations;

/// v1's `track::recognition::MatchOptions`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchOptions {
    /// Try episode redirections through the relations data.
    pub allow_sequels: bool,
    /// Reject anime that have not started airing yet.
    pub check_airing_date: bool,
    /// Reject files whose Anitomy type keyword is unknown or invalid.
    pub check_anime_type: bool,
    /// Reject episode numbers outside the anime's range.
    pub check_episode_number: bool,
    /// The title came from a streaming site rather than a filename.
    pub streaming_media: bool,
}

impl MatchOptions {
    /// The options `Scanner::OnFile` uses: everything is checked.
    pub fn for_files() -> Self {
        Self {
            allow_sequels: true,
            check_airing_date: true,
            check_anime_type: true,
            check_episode_number: true,
            streaming_media: false,
        }
    }

    /// The options `Scanner::OnDirectory` uses: directory names are only
    /// matched against titles, never validated.
    pub fn for_directories() -> Self {
        Self::default()
    }
}

/// v1's `Engine::ValidateOptions`, with the engine's date and relations
/// data injected instead of read from globals.
#[derive(Debug, Clone, Copy)]
pub struct Validator<'a> {
    /// "Today" in Japan Standard Time, used by the airing-date check.
    pub today: Date,
    pub options: MatchOptions,
    pub relations: &'a Relations,
}

impl<'a> Validator<'a> {
    pub fn new(today: Date, options: MatchOptions, relations: &'a Relations) -> Self {
        Self {
            today,
            options,
            relations,
        }
    }

    /// Whether `anime` may be identified as the anime behind `episode`.
    ///
    /// When `redirect` is set and the episode number only makes sense for a
    /// sequel, `episode` is rewritten in place to point at that sequel —
    /// v1's `redirect` flag in `ValidateOptions`.
    pub fn validate(
        &self,
        episode: &mut Episode,
        anime_id: &str,
        anime: &Anime,
        redirect: bool,
    ) -> bool {
        if self.options.check_airing_date
            && anime.date_start.is_some()
            && !is_aired_yet(anime, self.today)
        {
            return false;
        }

        if self.options.check_anime_type && !is_valid_anime_type(episode) {
            return false;
        }

        if self.options.check_episode_number
            && !self.validate_episode_number(episode, anime_id, anime, redirect)
        {
            return false;
        }

        true
    }

    /// v1's `Engine::ValidateEpisodeNumber`.
    pub fn validate_episode_number(
        &self,
        episode: &mut Episode,
        anime_id: &str,
        anime: &Anime,
        redirect: bool,
    ) -> bool {
        if !episode.has(ElementKind::Episode) {
            if anime.episode_count == 1 {
                return true; // Single-episode anime can do without a number
            }
            if episode.file_extension().is_empty() {
                return true; // It's a batch release
            }
        }

        let range = episode.episode_number_range();

        if range.1 > 0 && range.1 as u32 <= anime.episode_count {
            return true; // Episode number is within range
        }

        if self.options.allow_sequels
            && let Some((destination_id, destination_range)) =
                self.relations.search_episode_redirection(anime_id, range)
        {
            if redirect {
                episode.anime_id = Some(destination_id);
                episode.set_episode_number_range(destination_range);
            }
            return true; // Redirection available
        }

        if !is_valid_episode_count(anime.episode_count) {
            return true; // Episode count is unknown, so anything goes
        }

        false // Episode number is out of range
    }
}

////////////////////////////////////////////////////////////////////////////////

/// Upstream Anitomy's `kElementAnimeType` keywords that carry
/// `options.valid == true`. `ED`, `ENDING`, `NCED`, `NCOP`, `OP`,
/// `OPENING`, `PREVIEW` and `PV` are present in the same table but marked
/// invalid, so they reject a file.
const VALID_ANIME_TYPE_KEYWORDS: [&str; 10] = [
    "GEKIJOUBAN",
    "MOVIE",
    "OAD",
    "OAV",
    "ONA",
    "OVA",
    "SPECIAL",
    "SPECIALS",
    "TV",
    "SP",
];

/// Upstream Anitomy's `kElementFileExtension` keywords marked valid.
/// Audio containers, archives and subtitle files are deliberately absent:
/// v1 recognises them as extensions but flags them invalid.
const VALID_FILE_EXTENSIONS: [&str; 15] = [
    "3GP", "AVI", "DIVX", "FLV", "M2TS", "MKV", "MOV", "MP4", "MPG", "OGM", "RM", "RMVB", "TS",
    "WEBM", "WMV",
];

/// v1's `Engine::IsBatchRelease`: a volume or an explicit "Batch" keyword
/// means the whole series is in one file.
pub fn is_batch_release(episode: &Episode) -> bool {
    if episode.has(ElementKind::Volume) {
        return true; // A volume is always a batch release
    }
    episode
        .values(ElementKind::ReleaseInformation)
        .any(|keyword| keyword.eq_ignore_ascii_case("batch"))
}

/// v1's `Engine::IsValidAnimeType(const anime::Episode&)`.
pub fn is_valid_anime_type(episode: &Episode) -> bool {
    if !episode.has(ElementKind::Type) {
        return true;
    }
    episode
        .values(ElementKind::Type)
        .all(is_valid_anime_type_keyword)
}

/// Whether one Anitomy type keyword is known and valid.
pub fn is_valid_anime_type_keyword(anime_type: &str) -> bool {
    VALID_ANIME_TYPE_KEYWORDS.contains(&anime_type.to_ascii_uppercase().as_str())
}

/// v1's `Engine::IsValidFileExtension(const anime::Episode&)`.
pub fn is_valid_file_extension(episode: &Episode) -> bool {
    is_valid_file_extension_str(episode.file_extension())
}

/// v1's `Engine::IsValidFileExtension(const std::wstring&)`: extensions
/// longer than four characters are never accepted.
pub fn is_valid_file_extension_str(extension: &str) -> bool {
    if extension.is_empty() || extension.chars().count() > 4 {
        return false;
    }
    VALID_FILE_EXTENSIONS.contains(&extension.to_ascii_uppercase().as_str())
}

/// v1's `Engine::IsAudioFileExtension`.
pub fn is_audio_file_extension(extension: &str) -> bool {
    const AUDIO_EXTENSIONS: [&str; 9] = [
        "aac", "aiff", "flac", "m4a", "mka", "mp3", "ogg", "wav", "wma",
    ];
    AUDIO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relations::Relations;
    use taiga_core::{SeriesStatus, SeriesType, ServiceId};

    fn anime(episode_count: u32) -> Anime {
        Anime {
            title: "Sample".into(),
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::Airing,
            date_start: Some("2024-01-07".into()),
            episode_count,
            ..Default::default()
        }
    }

    fn episode_with(elements: &[(&str, &str)]) -> Episode {
        let mut episode = Episode::new();
        for (kind, value) in elements {
            match *kind {
                "episode" => episode.insert(ElementKind::Episode, *value),
                "extension" => episode.insert(ElementKind::FileExtension, *value),
                "type" => episode.insert(ElementKind::Type, *value),
                "volume" => episode.insert(ElementKind::Volume, *value),
                "release" => episode.insert(ElementKind::ReleaseInformation, *value),
                _ => panic!("unknown element kind {kind}"),
            }
        }
        episode
    }

    fn validator<'a>(options: MatchOptions, relations: &'a Relations) -> Validator<'a> {
        Validator::new(Date::parse("2024-02-01").unwrap(), options, relations)
    }

    #[test]
    fn airing_date_check_rejects_unaired_anime() {
        let relations = Relations::new(ServiceId::MyAnimeList);
        let options = MatchOptions {
            check_airing_date: true,
            ..Default::default()
        };
        let mut episode = episode_with(&[]);

        let mut future = anime(12);
        future.airing_status = SeriesStatus::NotYetAired;
        future.date_start = Some("2024-01-07".into());

        // Before the premiere.
        let before = Validator::new(Date::parse("2023-01-01").unwrap(), options, &relations);
        assert!(!before.validate(&mut episode, "1", &future, false));

        // On and after the premiere.
        let after = Validator::new(Date::parse("2024-02-01").unwrap(), options, &relations);
        assert!(after.validate(&mut episode, "1", &future, false));

        // No start date at all: nothing to check.
        let mut undated = anime(12);
        undated.date_start = None;
        assert!(after.validate(&mut episode, "1", &undated, false));
    }

    #[test]
    fn airing_date_check_can_be_disabled() {
        let relations = Relations::new(ServiceId::MyAnimeList);
        let v = validator(MatchOptions::default(), &relations);
        let mut episode = episode_with(&[]);
        let undated = Anime {
            date_start: None,
            ..anime(12)
        };
        assert!(v.validate(&mut episode, "1", &undated, false));
    }

    #[test]
    fn episode_numbers_must_be_in_range() {
        let relations = Relations::new(ServiceId::MyAnimeList);
        let options = MatchOptions {
            check_episode_number: true,
            ..Default::default()
        };
        let v = validator(options, &relations);
        let target = anime(12);

        let mut episode = episode_with(&[("episode", "5")]);
        assert!(v.validate(&mut episode, "1", &target, false));

        let mut episode = episode_with(&[("episode", "13")]);
        assert!(!v.validate(&mut episode, "1", &target, false));

        // Unknown episode count accepts anything.
        let mut episode = episode_with(&[("episode", "999")]);
        assert!(v.validate(&mut episode, "1", &anime(0), false));
    }

    #[test]
    fn missing_episode_numbers_are_tolerated() {
        let relations = Relations::new(ServiceId::MyAnimeList);
        let options = MatchOptions {
            check_episode_number: true,
            ..Default::default()
        };
        let v = validator(options, &relations);

        // Single-episode anime need no episode number.
        let mut episode = episode_with(&[]);
        assert!(v.validate(&mut episode, "1", &anime(1), false));

        // Neither does a file without an extension (a batch release).
        let mut episode = episode_with(&[]);
        assert!(v.validate(&mut episode, "1", &anime(12), false));

        // But a file with an extension and no episode number is rejected.
        let mut episode = episode_with(&[("extension", "mkv")]);
        assert!(!v.validate(&mut episode, "1", &anime(12), false));
    }

    #[test]
    fn redirection_rewrites_the_episode_when_asked() {
        let mut relations = Relations::new(ServiceId::MyAnimeList);
        assert!(relations.load("::rules\n1:13-26 -> 2:1-14\n"));
        let options = MatchOptions {
            allow_sequels: true,
            check_episode_number: true,
            ..Default::default()
        };
        let v = validator(options, &relations);

        // Episode 20 is out of season one's 12-episode range.
        let mut episode = episode_with(&[("episode", "20")]);
        assert!(v.validate(&mut episode, "1", &anime(12), true));
        assert_eq!(episode.anime_id.as_deref(), Some("2"));
        assert_eq!(episode.episode_number_range(), (8, 8));

        // Without the redirect flag the episode is left alone.
        let mut episode = episode_with(&[("episode", "20")]);
        assert!(v.validate(&mut episode, "1", &anime(12), false));
        assert_eq!(episode.anime_id, None);
        assert_eq!(episode.episode_number_range(), (20, 20));
    }

    #[test]
    fn batch_release_detection() {
        let mut episode = episode_with(&[]);
        assert!(!is_batch_release(&episode));

        episode.insert(ElementKind::ReleaseInformation, "Complete");
        assert!(!is_batch_release(&episode));

        episode.insert(ElementKind::ReleaseInformation, "batch");
        assert!(is_batch_release(&episode), "case-insensitive, like IsEqual");

        let episode = episode_with(&[("volume", "1")]);
        assert!(is_batch_release(&episode));
    }

    #[test]
    fn anime_type_keywords_follow_upstream() {
        for valid in [
            "tv",
            "TV",
            "ova",
            "OAV",
            "movie",
            "gekijouban",
            "sp",
            "specials",
            "oad",
            "ona",
        ] {
            assert!(is_valid_anime_type_keyword(valid), "{valid}");
        }
        for invalid in ["op", "ED", "preview", "pv", "opening", "music", ""] {
            assert!(!is_valid_anime_type_keyword(invalid), "{invalid}");
        }

        let mut episode = episode_with(&[]);
        assert!(is_valid_anime_type(&episode), "no type at all is fine");

        episode.insert(ElementKind::Type, "tv");
        assert!(is_valid_anime_type(&episode));

        episode.insert(ElementKind::Type, "op");
        assert!(!is_valid_anime_type(&episode));
    }

    #[test]
    fn file_extension_validation() {
        for valid in ["mkv", "MKV", "mp4", "webm", "rmvb", "3gp"] {
            assert!(is_valid_file_extension_str(valid), "{valid}");
        }
        for invalid in ["", "mk", "mkvx", "m4v", "mp3", "srt", "7z", "ass"] {
            assert!(!is_valid_file_extension_str(invalid), "{invalid}");
        }

        let mut episode = episode_with(&[("extension", "mkv")]);
        assert!(is_valid_file_extension(&episode));
        episode.insert(ElementKind::FileExtension, "mp3");
        // `file_extension()` returns the first value, which is still "mkv".
        assert!(is_valid_file_extension(&episode));
        episode.remove(ElementKind::FileExtension);
        episode.insert(ElementKind::FileExtension, "mp3");
        assert!(!is_valid_file_extension(&episode));
    }

    #[test]
    fn audio_extensions_are_recognised() {
        for audio in ["mp3", "MP3", "flac", "m4a", "ogg"] {
            assert!(is_audio_file_extension(audio), "{audio}");
        }
        for other in ["mkv", "", "mp4"] {
            assert!(!is_audio_file_extension(other), "{other}");
        }
    }

    #[test]
    fn file_and_directory_option_sets_match_v1() {
        let files = MatchOptions::for_files();
        assert!(files.allow_sequels);
        assert!(files.check_airing_date);
        assert!(files.check_anime_type);
        assert!(files.check_episode_number);
        assert!(!files.streaming_media);

        let directories = MatchOptions::for_directories();
        assert!(!directories.allow_sequels);
        assert!(!directories.check_airing_date);
        assert!(!directories.check_anime_type);
        assert!(!directories.check_episode_number);
        assert!(!directories.streaming_media);
    }
}
