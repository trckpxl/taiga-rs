//! The parsed state of a media file (v1's `anime::Episode` plus the
//! `track/episode_util.cpp` helpers).
//!
//! An episode wraps the elements produced by `anitomy-ng` and adds the
//! identification state (`anime_id`, parent `folder`) that Taiga layers on
//! top of the parse result.

use anitomy_ng::{Element, ElementKind};

/// v1's `ToInt`: C `atoi` semantics - leading whitespace, an optional
/// sign, then digits, stopping at the first character that does not fit.
pub fn to_int(value: &str) -> i32 {
    let mut chars = value.trim_start().chars().peekable();
    let negative = match chars.peek() {
        Some('-') => {
            chars.next();
            true
        }
        Some('+') => {
            chars.next();
            false
        }
        _ => false,
    };

    let mut result: i32 = 0;
    for ch in chars.by_ref() {
        let Some(digit) = ch.to_digit(10) else {
            break;
        };
        result = result.saturating_mul(10).saturating_add(digit as i32);
        // Keep accumulating without overflowing; `atoi` itself has
        // undefined behaviour on overflow, saturating is the safe stand-in.
    }
    if negative { -result } else { result }
}

/// One episode's worth of recognition state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Episode {
    /// Set by [`crate::Engine::identify`] (or by an episode redirection
    /// during validation); `None` is v1's `ID_UNKNOWN`.
    pub anime_id: Option<String>,
    /// Directory the file was found in, when the path was parsed.
    pub folder: String,
    pub processed: bool,
    /// File name without its extension (v1's `kElementFileName`).
    ///
    /// `anitomy-ng` has no `FileName` element kind, so it is kept as a
    /// dedicated field instead of living in `elements`.
    file_name: String,
    elements: Vec<Element>,
}

impl Episode {
    pub fn new() -> Self {
        Self::default()
    }

    /// v1's `Episode::Clear`.
    pub fn clear(&mut self) {
        self.anime_id = None;
        self.elements.clear();
        self.file_name.clear();
        self.folder.clear();
        self.processed = false;
    }

    pub fn set_elements(&mut self, elements: Vec<Element>) {
        self.elements = elements;
    }

    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// Whether at least one element of `kind` exists (v1's
    /// `Elements::empty`).
    pub fn has(&self, kind: ElementKind) -> bool {
        self.elements.iter().any(|element| element.kind == kind)
    }

    /// First value of `kind`, or an empty string (v1's `Elements::get`).
    pub fn value(&self, kind: ElementKind) -> &str {
        self.elements
            .iter()
            .find(|element| element.kind == kind)
            .map_or("", |element| element.value.as_str())
    }

    /// All values of `kind`, in parse order (v1's `Elements::get_all`).
    pub fn values(&self, kind: ElementKind) -> impl DoubleEndedIterator<Item = &str> {
        self.elements
            .iter()
            .filter(move |element| element.kind == kind)
            .map(|element| element.value.as_str())
    }

    /// First value of `kind` parsed as an integer, or `default`
    /// (v1's `Episode::GetElementAsInt`).
    pub fn value_int(&self, kind: ElementKind, default: i32) -> i32 {
        if self.has(kind) {
            to_int(self.value(kind))
        } else {
            default
        }
    }

    /// First and last values of `kind` parsed as integers
    /// (v1's `Episode::GetElementAsRange`).
    pub fn value_range(&self, kind: ElementKind) -> (i32, i32) {
        let mut values = self.values(kind);
        match (values.next(), values.next_back()) {
            (Some(first), Some(last)) => (to_int(first), to_int(last)),
            (Some(first), None) => {
                let first = to_int(first);
                (first, first)
            }
            _ => (0, 0),
        }
    }

    /// All values of `kind` joined with spaces (v1's
    /// `Episode::GetElementsAsString`).
    pub fn values_joined(&self, kind: ElementKind) -> String {
        self.values(kind).collect::<Vec<_>>().join(" ")
    }

    /// Sets the value of `kind` (v1's `Elements::set`): the first existing
    /// value is overwritten in place, or a new element is appended when
    /// none exists.
    pub fn set(&mut self, kind: ElementKind, value: impl Into<String>) {
        let value = value.into();
        if let Some(element) = self
            .elements
            .iter_mut()
            .find(|element| element.kind == kind)
        {
            element.value = value;
        } else {
            self.insert(kind, value);
        }
    }

    /// Appends a value of `kind` (v1's `Elements::insert`).
    pub fn insert(&mut self, kind: ElementKind, value: impl Into<String>) {
        self.elements.push(Element {
            kind,
            value: value.into(),
            position: 0,
        });
    }

    /// Replaces a value of `kind` with its integer form.
    pub fn set_int(&mut self, kind: ElementKind, value: i32) {
        self.set(kind, value.to_string());
    }

    /// Removes every value of `kind` (v1's `Elements::erase`).
    pub fn remove(&mut self, kind: ElementKind) {
        self.elements.retain(|element| element.kind != kind);
    }

