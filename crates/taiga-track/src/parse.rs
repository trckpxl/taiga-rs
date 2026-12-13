//! Filename parsing and title extension, ported from Taiga v1's
//! `track/recognition.cpp`: `Engine::Parse`, `Engine::ExtendAnimeTitle`
//! and `Engine::GetTitleFromPath`.
//!
//! Known deviations from v1:
//! * Anitomy's `allowed_delimiters` (used for streaming media) and
//!   `ignored_strings` (from the `RecognitionIgnoredStrings` setting) are
//!   not exposed by `anitomy-ng`, so neither has an effect here.
//! * `anitomy-ng` has no `FileName` element, so it is recomputed from the
//!   input and the parsed extension. It therefore differs from v1 for the
//!   handful of extensions only one of the two keyword tables knows about
//!   (`.m4v`, `.ssa` versus `.mp3` and friends).

use anitomy_ng::{ElementKind, Options};

use crate::episode::Episode;

/// v1's `track::recognition::ParseOptions`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParseOptions {
    /// Split a full path into [`Episode::folder`] plus file name before
    /// handing the remainder to Anitomy.
    pub parse_path: bool,
    /// The input is a streaming site title rather than a file system path.
    ///
    /// v1 uses this to relax Anitomy's delimiters; `anitomy-ng` has no such
    /// option, so the flag only suppresses the path splitting.
    pub streaming_media: bool,
}

impl ParseOptions {
    /// A path on disk (`Scanner::OnFile`).
    pub fn file() -> Self {
        Self {
            parse_path: true,
            streaming_media: false,
        }
    }

    /// A bare name (`Scanner::OnDirectory`).
    pub fn directory() -> Self {
        Self::default()
    }
}

/// Parses `filename` into `episode` (v1's `Engine::Parse`).
///
/// Returns `false` when there is nothing to work with: the input was empty
/// and Anitomy produced no elements, and no directory was kept around to
/// rescue a title from later.
pub fn parse(filename: &str, options: ParseOptions, episode: &mut Episode) -> bool {
    episode.clear();

    let mut filename = filename.to_string();

    if options.parse_path && !options.streaming_media && filename.find(['/', '\\']).is_some() {
        episode.folder = path_only(&filename);
        filename = file_name_of(&filename);
    }

    if filename.is_empty() {
        return false;
    }

    let elements = anitomy_ng::parse(&filename, Options::default());
    let extension = elements
        .iter()
        .find(|element| element.kind == ElementKind::FileExtension)
        .map_or("", |element| element.value.as_str());
    let file_name = strip_extension(&filename, extension);

    // v1 also reports failure when Anitomy could not tokenize the name; the
    // closest equivalent here is "nothing but an extension came out".
    if (elements.is_empty() || file_name.is_empty()) && episode.folder.is_empty() {
        return false;
    }

    episode.set_elements(elements);
    episode.set_file_name(file_name);

    extend_anime_title(episode);

    true
}

////////////////////////////////////////////////////////////////////////////////

/// v1's `Engine::ExtendAnimeTitle`: pads the parsed title with the season,
/// type, year and fractional episode number needed to tell same-named
/// anime apart.
pub fn extend_anime_title(episode: &mut Episode) {
    if episode.anime_title().is_empty() {
        return;
    }

    // Without relations data a sequel would otherwise be mistaken for the
    // first season, so the season number goes into the title. The word
    // "Season" is erased again by the normalization pipeline.
    let anime_season = episode.anime_season();
    if anime_season > 1 {
        let title = format!("{} Season {}", episode.anime_title(), anime_season);
        episode.set_anime_title(title);
    }

    // @TEMP: handle cases such as "2nd Season Part 2" and "Second Season
    // OVA" (upstream issues #748 and #960).
    if anime_season > 1 {
        let episode_title = episode.episode_title().to_string();
        if episode_title.starts_with("Part ") || episode_title.starts_with("Cour ") {
            let title = format!("{} {}", episode.anime_title(), episode_title);
            episode.set_anime_title(title);
            episode.remove(ElementKind::EpisodeTitle);
        }
        let anime_type = episode.anime_type().to_string();
        if !anime_type.is_empty() && !episode.anime_title().ends_with(&anime_type) {
            let title = format!("{} {}", episode.anime_title(), anime_type);
            episode.set_anime_title(title);
        }
    }

    // Anime that share a title are told apart by their premiere year.
    let anime_year = episode.anime_year();
    if anime_year > 0 {
        let title = format!("{} ({})", episode.anime_title(), anime_year);
        episode.set_anime_title(title);
    }

    // @TEMP: fractional episode numbers cannot be redirected yet, so they
    // are folded into the title instead.
    if episode.has(ElementKind::Episode) {
        let episode_number = episode.value(ElementKind::Episode).to_string();
        if episode_number.contains('.') {
            let title = format!("{} Episode {}", episode.anime_title(), episode_number);
            episode.set_anime_title(title);
            episode.remove(ElementKind::Episode);
        }
    }
}

