//! Directory scanning, ported from Taiga v1's `track/scanner.cpp` and
//! `base/file_search.cpp`.
//!
//! The walk itself ([`FileSearch`]) is a faithful port of v1's
//! `base::FileSearch::Search`: every entry of a directory is reported
//! before the search descends into its subdirectories, subdirectories come
//! out in lexicographic order, hidden and system files are skipped, and
//! the first callback that reports success stops the search.
//!
//! [`Scanner`] layers recognition on top: every file is parsed with
//! Anitomy, identified against the engine, and its episode numbers are
//! recorded as available; every directory is matched against titles only.

use std::fs;
use std::path::Path;

use taiga_core::is_valid_episode_number;

use crate::engine::Engine;
use crate::episode::{Episode, episode_high, episode_low};
use crate::parse::{ParseOptions, join_path, parse, path_only};
use crate::validate::{MatchOptions, is_valid_anime_type, is_valid_file_extension};

/// v1's `base::FileSearchOptions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSearchOptions {
    /// v1's `log_errors`. There is no logger here, so the flag only exists
    /// to keep the option set compatible with v1.
    pub log_errors: bool,
    /// Do not hand directories to the callback.
    pub skip_directories: bool,
    /// Do not hand files to the callback.
    pub skip_files: bool,
    /// Do not descend into subdirectories.
    pub skip_subdirectories: bool,
    /// Files smaller than this many bytes are ignored.
    pub min_file_size: u64,
}

impl Default for FileSearchOptions {
    fn default() -> Self {
        Self {
            log_errors: true,
            skip_directories: false,
            skip_files: false,
            skip_subdirectories: false,
            min_file_size: 0,
        }
    }
}

/// v1's `base::FileSearchResult`, minus the `WIN32_FIND_DATA` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSearchResult {
    /// Directory being enumerated, as given to the search.
    pub root: String,
    /// Name of the entry inside `root`.
    pub name: String,
}

impl FileSearchResult {
    /// `root` + `name` (v1's `AddTrailingSlash(root) + name`).
    pub fn path(&self) -> String {
        join_path(&self.root, &self.name)
    }
}

/// What a directory entry turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Directory,
    File,
}

/// v1's `base::FileSearch`.
#[derive(Debug, Clone, Default)]
pub struct FileSearch {
    pub options: FileSearchOptions,
}

impl FileSearch {
    /// v1's `FileSearch::Search`: enumerates `root`, then each collected
    /// subdirectory in lexicographic order, stopping as soon as a callback
    /// returns `true`.
    pub fn search(
        &self,
        root: &str,
        on_directory: &mut dyn FnMut(&FileSearchResult) -> bool,
        on_file: &mut dyn FnMut(&FileSearchResult) -> bool,
    ) -> bool {
        walk(root, &self.options, &mut |result, kind| match kind {
            EntryKind::Directory => on_directory(result),
            EntryKind::File => on_file(result),
        })
    }
}