    // Typed accessors (v1's `Episode::` getters).

    pub fn anime_title(&self) -> &str {
        self.value(ElementKind::Title)
    }

    pub fn set_anime_title(&mut self, value: impl Into<String>) {
        self.set(ElementKind::Title, value);
    }

    /// Appends to the anime title (used by `ExtendAnimeTitle`).
    pub fn append_anime_title(&mut self, suffix: &str) {
        let mut title = self.anime_title().to_string();
        title.push_str(suffix);
        self.set_anime_title(title);
    }

    pub fn anime_season(&self) -> i32 {
        self.value_int(ElementKind::Season, 0)
    }

    pub fn set_anime_season(&mut self, value: i32) {
        self.set_int(ElementKind::Season, value);
    }

    pub fn anime_type(&self) -> &str {
        self.value(ElementKind::Type)
    }

    pub fn anime_year(&self) -> i32 {
        self.value_int(ElementKind::Year, 0)
    }

    pub fn episode_title(&self) -> &str {
        self.value(ElementKind::EpisodeTitle)
    }

    pub fn episode_number(&self) -> i32 {
        self.value_int(ElementKind::Episode, 0)
    }

    /// First and last episode numbers (v1's `episode_number_range`).
    pub fn episode_number_range(&self) -> (i32, i32) {
        self.value_range(ElementKind::Episode)
    }

    pub fn set_episode_number(&mut self, value: i32) {
        self.set_int(ElementKind::Episode, value);
    }

    /// v1's `Episode::set_episode_number_range`: erases the existing
    /// numbers and writes the range back, collapsing single episodes.
    pub fn set_episode_number_range(&mut self, range: (i32, i32)) {
        self.remove(ElementKind::Episode);
        self.insert(ElementKind::Episode, range.0.to_string());
        if range.1 > range.0 {
            self.insert(ElementKind::Episode, range.1.to_string());
        }
    }

    pub fn file_extension(&self) -> &str {
        self.value(ElementKind::FileExtension)
    }

    /// File name without extension (v1's `kElementFileName`); [`crate::parse`]
    /// fills it in from the input.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub fn set_file_name(&mut self, value: impl Into<String>) {
        self.file_name = value.into();
    }

    /// `file_name()` plus the extension (v1's
    /// `Episode::file_name_with_extension`).
    pub fn file_name_with_extension(&self) -> String {
        let name = &self.file_name;
        match self.file_extension() {
            "" => name.to_string(),
            extension => format!("{name}.{extension}"),
        }
    }

    pub fn release_version(&self) -> i32 {
        self.value_int(ElementKind::ReleaseVersion, 1)
    }

    pub fn volume_number(&self) -> i32 {
        self.value_int(ElementKind::Volume, 0)
    }

    pub fn volume_number_range(&self) -> (i32, i32) {
        self.value_range(ElementKind::Volume)
    }

    /// Whether the episode numbers form a proper range (v1's
    /// `IsEpisodeRange`).
    pub fn is_episode_range(&self) -> bool {
        if self.values(ElementKind::Episode).count() < 2 {
            return false;
        }
        let (low, high) = self.episode_number_range();
        high > low
    }
}

////////////////////////////////////////////////////////////////////////////////

/// v1's `anime::GetEpisodeHigh`.
pub fn episode_high(episode: &Episode) -> i32 {
    episode.episode_number_range().1
}

/// v1's `anime::GetEpisodeLow`.
pub fn episode_low(episode: &Episode) -> i32 {
    episode.episode_number_range().0
}

/// v1's `anime::GetEpisodeRange`: `"5"`, `"1-13"` or empty.
pub fn episode_range(episode: &Episode) -> String {
    range_to_string(
        episode.episode_number_range(),
        episode.has(ElementKind::Episode),
    )
}

/// v1's `anime::GetEpisodeRange` overload for a bare range.
pub fn range_to_string(range: (i32, i32), present: bool) -> String {
    if !present {
        return String::new();
    }
    if range.1 > range.0 {
        format!("{}-{}", range.0, range.1)
    } else {
        range.0.to_string()
    }
}

/// v1's `anime::GetVolumeRange`.
pub fn volume_range(episode: &Episode) -> String {
    let count = episode.values(ElementKind::Volume).count();
    if count > 1 {
        let (first, last) = episode.volume_number_range();
        if last > first {
            return format!("{first}-{last}");
        }
    }
    if count > 0 {
        return episode.volume_number().to_string();
    }
    String::new()
}

/// v1's `anime::GetVideoResolutionHeight`: extracts the vertical
/// resolution from strings like `1080p`, `1920x1080` or `1080`.
pub fn video_resolution_height(resolution: &str) -> i32 {
    // *###x###*
    if resolution.chars().count() > 6 {
        if let Some(position) = resolution.find('x') {
            let all_digits = resolution
                .chars()
                .enumerate()
                .all(|(index, ch)| index == position || ch.is_ascii_digit());
            if all_digits {
                return to_int(&resolution[position + 1..]);
            }
        }
    // *###p
    } else if resolution.chars().count() > 3 && resolution.ends_with('p') {
        let head = &resolution[..resolution.len() - 1];
        if head.chars().all(|ch| ch.is_ascii_digit()) {
            return to_int(head);
        }
    }

    // 1080, 720, 480
    if resolution.chars().all(|ch| ch.is_ascii_digit()) && !resolution.is_empty() {
        match to_int(resolution) {
            1080 | 720 | 480 => return to_int(resolution),
            _ => {}
        }
    }

    0
}