/// v1's `Engine::GetTitleFromPath`: walks up the directory tree looking
/// for a component that can serve as the anime title, stopping at the
/// first invalid one (a drive letter, a generic folder name or a keyword
/// such as "TV").
///
/// `library_folders` is stripped from the front first, so that the roots
/// of the library never become candidates.
pub fn get_title_from_path(episode: &mut Episode, library_folders: &[String]) -> bool {
    if episode.folder.is_empty() {
        return false;
    }

    let mut path = episode.folder.clone();
    for library_folder in library_folders {
        if let Some(stripped) = path.strip_prefix(library_folder.as_str()) {
            path = stripped.to_string();
            break;
        }
    }
    let path = path.trim_matches(|ch| ch == '/' || ch == '\\');
    let directories: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|component| !component.is_empty())
        .collect();

    // Deepest component first, but never more than two levels up.
    for (current_depth, directory) in directories.iter().rev().enumerate() {
        if current_depth > 1 {
            break;
        }

        if is_invalid_string(directory) {
            break;
        }

        let number = get_season_number(directory);
        if number != 0 {
            if episode.anime_season() == 0 {
                episode.set_anime_season(number);
            }
        } else {
            episode.set_anime_title(*directory);
            break;
        }
    }

    if episode.anime_title().is_empty() {
        return false;
    }

    // The directory may itself be wrapped, e.g. "[Fansub] Anime Title
    // [Stuff]", so re-parse it and keep only the title and the year.
    let options = Options {
        parse_episode: false,
        parse_episode_title: false,
        parse_file_extension: false,
        parse_release_group: true,
        ..Options::default()
    };
    let elements = anitomy_ng::parse(episode.anime_title(), options);
    for kind in [ElementKind::Title, ElementKind::Year] {
        if let Some(element) = elements.iter().find(|element| element.kind == kind) {
            let value = element.value.clone();
            episode.set(kind, value);
        }
    }

    // Fall back to a leading number in the file name ("01.mkv").
    if !episode.has(ElementKind::Episode) {
        let file_name = episode.file_name().to_string();
        let position = file_name.find(|ch: char| ch.is_ascii_digit());
        if position == Some(0) {
            let number = crate::episode::to_int(&file_name);
            episode.set_episode_number(number);
        }
    }

    extend_anime_title(episode);

    true
}

////////////////////////////////////////////////////////////////////////////////

/// Splits `C:\anime\show\ep.mkv` into its directory part, keeping the
/// trailing separator like v1's `GetPathOnly`.
pub fn path_only(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(position) => path[..position + 1].to_string(),
        None => String::new(),
    }
}

/// v1's `GetFileName`: the part after the last separator.
fn file_name_of(path: &str) -> String {
    match path.rfind(['/', '\\']) {
        Some(position) => path[position + 1..].to_string(),
        None => path.to_string(),
    }
}

/// Joins a directory and an entry name with the platform separator,
/// unless `root` already ends in one (v1's `AddTrailingSlash`).
pub fn join_path(root: &str, name: &str) -> String {
    if root.is_empty() {
        return name.to_string();
    }
    if root.ends_with('/') || root.ends_with('\\') {
        format!("{root}{name}")
    } else {
        format!("{root}{}{name}", std::path::MAIN_SEPARATOR)
    }
}

/// Removes `.{extension}` from the end of `filename`, mirroring Anitomy's
/// `RemoveExtensionFromFilename`.
fn strip_extension(filename: &str, extension: &str) -> String {
    if extension.is_empty() {
        return filename.to_string();
    }
    let suffix = format!(".{extension}");
    filename
        .strip_suffix(suffix.as_str())
        .unwrap_or(filename)
        .to_string()
}

/// The season number of a directory name, or zero: v1 only accepts a
/// directory that parses to a season *without* a title, so that plain
/// titles are left for the `set_anime_title` branch.
fn get_season_number(directory: &str) -> i32 {
    let options = Options {
        parse_episode: false,
        parse_episode_title: false,
        parse_file_extension: false,
        parse_release_group: false,
        ..Options::default()
    };
    let elements = anitomy_ng::parse(directory, options);
    let has_season = elements
        .iter()
        .any(|element| element.kind == ElementKind::Season);
    let has_title = elements
        .iter()
        .any(|element| element.kind == ElementKind::Title);
    if has_season && !has_title {
        elements
            .iter()
            .find(|element| element.kind == ElementKind::Season)
            .map_or(0, |element| crate::episode::to_int(&element.value))
    } else {
        0
    }
}