/// The actual traversal.
///
/// Deviation from v1: entries are sorted by name before being reported.
/// v1 relies on whatever order `FindFirstFile` produces, which makes a
/// scan's progress (and which of several matching files wins) depend on
/// the file system.
fn walk(
    root: &str,
    options: &FileSearchOptions,
    on_entry: &mut dyn FnMut(&FileSearchResult, EntryKind) -> bool,
) -> bool {
    if root.is_empty() {
        return false;
    }
    if options.skip_directories && options.skip_files {
        return false;
    }

    let Ok(read_dir) = fs::read_dir(root) else {
        return false;
    };

    let mut entries: Vec<(String, bool, fs::Metadata)> = Vec::new();
    for entry in read_dir.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == "." || name == ".." {
            continue; // v1's `IsValidDirectory`
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // v1 sees a reparse point as the directory it points at, because
        // `FindFirstFile` reports `FILE_ATTRIBUTE_DIRECTORY` for it.
        let is_directory = file_type.is_dir()
            || (file_type.is_symlink()
                && fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_dir()));
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        entries.push((name, is_directory, metadata));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    let mut subdirectories: Vec<String> = Vec::new();

    for (name, is_directory, metadata) in &entries {
        if is_hidden_or_system(metadata, name) {
            continue;
        }

        let result = FileSearchResult {
            root: root.to_owned(),
            name: name.clone(),
        };

        if *is_directory {
            if !options.skip_directories && on_entry(&result, EntryKind::Directory) {
                return true;
            }
            if !options.skip_subdirectories {
                subdirectories.push(result.path());
            }
        } else {
            if options.skip_files {
                continue;
            }
            if metadata.len() < options.min_file_size {
                continue;
            }
            if on_entry(&result, EntryKind::File) {
                return true;
            }
        }
    }

    for subdirectory in subdirectories {
        if walk(&subdirectory, options, on_entry) {
            return true;
        }
    }

    false
}

/// v1's `IsHiddenFile` / `IsSystemFile`, which read Windows attributes.
///
/// The leading dot stands in for them everywhere else, since that is the
/// only convention other platforms have.
#[cfg(windows)]
fn is_hidden_or_system(metadata: &fs::Metadata, _name: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

    metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn is_hidden_or_system(_metadata: &fs::Metadata, name: &str) -> bool {
    name.starts_with('.')
}

////////////////////////////////////////////////////////////////////////////////
// Scanner

/// A scan target: which anime and which episode to look for (v1's
/// `Scanner::set_anime_id` + `set_episode_number`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanTarget {
    /// Anime to look for. `None` scans without favouring any entry, which
    /// is v1's `ID_UNKNOWN`.
    pub anime_id: Option<String>,
    /// Episode to look for; `0` asks whether every episode is there
    /// instead of looking for a particular one.
    pub episode_number: i32,
}

impl ScanTarget {
    /// A scan without a target.
    pub fn all() -> Self {
        Self::default()
    }

    /// A scan for a specific anime and episode.
    pub fn episode(anime_id: impl Into<String>, episode_number: i32) -> Self {
        Self {
            anime_id: Some(anime_id.into()),
            episode_number,
        }
    }
}

/// What a scan turned up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanResult {
    /// Whether the target was found.
    pub found: bool,
    /// Path of the entry that satisfied the target.
    pub path_found: String,
}

/// v1's `track::Scanner`: a [`FileSearch`] that recognises what it sees.
#[derive(Debug)]
pub struct Scanner<'a> {
    /// v1's inherited `FileSearch::options`.
    pub options: FileSearchOptions,
    engine: &'a mut Engine,
    anime_id: Option<String>,
    episode_number: i32,
    path_found: String,
    episode: Episode,
}

impl<'a> Scanner<'a> {
    pub fn new(engine: &'a mut Engine) -> Self {
        Self {
            options: FileSearchOptions::default(),
            engine,
            anime_id: None,
            episode_number: 0,
            path_found: String::new(),
            episode: Episode::new(),
        }
    }

    /// v1's `Scanner::set_anime_id`; `None` is v1's `ID_UNKNOWN`.
    pub fn set_anime_id(&mut self, anime_id: Option<String>) {
        self.anime_id = anime_id;
    }

    /// v1's `Scanner::set_episode_number`.
    pub fn set_episode_number(&mut self, episode_number: i32) {
        self.episode_number = episode_number;
    }

    /// v1's `Scanner::set_path_found`.
    pub fn set_path_found(&mut self, path_found: impl Into<String>) {
        self.path_found = path_found.into();
    }

    /// Path of the entry that satisfied the target (v1's
    /// `Scanner::path_found`).
    pub fn path_found(&self) -> &str {
        &self.path_found
    }

    /// The most recently parsed file (v1's `Scanner::episode_`).
    pub fn episode(&self) -> &Episode {
        &self.episode
    }