/// v1's `anime::NormalizeVideoResolution`: `1080` -> `1080p`, unknown
/// strings pass through unchanged.
pub fn normalize_video_resolution(resolution: &str) -> String {
    let height = video_resolution_height(resolution);
    if height > 0 {
        format!("{height}p")
    } else {
        resolution.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_int_behaves_like_atoi() {
        assert_eq!(to_int("13.5"), 13);
        assert_eq!(to_int("01"), 1);
        assert_eq!(to_int(""), 0);
        assert_eq!(to_int("abc"), 0);
        assert_eq!(to_int("  42 items"), 42);
        assert_eq!(to_int("-7"), -7);
        assert_eq!(to_int("+7"), 7);
        assert_eq!(to_int("999999999999"), i32::MAX);
    }

    #[test]
    fn element_accessors() {
        let elements = vec![
            Element {
                kind: ElementKind::Title,
                value: "Show Name".into(),
                position: 0,
            },
            Element {
                kind: ElementKind::Episode,
                value: "01".into(),
                position: 10,
            },
            Element {
                kind: ElementKind::Episode,
                value: "12".into(),
                position: 13,
            },
            Element {
                kind: ElementKind::FileExtension,
                value: "mkv".into(),
                position: 16,
            },
        ];
        let mut episode = Episode::new();
        episode.set_elements(elements);

        assert_eq!(episode.anime_title(), "Show Name");
        assert_eq!(episode.episode_number(), 1);
        assert_eq!(episode.episode_number_range(), (1, 12));
        assert!(episode.is_episode_range());
        assert_eq!(episode.file_extension(), "mkv");
        assert_eq!(episode.file_name(), "");
        assert!(episode.has(ElementKind::Episode));
        assert!(!episode.has(ElementKind::Season));
        assert_eq!(episode.value(ElementKind::Season), "");
        assert_eq!(episode.value_int(ElementKind::Season, 7), 7);
        assert_eq!(episode_range(&episode), "1-12");
    }

    #[test]
    fn single_episode_range_collapses() {
        let mut episode = Episode::new();
        episode.set_episode_number_range((5, 5));
        assert_eq!(episode.episode_number(), 5);
        assert_eq!(episode.values(ElementKind::Episode).count(), 1);
        assert!(!episode.is_episode_range());
        assert_eq!(episode_range(&episode), "5");

        episode.set_episode_number_range((1, 13));
        assert_eq!(episode.episode_number_range(), (1, 13));
        assert_eq!(episode_range(&episode), "1-13");
    }

    #[test]
    fn set_replaces_and_insert_appends() {
        let mut episode = Episode::new();
        episode.set(ElementKind::Title, "First");
        episode.set(ElementKind::Title, "Second");
        assert_eq!(episode.anime_title(), "Second");

        episode.insert(ElementKind::Title, "Third");
        assert_eq!(episode.values(ElementKind::Title).count(), 2);
        assert_eq!(episode.values_joined(ElementKind::Title), "Second Third");

        episode.remove(ElementKind::Title);
        assert_eq!(episode.anime_title(), "");
    }

    #[test]
    fn clear_resets_everything() {
        let mut episode = Episode::new();
        episode.anime_id = Some("16498".into());
        episode.folder = "/anime/show".into();
        episode.processed = true;
        episode.set_anime_title("Show");
        episode.clear();

        assert_eq!(episode.anime_id, None);
        assert_eq!(episode.folder, "");
        assert!(!episode.processed);
        assert_eq!(episode.anime_title(), "");
    }

    #[test]
    fn volume_range_formatting() {
        let mut episode = Episode::new();
        assert_eq!(volume_range(&episode), "");
        episode.insert(ElementKind::Volume, "1");
        assert_eq!(volume_range(&episode), "1");
        episode.insert(ElementKind::Volume, "3");
        assert_eq!(volume_range(&episode), "1-3");
    }

    #[test]
    fn video_resolution_extraction() {
        assert_eq!(video_resolution_height("1080p"), 1080);
        assert_eq!(video_resolution_height("720p"), 720);
        assert_eq!(video_resolution_height("1920x1080"), 1080);
        assert_eq!(video_resolution_height("1080"), 1080);
        assert_eq!(video_resolution_height("480"), 480);
        assert_eq!(video_resolution_height("1440"), 0);
        assert_eq!(video_resolution_height("hd"), 0);
        assert_eq!(normalize_video_resolution("1080"), "1080p");
        assert_eq!(normalize_video_resolution("weird"), "weird");
    }
}