/// v1's `is_invalid_string` lambda in `GetTitleFromPath`: a directory is
/// unusable as a title when it looks like a drive letter, is one of the
/// generic folder names, or is any keyword in Anitomy's table.
fn is_invalid_string(string: &str) -> bool {
    if string.contains(':') {
        return true; // drive letter
    }
    // v1 upper-cases with the C locale, i.e. ASCII only.
    let upper = string.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "ANIME" | "DOWNLOAD" | "DOWNLOADS" | "EXTRA" | "EXTRAS"
    ) {
        return true;
    }
    DIRECTORY_KEYWORDS.contains(&upper.as_str())
}

/// Every keyword of upstream Anitomy's `keyword.cpp` except the file
/// extensions, which live in their own table and are therefore not
/// reachable by `KeywordManager::Find(str, category, options)` when
/// `category` starts as `kElementUnknown`.
const DIRECTORY_KEYWORDS: &[&str] = &[
    // Anime season prefix
    "SAISON",
    "SEASON",
    // Anime type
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
    "ED",
    "ENDING",
    "NCED",
    "NCOP",
    "OP",
    "OPENING",
    "PREVIEW",
    "PV",
    // Audio terms
    "2.0CH",
    "2CH",
    "5.1",
    "5.1CH",
    "7.1",
    "7.1CH",
    "DTS",
    "DTS-ES",
    "DTS5.1",
    "DOLBY TRUEHD",
    "TRUEHD",
    "TRUEHD5.1",
    "AAC",
    "AACX2",
    "AACX3",
    "AACX4",
    "AC3",
    "EAC3",
    "E-AC-3",
    "FLAC",
    "FLACX2",
    "FLACX3",
    "FLACX4",
    "LOSSLESS",
    "MP3",
    "OGG",
    "VORBIS",
    "ATMOS",
    "DOLBY ATMOS",
    "DUALAUDIO",
    "DUAL AUDIO",
    "OPUS",
    // Device compatibility
    "IPAD3",
    "IPHONE5",
    "IPOD",
    "PS3",
    "XBOX",
    "XBOX360",
    "ANDROID",
    // Episode prefix
    "EP",
    "EP.",
    "EPS",
    "EPS.",
    "EPISODE",
    "EPISODE.",
    "EPISODES",
    "CAPITULO",
    "EPISODIO",
    "EPISÓDIO",
    "FOLGE",
    "E",
    "第",
    // Language
    "ENG",
    "ENGLISH",
    "ESPANOL",
    "JAP",
    "PT-BR",
    "SPANISH",
    "VOSTFR",
    "ESP",
    "ITA",
    // Other
    "REMASTER",
    "REMASTERED",
    "UNCENSORED",
    "UNCUT",
    "TS",
    "VFR",
    "WIDESCREEN",
    "WS",
    // Release group
    "THORA",
    // Release information
    "BATCH",
    "COMPLETE",
    "PATCH",
    "REMUX",
    "END",
    "FINAL",
    // Release version
    "V0",
    "V1",
    "V2",
    "V3",
    "V4",
    // Source
    "BD",
    "BDRIP",
    "BLURAY",
    "BLU-RAY",
    "DVD",
    "DVD5",
    "DVD9",
    "DVD-R2J",
    "DVDRIP",
    "DVD-RIP",
    "R2DVD",
    "R2J",
    "R2JDVD",
    "R2JDVDRIP",
    "HDTV",
    "HDTVRIP",
    "TVRIP",
    "TV-RIP",
    "WEBCAST",
    "WEBRIP",
    // Subtitles
    "ASS",
    "BIG5",
    "DUB",
    "DUBBED",
    "HARDSUB",
    "HARDSUBS",
    "RAW",
    "SOFTSUB",
    "SOFTSUBS",
    "SUB",
    "SUBBED",
    "SUBTITLED",
    "MULTISUB",
    "MULTI SUB",
    // Video terms
    "23.976FPS",
    "24FPS",
    "29.97FPS",
    "30FPS",
    "60FPS",
    "120FPS",
    "8BIT",
    "8-BIT",
    "10BIT",
    "10BITS",
    "10-BIT",
    "10-BITS",
    "HI10",
    "HI10P",
    "HI444",
    "HI444P",
    "HI444PP",
    "HDR",
    "DV",
    "DOLBY VISION",
    "H264",
    "H265",
    "H.264",
    "H.265",
    "X264",
    "X265",
    "X.264",
    "AVC",
    "HEVC",
    "HEVC2",
    "DIVX",
    "DIVX5",
    "DIVX6",
    "XVID",
    "AV1",
    "AVI",
    "RMVB",
    "WMV",
    "WMV3",
    "WMV9",
    "HQ",
    "LQ",
    "4K",
    "HD",
    "SD",
    // Volume prefix
    "VOL",
    "VOL.",
    "VOLUME",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(input: &str, options: ParseOptions) -> Episode {
        let mut episode = Episode::new();
        assert!(
            parse(input, options, &mut episode),
            "failed to parse {input}"
        );
        episode
    }

    #[test]
    fn path_is_split_into_folder_and_file_name() {
        let episode = parse_ok(r"C:\anime\Show\Show - 01.mkv", ParseOptions::file());
        assert_eq!(episode.folder, r"C:\anime\Show\");
        assert_eq!(episode.file_name(), "Show - 01");
        assert_eq!(episode.file_extension(), "mkv");
        assert_eq!(episode.episode_number(), 1);
    }

    #[test]
    fn bare_names_leave_the_folder_empty() {
        let episode = parse_ok("Show - 01.mkv", ParseOptions::directory());
        assert_eq!(episode.folder, "");
        assert_eq!(episode.file_name(), "Show - 01");
        assert_eq!(episode.episode_number(), 1);
    }

    #[test]
    fn empty_input_is_rejected() {
        let mut episode = Episode::new();
        assert!(!parse("", ParseOptions::file(), &mut episode));
        assert!(!parse(r"C:\anime\", ParseOptions::file(), &mut episode));
    }

    #[test]
    fn an_empty_name_still_keeps_the_folder() {
        // Nothing parses, but there is a directory to fall back on.
        let episode = parse_ok(r"C:\anime\---.mkv", ParseOptions::file());
        assert_eq!(episode.folder, r"C:\anime\");
        assert_eq!(episode.file_name(), "---");
        assert!(episode.anime_title().is_empty());
    }

    #[test]
    fn fractional_episode_numbers_move_into_the_title() {
        let episode = parse_ok("Show - 13.5.mkv", ParseOptions::directory());
        assert_eq!(episode.anime_title(), "Show Episode 13.5");
        assert!(!episode.has(ElementKind::Episode));
    }

    #[test]
    fn season_and_year_are_appended_to_the_title() {
        // v1 calls ExtendAnimeTitle exactly once per parse, so each case
        // starts from a fresh episode.
        let mut episode = Episode::new();
        episode.insert(ElementKind::Title, "Show");
        episode.insert(ElementKind::Season, "2");
        extend_anime_title(&mut episode);
        assert_eq!(episode.anime_title(), "Show Season 2");

        let mut episode = Episode::new();
        episode.insert(ElementKind::Title, "Show");
        episode.insert(ElementKind::Season, "2");
        episode.insert(ElementKind::Year, "2024");
        extend_anime_title(&mut episode);
        assert_eq!(episode.anime_title(), "Show Season 2 (2024)");
    }

    #[test]
    fn type_and_part_are_folded_in_for_sequels_only() {
        let mut episode = Episode::new();
        episode.insert(ElementKind::Title, "Show");
        episode.insert(ElementKind::Type, "TV");
        extend_anime_title(&mut episode);
        assert_eq!(episode.anime_title(), "Show", "first season is left alone");

        let mut episode = Episode::new();
        episode.insert(ElementKind::Title, "Show");
        episode.insert(ElementKind::Season, "2");
        episode.insert(ElementKind::Type, "TV");
        extend_anime_title(&mut episode);
        assert_eq!(episode.anime_title(), "Show Season 2 TV");

        let mut episode = Episode::new();
        episode.insert(ElementKind::Title, "Show");
        episode.insert(ElementKind::Season, "2");
        episode.insert(ElementKind::EpisodeTitle, "Part 2");
        extend_anime_title(&mut episode);
        assert_eq!(episode.anime_title(), "Show Season 2 Part 2");
        assert!(!episode.has(ElementKind::EpisodeTitle));
    }

    #[test]
    fn empty_titles_are_left_alone() {
        let mut episode = Episode::new();
        episode.insert(ElementKind::Season, "2");
        extend_anime_title(&mut episode);
        assert_eq!(episode.anime_title(), "");
    }

    #[test]
    fn title_comes_from_the_deepest_valid_directory() {
        let mut episode = Episode::new();
        episode.folder = "/library/Anime/Show Name".into();
        assert!(get_title_from_path(&mut episode, &[]));
        assert_eq!(episode.anime_title(), "Show Name");
    }

    #[test]
    fn season_directories_produce_a_season_and_a_parent_title() {
        let mut episode = Episode::new();
        episode.folder = "/library/Show/Season 2".into();
        assert!(get_title_from_path(&mut episode, &[]));
        assert_eq!(episode.anime_season(), 2);
        assert_eq!(episode.anime_title(), "Show Season 2");
    }

    #[test]
    fn generic_directory_names_stop_the_walk() {
        let mut episode = Episode::new();
        episode.folder = "/library/Show/EXTRAS".into();
        assert!(!get_title_from_path(&mut episode, &[]));
        assert_eq!(episode.anime_title(), "");
    }

    #[test]
    fn drive_letters_stop_the_walk() {
        let mut episode = Episode::new();
        episode.folder = r"C:\Season 2".into();
        assert!(!get_title_from_path(&mut episode, &[]));
        assert_eq!(episode.anime_title(), "");
    }

    #[test]
    fn library_folders_are_stripped_before_walking() {
        // Without the library folder "library" itself would become the
        // title, since the walk stops after two components.
        let mut episode = Episode::new();
        episode.folder = "/library/Season 2".into();
        assert!(!get_title_from_path(&mut episode, &["/library".into()]));
        assert_eq!(episode.anime_title(), "");

        let mut episode = Episode::new();
        episode.folder = "/library/Season 2".into();
        assert!(get_title_from_path(&mut episode, &[]));
        // The season directory is consumed first, so the walk continues up
        // to "library" and ExtendAnimeTitle appends the season again.
        assert_eq!(episode.anime_title(), "library Season 2");
        assert_eq!(episode.anime_season(), 2);
    }

    #[test]
    fn wrapped_directory_names_are_reparsed() {
        let mut episode = Episode::new();
        episode.folder = "/library/[Group] Show Name [1080p]".into();
        assert!(get_title_from_path(&mut episode, &[]));
        assert_eq!(episode.anime_title(), "Show Name");
    }

    #[test]
    fn leading_file_names_supply_an_episode_number() {
        let mut episode = Episode::new();
        episode.folder = "/library/Show".into();
        episode.set_file_name("01 - Title");
        assert!(get_title_from_path(&mut episode, &[]));
        assert_eq!(episode.anime_title(), "Show");
        assert_eq!(episode.episode_number(), 1);
    }

    #[test]
    fn path_helpers_match_v1() {
        let separator = std::path::MAIN_SEPARATOR;
        assert_eq!(path_only(r"C:\a\b\c.mkv"), r"C:\a\b\");
        assert_eq!(path_only("a/b/c.mkv"), "a/b/");
        assert_eq!(path_only("c.mkv"), "");
        assert_eq!(file_name_of(r"C:\a\b\c.mkv"), "c.mkv");
        assert_eq!(file_name_of("c.mkv"), "c.mkv");

        assert_eq!(
            join_path(r"C:\a\b", "c.mkv"),
            format!(r"C:\a\b{separator}c.mkv")
        );
        assert_eq!(join_path(r"C:\a\b\", "c.mkv"), r"C:\a\b\c.mkv");
        assert_eq!(join_path("/a/b", "c.mkv"), format!("/a/b{separator}c.mkv"));
        assert_eq!(join_path("/a/b/", "c.mkv"), "/a/b/c.mkv");
        assert_eq!(join_path("", "c.mkv"), "c.mkv");

        assert_eq!(strip_extension("Show - 01.mkv", "mkv"), "Show - 01");
        assert_eq!(strip_extension("Show.mkv", "MKV"), "Show.mkv");
        assert_eq!(strip_extension("Show", ""), "Show");
        assert_eq!(strip_extension(".mkv", "mkv"), "");
    }

    #[test]
    fn directory_strings_are_validated_like_v1() {
        assert!(is_invalid_string("C:"));
        assert!(is_invalid_string("Anime"));
        assert!(is_invalid_string("downloads"));
        assert!(is_invalid_string("tv"), "keywords count too");
        assert!(is_invalid_string("BD"));
        assert!(is_invalid_string("Season"));

        assert!(!is_invalid_string("Show Name"));
        assert!(!is_invalid_string("library"));
        assert!(!is_invalid_string("1080p"), "resolutions are not keywords");
        assert!(!is_invalid_string("mkv"), "extensions live elsewhere");
    }
}