    /// v1's `Scanner::Search`.
    pub fn search(&mut self, root: &str) -> bool {
        let options = self.options.clone();
        walk(root, &options, &mut |result, kind| match kind {
            EntryKind::Directory => self.on_directory(result),
            EntryKind::File => self.on_file(result),
        })
    }

    /// v1's `Scanner::OnDirectory`: directory names are only matched
    /// against titles, never validated, and a match claims the folder for
    /// the anime that does not have one yet.
    fn on_directory(&mut self, result: &FileSearchResult) -> bool {
        if !parse(&result.name, ParseOptions::directory(), &mut self.episode) {
            return false;
        }

        let match_options = MatchOptions::for_directories();
        let identified = self
            .engine
            .identify(&mut self.episode, false, match_options);

        let Some(anime_id) = identified else {
            return false;
        };
        if !is_valid_anime_type(&self.episode) {
            return false;
        }

        if self.engine.folder(&anime_id).is_none() {
            self.engine.set_folder(&anime_id, result.path());
        }

        if self.anime_id.as_deref() == Some(anime_id.as_str()) {
            self.path_found = result.path();
            if self.options.skip_files {
                return true;
            }
        }

        false
    }

    /// v1's `Scanner::OnFile`: identifies the file and records every
    /// episode number in its range as available.
    fn on_file(&mut self, result: &FileSearchResult) -> bool {
        let path = result.path();

        if !parse(&path, ParseOptions::file(), &mut self.episode) {
            return false;
        }

        let match_options = MatchOptions::for_files();
        let identified = self
            .engine
            .identify(&mut self.episode, false, match_options);

        let Some(anime_id) = identified else {
            return false;
        };
        if !is_valid_anime_type(&self.episode) || !is_valid_file_extension(&self.episode) {
            return false;
        }

        let episode_count = self
            .engine
            .anime()
            .get(&anime_id)
            .map_or(0, |anime| anime.episode_count);

        let upper_bound = episode_high(&self.episode);
        let lower_bound = episode_low(&self.episode);

        if !is_valid_episode_number(upper_bound, episode_count)
            || !is_valid_episode_number(lower_bound, episode_count)
        {
            return false;
        }

        for episode in lower_bound..=upper_bound {
            self.engine
                .set_episode_available(&anime_id, episode, path.clone());
        }

        if self.anime_id.as_deref() == Some(anime_id.as_str()) {
            // Check if we've found the episode we were looking for.
            if self.episode_number > 0
                && self.episode_number >= lower_bound
                && self.episode_number <= upper_bound
            {
                self.path_found = path;
                return true;
            }
            // Check if all episodes are available.
            if self.episode_number == 0 && self.engine.all_episodes_available(&anime_id) {
                return true;
            }
        }

        false
    }
}

////////////////////////////////////////////////////////////////////////////////
// Scan entry points

/// Whether a library folder can be searched (v1's `FolderExists`; a
/// missing one usually means a disconnected external drive).
pub fn folder_exists(folder: &str) -> bool {
    Path::new(folder).is_dir()
}

/// v1's `anime::ValidateFolder` for every entry of the database: a folder
/// that no longer exists is dropped, along with its episodes.
pub fn validate_folders(engine: &mut Engine) {
    let ids: Vec<String> = engine.anime().keys().cloned().collect();
    for id in ids {
        engine.validate_folder(&id);
    }
}

