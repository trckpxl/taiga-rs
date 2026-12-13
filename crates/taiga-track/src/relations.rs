//! Anime relations (episode redirections between seasons), ported from
//! Taiga v1's `track/recognition_relations.cpp`.
//!
//! The data file is a plain-text list of rules such as
//! `12345:13-26 -> 67890:1-14`, one per line, grouped into `::meta` and
//! `::rules` sections. Each id group is a `|`-separated triple of
//! MyAnimeList, Kitsu and AniList ids; Kitsu is gone from this port, so
//! only the first (MyAnimeList) and third (AniList) slots are read, exactly
//! as v1 does for those two services.

use std::collections::BTreeMap;

use regex::Regex;
use taiga_core::ServiceId;

/// A source episode range mapped onto a destination anime and range.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Range {
    /// Destination anime id (v1's `Range::id`).
    id: String,
    /// Inclusive source range (`r0` in v1).
    source: (i32, i32),
    /// Inclusive destination range (`r1` in v1).
    destination: (i32, i32),
}

/// All redirections known for one source anime.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Relation {
    ranges: Vec<Range>,
}

impl Relation {
    fn add_range(&mut self, id: String, source: (i32, i32), destination: (i32, i32)) {
        self.ranges.push(Range {
            id,
            source,
            destination,
        });
    }

    /// v1's `Relation::FindRange`: finds the first range containing
    /// `episode_number` and works out where it lands on the destination.
    fn find_range(&self, episode_number: i32) -> Option<(&str, i32)> {
        for range in &self.ranges {
            let distance = episode_number - range.source.0;
            if distance < 0 || episode_number > range.source.1 {
                continue;
            }

            let mut destination = range.destination.0;
            // A single-episode destination is absolute; a range is relative.
            if range.destination.0 != range.destination.1 {
                destination += distance;
            }
            if destination <= range.destination.1 {
                return Some((range.id.as_str(), destination));
            }
        }
        None
    }
}

/// The parsed contents of the anime relations document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relations {
    service: ServiceId,
    map: BTreeMap<String, Relation>,
    /// `last_modified` from the `::meta` section (v1 stores it in settings
    /// and sends it back to the server as a cache validator).
    pub last_modified: String,
    /// `version` from the `::meta` section, kept for the UI to warn about
    /// a document newer than the application (v1 logs this).
    pub version: String,
}