/// v1's `ScanAvailableEpisodes(silent, anime_id, episode_number)`.
///
/// Validates every recorded folder first, then searches the anime's own
/// folder, the directory of the next episode to watch, and finally the
/// library roots.
///
/// v1's `silent` flag only drives progress UI, which does not exist here,
/// and its `min_file_size` comes from the library settings.
pub fn scan_available_episodes(
    engine: &mut Engine,
    target: &ScanTarget,
    min_file_size: u64,
) -> ScanResult {
    validate_folders(engine);

    let own_folder = target
        .anime_id
        .as_deref()
        .and_then(|id| engine.folder(id))
        .filter(|folder| !folder.is_empty())
        .map(str::to_owned);

    // v1's `GetNextEpisodePath()`: the file of the episode right after the
    // one the user has watched.
    let next_episode_path = target.anime_id.as_deref().and_then(|id| {
        let next_episode = engine.watched_episode(id) + 1;
        engine
            .episode_path(id, next_episode as i32)
            .map(str::to_owned)
    });

    let library_folders = engine.library_folders().to_vec();

    let mut scanner = Scanner::new(engine);
    scanner.options.min_file_size = min_file_size;
    scanner.set_anime_id(target.anime_id.clone());
    scanner.set_episode_number(target.episode_number);
    scanner.set_path_found(String::new());

    let mut found = false;

    // Search the anime folder for available episodes.
    if let Some(folder) = &own_folder {
        scanner.options.skip_directories = true;
        scanner.options.skip_files = false;
        scanner.options.skip_subdirectories = false;
        found = scanner.search(folder);
    }

    // Search the cached episode path.
    if !found && let Some(next_episode_path) = next_episode_path {
        let directory = path_only(&next_episode_path);
        if Some(directory.as_str()) != own_folder.as_deref() {
            scanner.options.skip_directories = true;
            scanner.options.skip_files = false;
            scanner.options.skip_subdirectories = true;
            found = scanner.search(&directory);
        }
    }

    // Search library folders for available episodes.
    if !found {
        for folder in &library_folders {
            if !folder_exists(folder) {
                continue;
            }
            scanner.options.skip_directories = own_folder.is_some();
            scanner.options.skip_files = false;
            scanner.options.skip_subdirectories = false;
            if scanner.search(folder) {
                found = true;
                break;
            }
        }
    }

    ScanResult {
        found,
        path_found: scanner.path_found().to_owned(),
    }
}

/// v1's `ScanAvailableEpisodesQuick`: visits every anime's own folder,
/// newest id first, without falling back to the library roots.
pub fn scan_available_episodes_quick(
    engine: &mut Engine,
    anime_id: Option<&str>,
    min_file_size: u64,
) -> ScanResult {
    let mut ids: Vec<String> = engine.anime().keys().cloned().collect();
    ids.reverse(); // v1 walks `items` backwards

    let folders: Vec<(String, String)> = ids
        .into_iter()
        .filter(|id| anime_id.is_none_or(|target| target == id))
        .filter_map(|id| {
            let folder = engine.folder(&id)?.to_owned();
            folder_exists(&folder).then_some((id, folder))
        })
        .collect();

    let mut scanner = Scanner::new(engine);
    scanner.options.min_file_size = min_file_size;
    scanner.options.skip_directories = true;
    scanner.options.skip_files = false;
    scanner.options.skip_subdirectories = false;

    let mut result = ScanResult::default();
    for (id, folder) in folders {
        scanner.set_anime_id(Some(id));
        scanner.set_episode_number(0);
        if scanner.search(&folder) {
            result.found = true;
            result.path_found = scanner.path_found().to_owned();
        }
    }

    result
}