impl Relations {
    pub fn new(service: ServiceId) -> Self {
        Self {
            service,
            ..Default::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The service whose id slots the rules are written in.
    pub fn service(&self) -> ServiceId {
        self.service
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Parses a whole relations document (v1's `Engine::ReadRelations`).
    ///
    /// Returns `true` when at least one rule was understood.
    pub fn load(&mut self, document: &str) -> bool {
        self.map.clear();
        self.last_modified.clear();
        self.version.clear();

        #[derive(PartialEq)]
        enum Section {
            Unknown,
            Meta,
            Rules,
        }
        let mut section = Section::Unknown;

        for raw_line in document.split('\n') {
            let line = raw_line.trim_matches(|ch| ch == '\r' || ch == ' ');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if let Some(name) = line.strip_prefix("::") {
                section = match name {
                    "meta" => Section::Meta,
                    "rules" => Section::Rules,
                    _ => Section::Unknown,
                };
                continue;
            }

            match section {
                Section::Meta => {
                    let line = line.trim_start_matches(['-', ' ']);
                    if let Some((name, value)) = split_meta(line) {
                        match name {
                            "version" => self.version = value.to_string(),
                            "last_modified" => self.last_modified = value.to_string(),
                            _ => {}
                        }
                    }
                }
                Section::Rules => {
                    let line = line.trim_start_matches(['-', ' ']);
                    self.parse_rule(line);
                }
                Section::Unknown => {}
            }
        }

        !self.map.is_empty()
    }

    /// v1's `ParseRule`: adds one redirection rule to the index.
    fn parse_rule(&mut self, rule: &str) -> bool {
        static PATTERN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            // `{ids}:{ep} -> {ids}:{ep}(!)?`
            Regex::new(
                r"\A((?:\d+|[?~])(?:\|(?:\d+|[?~]))*):(\d+)(?:-(\d+|\?))? -> ((?:\d+|[?~])(?:\|(?:\d+|[?~]))*):(\d+)(?:-(\d+|\?))?(!)?\z",
            )
            .expect("valid relations rule pattern")
        });

        let Some(captures) = pattern.captures(rule) else {
            return false;
        };

        let id0 = self.service_id(&captures[1]);
        if id0 == 0 {
            // The rule has no id for the current service; v1 still counts
            // the document as parsed.
            return true;
        }
        let source_range = range_from(&captures[2], captures.get(3));

        let mut id1 = self.service_id(&captures[4]);
        if id1 == 0 {
            id1 = id0;
        }
        let destination_range = range_from(&captures[5], captures.get(6));

        let source_id = id0.to_string();
        let destination_id = id1.to_string();

        self.map.entry(source_id).or_default().add_range(
            destination_id.clone(),
            source_range,
            destination_range,
        );

        // `!` also makes the destination anime redirect into itself, which
        // is how fansubs numbering a sequel by its predecessor are handled.
        if captures.get(7).is_some() {
            self.map
                .entry(destination_id.clone())
                .or_default()
                .add_range(destination_id, source_range, destination_range);
        }

        true
    }

    /// v1's `Engine::SearchEpisodeRedirection`.
    pub fn search_episode_redirection(
        &self,
        id: &str,
        range: (i32, i32),
    ) -> Option<(String, (i32, i32))> {
        let relation = self.map.get(id)?;

        let first = relation.find_range(range.0)?;
        let second = if range.0 != range.1 {
            let second = relation.find_range(range.1)?;
            if first.0 != second.0 {
                return None;
            }
            second
        } else {
            // v1 leaves the second result zeroed for single episodes.
            (first.0, 0)
        };

        Some((first.0.to_string(), (first.1, second.1)))
    }

    /// Reads the id at `index` out of a `|`-separated group, mapping the
    /// slot onto the current service (v1's `get_id`).
    fn service_id(&self, group: &str) -> i32 {
        let ids: Vec<&str> = group.split('|').collect();
        let index = match self.service {
            ServiceId::MyAnimeList => 0,
            // Slot 1 is Kitsu, which no longer exists; it reads as 0 and
            // the caller falls back to the MyAnimeList id, as before.
            ServiceId::AniList => 2,
        };
        ids.get(index).map_or(0, |id| crate::episode::to_int(id))
    }
}

/// Builds a `(first, second)` range from the two episode-number capture
/// groups (v1's `get_range`): a missing upper bound means a single
/// episode, and `?` means "all the rest".
fn range_from(first: &str, second: Option<regex::Match<'_>>) -> (i32, i32) {
    let first = crate::episode::to_int(first);
    let second = match second {
        Some(m) if m.as_str().chars().all(|ch| ch.is_ascii_digit()) => {
            crate::episode::to_int(m.as_str())
        }
        // v1 uses `INT_MAX` for the open-ended `?` bound.
        Some(_) => i32::MAX,
        None => first,
    };
    (first, second)
}

/// Splits `name: value` (v1's meta regex `([a-z_]+): (.+)`).
fn split_meta(line: &str) -> Option<(&str, &str)> {
    static PATTERN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r"\A([a-z_]+): (.+)\z").expect("valid meta pattern"));
    let captures = pattern.captures(line)?;
    Some((captures.get(1)?.as_str(), captures.get(2)?.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mal() -> Relations {
        Relations::new(ServiceId::MyAnimeList)
    }

    fn anilist() -> Relations {
        Relations::new(ServiceId::AniList)
    }

    #[test]
    fn parses_sections_and_metadata() {
        let mut relations = mal();
        assert!(relations.load(
            "# comment\n\
             ::meta\n\
             - version: 1.0.0\n\
             - last_modified: 2024-01-01\n\
             some_other: ignored\n\
             ::rules\n\
             - 1:1 -> 2:1\n"
        ));
        assert_eq!(relations.version, "1.0.0");
        assert_eq!(relations.last_modified, "2024-01-01");
        // Only the source anime gets an entry; `1:1 -> 2:1` has no `!`.
        assert_eq!(relations.len(), 1);
        assert!(!relations.is_empty());
    }

    #[test]
    fn empty_document_yields_no_rules() {
        let mut relations = mal();
        assert!(!relations.load("# nothing here\n::meta\n- version: 1.0.0\n"));
        assert!(relations.is_empty());
        assert_eq!(relations.len(), 0);
        assert_eq!(relations.version, "1.0.0");
    }

    #[test]
    fn single_episode_rule_maps_directly() {
        let mut relations = mal();
        assert!(relations.load("::rules\n100:13 -> 200:1\n"));
        assert_eq!(
            relations.search_episode_redirection("100", (13, 13)),
            Some((String::from("200"), (1, 0)))
        );
        // Episode 12 is before the range.
        assert_eq!(relations.search_episode_redirection("100", (12, 12)), None);
        // Unknown anime.
        assert_eq!(relations.search_episode_redirection("999", (13, 13)), None);
    }

    #[test]
    fn relative_ranges_shift_by_the_distance() {
        let mut relations = mal();
        assert!(relations.load("::rules\n100:13-26 -> 200:1-14\n"));
        assert_eq!(
            relations.search_episode_redirection("100", (13, 13)),
            Some((String::from("200"), (1, 0)))
        );
        assert_eq!(
            relations.search_episode_redirection("100", (20, 20)),
            Some((String::from("200"), (8, 0)))
        );
        assert_eq!(
            relations.search_episode_redirection("100", (27, 27)),
            None,
            "past the end of the destination range"
        );
    }

    #[test]
    fn single_destination_episode_is_absolute() {
        let mut relations = mal();
        assert!(relations.load("::rules\n100:13-26 -> 200:5\n"));
        // Any episode in the source range lands on the same destination.
        assert_eq!(
            relations.search_episode_redirection("100", (20, 20)),
            Some((String::from("200"), (5, 0)))
        );
    }

    #[test]
    fn episode_ranges_must_land_on_one_destination() {
        let mut relations = mal();
        assert!(relations.load(
            "::rules\n\
             100:13-18 -> 300:1-6\n\
             100:19-24 -> 400:1-6\n"
        ));
        assert_eq!(
            relations.search_episode_redirection("100", (13, 18)),
            Some((String::from("300"), (1, 6))),
            "both ends of the range are mapped"
        );
        // A range straddling both destinations is unusable.
        assert_eq!(relations.search_episode_redirection("100", (13, 24)), None);
        assert_eq!(
            relations.search_episode_redirection("100", (19, 24)),
            Some((String::from("400"), (1, 6)))
        );
    }

    #[test]
    fn bang_appends_a_self_rule() {
        let mut relations = mal();
        // The `!` makes the destination anime redirect to itself as well,
        // for releases that number the sequel with the predecessor's count.
        assert!(relations.load("::rules\n100:13-26 -> 200:1-14!\n"));
        assert_eq!(
            relations.search_episode_redirection("100", (13, 13)),
            Some((String::from("200"), (1, 0)))
        );
        assert_eq!(
            relations.search_episode_redirection("200", (20, 20)),
            Some((String::from("200"), (8, 0))),
            "anime 200 now carries its own source range"
        );
        assert_eq!(relations.search_episode_redirection("300", (1, 1)), None);
    }

    #[test]
    fn fallback_destination_is_the_source_anime() {
        let mut relations = mal();
        // No destination id at all: `?` reads as 0, so the rule targets the
        // source anime itself.
        assert!(relations.load("::rules\n100:13 -> ?:1\n"));
        assert_eq!(
            relations.search_episode_redirection("100", (13, 13)),
            Some((String::from("100"), (1, 0)))
        );
    }

    #[test]
    fn open_ended_ranges_run_to_i32_max() {
        let mut relations = mal();
        assert!(relations.load("::rules\n100:13-? -> 200:1-?\n"));
        assert_eq!(
            relations.search_episode_redirection("100", (13, 13)),
            Some((String::from("200"), (1, 0)))
        );
        assert_eq!(
            relations.search_episode_redirection("100", (999, 999)),
            Some((String::from("200"), (987, 0))),
            "`?` means the range is open-ended"
        );
    }

    #[test]
    fn ids_are_read_by_service_slot() {
        // Slot 0 is MyAnimeList, slot 1 is the removed Kitsu, slot 2 is
        // AniList.
        const RULES: &str = "::rules\n100|200|300:1 -> 400|500|600:1\n";

        let mut relations = mal();
        assert!(relations.load(RULES));
        assert_eq!(
            relations.search_episode_redirection("100", (1, 1)),
            Some((String::from("400"), (1, 0)))
        );

        let mut relations = anilist();
        assert!(relations.load(RULES));
        assert_eq!(
            relations.search_episode_redirection("300", (1, 1)),
            Some((String::from("600"), (1, 0)))
        );
    }

    #[test]
    fn short_id_groups_fall_back_to_the_first_slot() {
        // AniList has nothing to read at index 2 of a two-slot group, so
        // the destination falls back to the source id, exactly like v1.
        let mut relations = anilist();
        assert!(relations.load("::rules\n100|200|300:1 -> 400|500:1\n"));
        assert_eq!(
            relations.search_episode_redirection("300", (1, 1)),
            Some((String::from("300"), (1, 0)))
        );
    }

    #[test]
    fn unreadable_source_ids_add_nothing() {
        // A single-slot group has no AniList id, so the rule is skipped.
        let mut relations = anilist();
        assert!(!relations.load("::rules\n300:1 -> 400|500|600:1\n"));
        assert!(relations.is_empty());
    }

    #[test]
    fn malformed_rules_are_ignored() {
        let mut relations = mal();
        assert!(!relations.load(
            "::rules\n\
             not a rule\n\
             100:1 -> 200\n\
             100 1 -> 200 1\n"
        ));
        assert!(relations.is_empty());
    }

    #[test]
    fn meta_split_requires_a_lower_case_name() {
        assert_eq!(
            split_meta("last_modified: 2024-01-01"),
            Some(("last_modified", "2024-01-01"))
        );
        assert_eq!(split_meta("Version: 1.0.0"), None);
        assert_eq!(split_meta("version"), None);
        assert_eq!(split_meta("version: "), None);
    }
}