/// Convenience wrapper for a scan of everything in the library.
pub fn scan_library(engine: &mut Engine, min_file_size: u64) -> ScanResult {
    scan_available_episodes(engine, &ScanTarget::all(), min_file_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use taiga_core::{Anime, SeriesStatus, SeriesType, ServiceId};

    fn anime(id: &str, title: &str) -> Anime {
        Anime {
            ids: [(ServiceId::MyAnimeList, id.to_string())].into(),
            title: title.to_string(),
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::FinishedAiring,
            date_start: Some("2009-04-05".into()),
            episode_count: 3,
            ..Default::default()
        }
    }

    fn engine() -> Engine {
        Engine::new(
            ServiceId::MyAnimeList,
            &[anime("1", "Sample Show"), anime("2", "Other Show")],
        )
    }

    /// Builds a small tree:
    /// ```text
    /// root/
    ///   Sample Show - 01.mkv
    ///   Sample Show - 02.mkv
    ///   notes.txt
    ///   Sample Show/
    ///     Sample Show - 03.mkv
    /// ```
    fn tree(root: &Path) {
        fs::create_dir_all(root.join("Sample Show")).unwrap();
        fs::write(root.join("Sample Show - 01.mkv"), vec![0u8; 16]).unwrap();
        fs::write(root.join("Sample Show - 02.mkv"), vec![0u8; 16]).unwrap();
        fs::write(root.join("notes.txt"), b"hi").unwrap();
        fs::write(
            root.join("Sample Show").join("Sample Show - 03.mkv"),
            vec![0u8; 16],
        )
        .unwrap();
    }

    /// Names of every entry the walk reports, in order.
    fn visited_names(root: &Path) -> Vec<String> {
        let names = std::cell::RefCell::new(Vec::new());
        let search = FileSearch::default();
        search.search(
            root.to_str().unwrap(),
            &mut |result| {
                names.borrow_mut().push(result.name.clone());
                false
            },
            &mut |result| {
                names.borrow_mut().push(result.name.clone());
                false
            },
        );
        names.into_inner()
    }

    #[test]
    fn walk_reports_a_level_before_descending_into_it() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());

        assert_eq!(
            visited_names(temp.path()),
            [
                "Sample Show",
                "Sample Show - 01.mkv",
                "Sample Show - 02.mkv",
                "notes.txt",
                "Sample Show - 03.mkv",
            ]
        );
    }

    #[test]
    fn a_missing_directory_is_not_a_search() {
        let search = FileSearch::default();
        let called = std::cell::Cell::new(0);
        assert!(!search.search(
            r"C:\this\path\does\not\exist",
            &mut |_| {
                called.set(called.get() + 1);
                false
            },
            &mut |_| {
                called.set(called.get() + 1);
                false
            },
        ));
        assert_eq!(called.get(), 0);
        assert!(!search.search("", &mut |_| false, &mut |_| false));
    }

    #[test]
    fn skipping_both_kinds_of_entry_stops_the_search() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());

        let mut search = FileSearch::default();
        search.options.skip_directories = true;
        search.options.skip_files = true;

        let called = std::cell::Cell::new(0);
        search.search(
            temp.path().to_str().unwrap(),
            &mut |_| {
                called.set(called.get() + 1);
                false
            },
            &mut |_| {
                called.set(called.get() + 1);
                false
            },
        );
        assert_eq!(called.get(), 0);
    }

    #[test]
    fn a_callback_that_reports_success_stops_the_walk() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());

        let search = FileSearch::default();
        let mut visited = Vec::new();
        let stopped = search.search(
            temp.path().to_str().unwrap(),
            &mut |_| false,
            &mut |result| {
                visited.push(result.name.clone());
                result.name.ends_with("02.mkv")
            },
        );

        assert!(stopped);
        assert_eq!(visited, ["Sample Show - 01.mkv", "Sample Show - 02.mkv"]);
    }

    #[test]
    fn small_files_are_ignored() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());

        let mut search = FileSearch::default();
        search.options.min_file_size = 8;

        let mut files = Vec::new();
        search.search(
            temp.path().to_str().unwrap(),
            &mut |_| false,
            &mut |result| {
                files.push(result.name.clone());
                false
            },
        );

        assert_eq!(
            files,
            [
                "Sample Show - 01.mkv",
                "Sample Show - 02.mkv",
                "Sample Show - 03.mkv"
            ]
        );
    }

    #[test]
    #[cfg(unix)]
    fn dot_directories_are_skipped_on_unix() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        fs::create_dir_all(temp.path().join(".hidden")).unwrap();
        fs::write(
            temp.path().join(".hidden").join("Sample Show - 09.mkv"),
            vec![0u8; 16],
        )
        .unwrap();

        let names = visited_names(temp.path());
        assert!(!names.iter().any(|name| name.starts_with('.')), "{names:?}");
    }

    #[test]
    #[cfg(windows)]
    fn a_leading_dot_is_not_the_hidden_attribute() {
        // v1 checks `FILE_ATTRIBUTE_HIDDEN`, which a plain ".hidden"
        // directory does not carry, so it is visited on Windows too.
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        fs::create_dir_all(temp.path().join(".hidden")).unwrap();

        let names = visited_names(temp.path());
        assert!(names.contains(&".hidden".to_string()), "{names:?}");
    }

    #[test]
    fn scanner_records_availability_for_every_episode_in_range() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        let mut engine = engine();

        let mut scanner = Scanner::new(&mut engine);
        scanner.set_anime_id(Some("1".to_string()));
        scanner.set_episode_number(3);
        assert!(scanner.search(temp.path().to_str().unwrap()));

        assert!(engine.is_episode_available("1", 1));
        assert!(engine.is_episode_available("1", 2));
        assert!(engine.is_episode_available("1", 3));
        assert_eq!(engine.available_episode_count("1"), 3);
        assert_eq!(
            engine
                .episode_path("1", 1)
                .map(|path| path.rsplit(['/', '\\']).next().unwrap()),
            Some("Sample Show - 01.mkv")
        );

        // The directory named after the anime claimed its own folder.
        assert_eq!(
            engine
                .folder("1")
                .map(|path| path.rsplit(['/', '\\']).next().unwrap()),
            Some("Sample Show")
        );
        assert!(engine.folder("2").is_none());
    }

    #[test]
    fn scanner_stops_when_the_target_episode_turns_up() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        let mut engine = engine();

        let mut scanner = Scanner::new(&mut engine);
        scanner.set_anime_id(Some("1".to_string()));
        scanner.set_episode_number(2);

        assert!(scanner.search(temp.path().to_str().unwrap()));
        assert!(scanner.path_found().ends_with("Sample Show - 02.mkv"));
        // Episode 3 was never reached.
        assert!(!engine.is_episode_available("1", 3));
    }

    #[test]
    fn scanner_ignores_files_it_cannot_identify() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("notes.txt"), b"nothing here").unwrap();
        let mut engine = engine();

        let mut scanner = Scanner::new(&mut engine);
        assert!(!scanner.search(temp.path().to_str().unwrap()));
        assert!(scanner.path_found().is_empty());
        assert_eq!(engine.available_episode_count("1"), 0);
    }

    #[test]
    fn scan_available_episodes_uses_the_anime_folder_first() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Sample Show");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Sample Show - 01.mkv"), vec![0u8; 16]).unwrap();

        let mut engine = engine();
        engine.set_folder("1", folder.to_str().unwrap());

        let result = scan_available_episodes(&mut engine, &ScanTarget::episode("1", 1), 0);
        assert!(result.found);
        assert!(result.path_found.ends_with("Sample Show - 01.mkv"));
        assert!(engine.is_episode_available("1", 1));
    }

    #[test]
    fn scan_available_episodes_falls_back_to_the_library() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        let mut engine = engine();
        engine.set_library_folders(vec![temp.path().to_str().unwrap().to_owned()]);

        // No folder of its own: the library root is searched instead.
        let result = scan_available_episodes(&mut engine, &ScanTarget::episode("1", 1), 0);
        assert!(result.found);
        assert!(result.path_found.ends_with("Sample Show - 01.mkv"));
        assert!(engine.is_episode_available("1", 1));
    }

    #[test]
    fn a_scan_for_the_wrong_anime_comes_up_empty() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        let mut engine = engine();
        engine.set_library_folders(vec![temp.path().to_str().unwrap().to_owned()]);

        let result = scan_available_episodes(&mut engine, &ScanTarget::episode("2", 1), 0);
        assert!(!result.found);
        assert!(result.path_found.is_empty());
        assert_eq!(engine.available_episode_count("2"), 0);
        assert!(
            engine.available_episode_count("1") > 0,
            "the rest still scans"
        );
    }

    #[test]
    fn the_next_episode_directory_is_searched_when_there_is_no_folder() {
        let temp = tempfile::tempdir().unwrap();
        let elsewhere = temp.path().join("Elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let episode_path = elsewhere.join("Sample Show - 01.mkv");
        fs::write(&episode_path, vec![0u8; 16]).unwrap();

        let mut engine = engine();
        engine.set_episode_available("1", 1, episode_path.to_str().unwrap());
        engine.set_watched("1", 0);
        // No library folders either: only the cached path is left.

        let result = scan_available_episodes(&mut engine, &ScanTarget::episode("1", 1), 0);
        assert!(result.found, "{result:?}");
        assert!(result.path_found.ends_with("Sample Show - 01.mkv"));
    }

    #[test]
    fn stale_folders_are_dropped() {
        let temp = tempfile::tempdir().unwrap();
        let mut engine = engine();
        engine.set_folder("1", temp.path().join("gone").to_str().unwrap());
        engine.set_episode_available("1", 1, "01.mkv");

        assert!(!engine.validate_folder("1"));
        assert_eq!(engine.folder("1"), None);
        assert_eq!(engine.available_episode_count("1"), 0);

        engine.set_folder("1", temp.path().to_str().unwrap());
        assert!(engine.validate_folder("1"));

        // An anime without a folder is not "invalid", just unconfigured.
        validate_folders(&mut engine);
        assert_eq!(engine.folder("1"), Some(temp.path().to_str().unwrap()));
    }

    #[test]
    fn quick_scan_only_visits_recorded_folders() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Sample Show");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Sample Show - 01.mkv"), vec![0u8; 16]).unwrap();

        let mut engine = engine();
        engine.set_folder("1", folder.to_str().unwrap());
        // A library root that would also match, if it were consulted.
        engine.set_library_folders(vec![temp.path().to_str().unwrap().to_owned()]);

        let result = scan_available_episodes_quick(&mut engine, None, 0);
        assert!(result.found, "the recorded folder is enough");
        assert!(engine.is_episode_available("1", 1));
        assert_eq!(engine.available_episode_count("1"), 1);

        // A target that has no folder is skipped entirely.
        engine.clear_available("1");
        let result = scan_available_episodes_quick(&mut engine, Some("2"), 0);
        assert!(!result.found);
        assert_eq!(engine.available_episode_count("1"), 0);
    }

    #[test]
    fn path_helpers_join_like_v1() {
        // v1's `AddTrailingSlash` appends the platform separator, unless
        // one is already there.
        let separator = std::path::MAIN_SEPARATOR;
        assert_eq!(join_path(r"C:\anime\", "Show"), r"C:\anime\Show");
        assert_eq!(join_path("/anime/", "Show"), "/anime/Show");
        assert_eq!(
            join_path(r"C:\anime", "Show"),
            format!(r"C:\anime{separator}Show")
        );
        assert_eq!(
            join_path("/anime", "Show"),
            format!("/anime{separator}Show")
        );
        assert_eq!(join_path("", "Show"), "Show");
    }

    #[test]
    fn the_scanner_keeps_the_last_episode_it_parsed() {
        let temp = tempfile::tempdir().unwrap();
        tree(temp.path());
        let mut engine = engine();

        let mut scanner = Scanner::new(&mut engine);
        scanner.search(temp.path().to_str().unwrap());

        assert_eq!(scanner.episode().anime_title(), "Sample Show");
        assert_eq!(scanner.episode().episode_number(), 3, "the last file");
    }
}
