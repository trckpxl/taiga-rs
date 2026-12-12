//! Importer for Taiga v1's XML data files.
//!
//! v1 stores everything as XML:
//!
//! ```text
//! <data dir>/
//! ├── db/anime.xml                    # anime metadata cache
//! └── user/<username>@<service>/
//!     ├── anime.xml                   # the account's library
//!     └── history.xml                 # watch history + pending sync queue
//! ```
//!
//! Two quirks of the v1 format are handled here:
//!
//! 1. **Multiple root elements.** Each file starts with `<?xml …?>` followed
//!    by `<meta>` *and* a second top-level node (`<database>`, `<library>` or
//!    `<history>`). That is not well-formed XML, so the content is wrapped in
//!    a synthetic `<taiga_v1>` root before parsing.
//! 2. **Dates.** Unset dates are written as `0000-00-00`; they are imported
//!    as `None`.

use std::collections::BTreeMap;
use std::path::Path;

use roxmltree::Node;
use taiga_core::{
    AgeRating, Anime, HistoryItem, LibraryEntry, MyStatus, QueueItem, QueueMode, SeriesStatus,
    SeriesType, ServiceId,
};

use crate::database::Database;
use crate::error::{Error, Result};

/// What a single import run produced.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    /// Anime cache entries read from `db/anime.xml`.
    pub anime: usize,
    /// Library entries imported across all accounts.
    pub library: usize,
    /// History items imported across all accounts.
    pub history: usize,
    /// Pending sync-queue items imported across all accounts.
    pub queue: usize,
    /// Files that were missing or could not be parsed.
    pub skipped_files: usize,
}

/// Imports an entire v1 data directory (the folder that contains `db/` and
/// `user/`) into `db`.
///
/// Missing files are skipped and counted in [`ImportReport::skipped_files`];
/// malformed files are reported as [`Error::Xml`].
pub fn import_v1_directory(db: &Database, data_dir: &Path) -> Result<ImportReport> {
    let mut report = ImportReport::default();

    // 1. Anime metadata cache.
    let cache_path = data_dir.join("db").join("anime.xml");
    if cache_path.is_file() {
        let xml = std::fs::read_to_string(&cache_path)?;
        let anime = parse_anime_database(&xml)?;
        for entry in &anime {
            db.upsert_anime(entry)?;
        }
        report.anime = anime.len();
    } else {
        report.skipped_files += 1;
    }

    // 2. Per-account libraries and histories.
    let user_dir = data_dir.join("user");
    if user_dir.is_dir() {
        let mut accounts: Vec<_> = std::fs::read_dir(&user_dir)?
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_dir())
            .collect();
        accounts.sort_by_key(|entry| entry.file_name());

        for account_dir in accounts {
            let dir_name = account_dir.file_name().to_string_lossy().into_owned();
            let Some((username, service)) = parse_account_dir(&dir_name) else {
                report.skipped_files += 1;
                continue;
            };

            let path = account_dir.path().join("anime.xml");
            if path.is_file() {
                let xml = std::fs::read_to_string(&path)?;
                for entry in parse_library(&xml, service)? {
                    db.upsert_library(username, &entry)?;
                    report.library += 1;
                }
            } else {
                report.skipped_files += 1;
            }

            let path = account_dir.path().join("history.xml");
            if path.is_file() {
                let xml = std::fs::read_to_string(&path)?;
                let (history, queue) = parse_history(&xml, service)?;
                for item in &history {
                    db.insert_history(username, item)?;
                    report.history += 1;
                }
                for item in &queue {
                    db.insert_queue_item(username, item)?;
                    report.queue += 1;
                }
            } else {
                report.skipped_files += 1;
            }
        }
    }

    Ok(report)
}

/// Parses `db/anime.xml` into domain entries.
pub fn parse_anime_database(xml: &str) -> Result<Vec<Anime>> {
    let wrapped = wrap_v1(xml);
    let doc = parse_v1(&wrapped)?;
    let root = doc.root_element();
    let Some(database) = root.children().find(|n| n.has_tag_name("database")) else {
        return Ok(Vec::new());
    };

    let mut result = Vec::new();
    for node in database.children().filter(|n| n.has_tag_name("anime")) {
        if let Some(anime) = parse_anime_node(node) {
            result.push(anime);
        }
    }
    Ok(result)
}

/// Parses one account's `anime.xml` (the `<library>` document).
pub fn parse_library(xml: &str, service: ServiceId) -> Result<Vec<LibraryEntry>> {
    let wrapped = wrap_v1(xml);
    let doc = parse_v1(&wrapped)?;
    let root = doc.root_element();
    let Some(library) = root.children().find(|n| n.has_tag_name("library")) else {
        return Ok(Vec::new());
    };

    let mut result = Vec::new();
    for node in library.children().filter(|n| n.has_tag_name("anime")) {
        let Some(anime_id) = child_text(node, "id") else {
            continue;
        };
        result.push(LibraryEntry {
            service,
            anime_id,
            library_id: child_text(node, "library_id").unwrap_or_default(),
            progress: child_int(node, "progress").unwrap_or(0).max(0) as u32,
            date_start: child_date(node, "date_start"),
            date_end: child_date(node, "date_end"),
            score: child_int(node, "score").unwrap_or(0).max(0) as u32,
            status: MyStatus::from_v1(child_int(node, "status").unwrap_or(0) as i32),
            private: child_int(node, "private").unwrap_or(0) != 0,
            rewatched_times: child_int(node, "rewatched_times").unwrap_or(0).max(0) as u32,
            rewatching: child_int(node, "rewatching").unwrap_or(0) != 0,
            rewatching_ep: child_int(node, "rewatching_ep").unwrap_or(0).max(0) as u32,
            notes: child_text(node, "notes").unwrap_or_default(),
            last_updated: child_int(node, "last_updated"),
        });
    }
    Ok(result)
}

/// Parses one account's `history.xml` into watch history and queue events.
pub fn parse_history(xml: &str, service: ServiceId) -> Result<(Vec<HistoryItem>, Vec<QueueItem>)> {
    let wrapped = wrap_v1(xml);
    let doc = parse_v1(&wrapped)?;
    let root = doc.root_element();
    let Some(history) = root.children().find(|n| n.has_tag_name("history")) else {
        return Ok((Vec::new(), Vec::new()));
    };

    let mut items = Vec::new();
    if let Some(list) = history.children().find(|n| n.has_tag_name("items")) {
        for node in list.children().filter(|n| n.has_tag_name("item")) {
            let Some(anime_id) = node.attribute("anime_id") else {
                continue;
            };
            items.push(HistoryItem {
                service,
                anime_id: anime_id.to_string(),
                episode: node
                    .attribute("episode")
                    .and_then(|v| v.to_string().parse().ok())
                    .unwrap_or(0),
                time: node.attribute("time").unwrap_or_default().to_string(),
            });
        }
    }

    let mut queue = Vec::new();
    if let Some(list) = history.children().find(|n| n.has_tag_name("queue")) {
        for node in list.children().filter(|n| n.has_tag_name("item")) {
            let Some(anime_id) = node.attribute("anime_id") else {
                continue;
            };
            queue.push(QueueItem {
                service,
                anime_id: anime_id.to_string(),
                mode: match node.attribute("mode").map(|v| v.to_string()).as_deref() {
                    Some("add") => QueueMode::Add,
                    Some("delete") => QueueMode::Delete,
                    _ => QueueMode::Update,
                },
                time: node.attribute("time").unwrap_or_default().to_string(),
                episode: attr_int(node, "episode").map(|v| v.clamp(0, u32::MAX as i64) as u32),
                score: attr_int(node, "score").map(|v| v.clamp(0, u32::MAX as i64) as u32),
                status: attr_int(node, "status").map(|v| MyStatus::from_v1(v as i32)),
                enable_rewatching: attr_int(node, "enable_rewatching").map(|v| v != 0),
                rewatched_times: attr_int(node, "rewatched_times")
                    .map(|v| v.clamp(0, u32::MAX as i64) as u32),
                notes: node.attribute("notes").map(str::to_string),
                date_start: attr_date(node, "date_start"),
                date_finish: attr_date(node, "date_finish"),
            });
        }
    }

    Ok((items, queue))
}

// ---------------------------------------------------------------- parsing

/// Strips the XML declaration and wraps the body in a synthetic root.
///
/// v1 files always look like `<?xml …?><meta>…</meta><database>…</database>`
/// — two top-level elements — which is not well-formed XML. Wrapping the
/// body in a root makes any v1 (or already well-formed) document parseable
/// with the same traversal code.
///
/// The caller must keep the returned `String` alive while using the
/// [`roxmltree::Document`] parsed from it.
fn wrap_v1(xml: &str) -> String {
    let trimmed = xml.trim_start();
    let body = match trimmed.strip_prefix("<?xml") {
        Some(rest) => match rest.find("?>") {
            Some(end) => rest[end + 2..].trim_start(),
            None => trimmed,
        },
        None => trimmed,
    };
    format!("<taiga_v1>{body}</taiga_v1>")
}

/// Parses a v1 document; see [`wrap_v1`] for the ownership contract.
fn parse_v1<'a>(wrapped: &'a str) -> Result<roxmltree::Document<'a>> {
    roxmltree::Document::parse(wrapped).map_err(|e| Error::Xml(e.to_string()))
}

fn parse_anime_node(node: Node<'_, '_>) -> Option<Anime> {
    let mut ids: BTreeMap<ServiceId, String> = BTreeMap::new();
    for id_node in node.children().filter(|n| n.has_tag_name("id")) {
        let Some(slug) = id_node.attribute("name") else {
            continue;
        };
        if let (Some(service), Some(value)) = (ServiceId::from_slug(slug), id_node.text()) {
            ids.insert(service, value.to_string());
        }
    }

    // v1 falls back to the current service when <source> is unknown; here we
    // fall back to any known ID's service, preferring AniList.
    let source = Some(
        child_text(node, "source")
            .as_deref()
            .and_then(ServiceId::from_slug)
            .or_else(|| {
                ServiceId::ALL
                    .into_iter()
                    .find(|service| ids.contains_key(service))
            })?,
    );

    Some(Anime {
        source,
        ids,
        title: child_text(node, "title").unwrap_or_default(),
        english_title: child_text(node, "english"),
        japanese_title: child_text(node, "japanese"),
        synonyms: node
            .children()
            .filter(|n| n.has_tag_name("synonym"))
            .filter_map(|n| n.text().map(str::to_string))
            .collect(),
        series_type: SeriesType::from_v1(child_int(node, "type").unwrap_or(0) as i32),
        airing_status: SeriesStatus::from_v1(child_int(node, "status").unwrap_or(0) as i32),
        age_rating: AgeRating::from_v1(child_int(node, "age_rating").unwrap_or(0) as i32),
        genres: split_list(child_text(node, "genres")),
        tags: split_list(child_text(node, "tags")),
        producers: split_list(child_text(node, "producers")),
        studios: split_list(child_text(node, "studios")),
        synopsis: child_text(node, "synopsis").unwrap_or_default(),
        date_start: child_date(node, "date_start"),
        date_end: child_date(node, "date_end"),
        episode_count: child_int(node, "episode_count").unwrap_or(0).max(0) as u32,
        episode_length: child_int(node, "episode_length").unwrap_or(0).max(0) as u32,
        score: child_float(node, "score").unwrap_or(0.0),
        popularity: child_int(node, "popularity").unwrap_or(0).max(0) as u32,
        image_url: child_text(node, "image").unwrap_or_default(),
        trailer_id: child_text(node, "trailer_id").unwrap_or_default(),
        slug: child_text(node, "slug").unwrap_or_default(),
        last_aired_episode: child_int(node, "last_aired_episode").unwrap_or(0).max(0) as u32,
        next_episode_time: child_int(node, "next_episode_time"),
        last_modified: child_int(node, "modified"),
    })
}

/// Text of the first child element with the given tag, if any.
fn child_text(node: Node<'_, '_>, tag: &str) -> Option<String> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// Integer value of a child element (`<tag>123</tag>`).
fn child_int(node: Node<'_, '_>, tag: &str) -> Option<i64> {
    child_text(node, tag)?.trim().parse().ok()
}

/// Float value of a child element.
fn child_float(node: Node<'_, '_>, tag: &str) -> Option<f64> {
    child_text(node, tag)?.trim().parse().ok()
}

/// Date child element; v1's `0000-00-00` sentinel becomes `None`.
fn child_date(node: Node<'_, '_>, tag: &str) -> Option<String> {
    let value = child_text(node, tag)?;
    normalize_date(value)
}

/// Integer attribute (`<item episode="12" .../>`).
fn attr_int(node: Node<'_, '_>, name: &str) -> Option<i64> {
    node.attribute(name)?.trim().parse().ok()
}

/// Date attribute; v1's `0000-00-00` sentinel becomes `None`.
fn attr_date(node: Node<'_, '_>, name: &str) -> Option<String> {
    let value = node.attribute(name)?;
    normalize_date(value.to_string())
}

fn normalize_date(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.starts_with("0000-00-00") {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn split_list(value: Option<String>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(", ")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parses an account directory name: `qbCassio@anilist`.
fn parse_account_dir(name: &str) -> Option<(&str, ServiceId)> {
    let (username, slug) = name.rsplit_once('@')?;
    if username.is_empty() {
        return None;
    }
    Some((username, ServiceId::from_slug(slug)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed copies of the real v1 files, keeping the exact structure.
    const ANIME_XML: &str = r#"<?xml version="1.0"?>
<meta>
	<version>1.4.1</version>
</meta>
<database>
	<anime>
		<id name="myanimelist">19</id>
		<id name="anilist">19</id>
		<source>anilist</source>
		<title><![CDATA[MONSTER]]></title>
		<english><![CDATA[Monster]]></english>
		<japanese><![CDATA[MONSTER]]></japanese>
		<synonym><![CDATA[?????]]></synonym>
		<type>1</type>
		<status>1</status>
		<episode_count>74</episode_count>
		<episode_length>24</episode_length>
		<date_start>2004-04-07</date_start>
		<date_end>2005-09-28</date_end>
		<image>https://s4.anilist.co/file/anilistcdn/media/anime/cover/medium/bx19.jpg</image>
		<genres>Drama, Horror, Mystery</genres>
		<producers>VAP, Viz Media</producers>
		<studios>MADHOUSE</studios>
		<score>8.8000001907348633</score>
		<popularity>356033</popularity>
		<synopsis><![CDATA[Dr. Kenzo Tenma]]></synopsis>
		<modified>1797094627</modified>
	</anime>
	<anime>
		<id name="myanimelist">30</id>
		<id name="anilist">30</id>
		<source>anilist</source>
		<title><![CDATA[STEINS;GATE]]></title>
		<type>1</type>
		<status>1</status>
		<episode_count>24</episode_count>
		<date_start>2011-04-06</date_start>
		<date_end>2011-09-14</date_end>
		<score>9.0</score>
	</anime>
</database>
"#;

    const LIBRARY_XML: &str = r#"<?xml version="1.0"?>
<meta>
	<version>1.4.1</version>
</meta>
<library>
	<anime>
		<id>19</id>
		<library_id>290036481</library_id>
		<progress>0</progress>
		<date_start>0000-00-00</date_start>
		<date_end>0000-00-00</date_end>
		<score>0</score>
		<status>5</status>
		<private>0</private>
		<rewatched_times>0</rewatched_times>
		<rewatching>0</rewatching>
		<rewatching_ep>0</rewatching_ep>
		<notes></notes>
		<last_updated>1722315820</last_updated>
	</anime>
	<anime>
		<id>30</id>
		<library_id>100441233</library_id>
		<progress>26</progress>
		<date_start>2020-03-13</date_start>
		<date_end>2020-04-02</date_end>
		<score>100</score>
		<status>2</status>
		<private>0</private>
		<rewatched_times>6</rewatched_times>
		<rewatching>0</rewatching>
		<rewatching_ep>0</rewatching_ep>
		<notes>rewatched 6 times</notes>
		<last_updated>1722315821</last_updated>
	</anime>
</library>
"#;

    const HISTORY_XML: &str = r#"<?xml version="1.0"?>
<meta>
	<version>1.4.1</version>
</meta>
<history>
	<items>
		<item anime_id="156891" episode="12" time="2024-03-29 23:21:10" />
		<item anime_id="108713" episode="3" time="2024-04-03 15:08:00" />
		<item anime_id="108713" episode="4" time="2024-04-03 15:08:01" />
	</items>
	<queue>
		<item anime_id="30" mode="update" time="2024-04-02 22:53:47" episode="26" status="2" />
		<item anime_id="19" mode="add" time="2024-04-02 23:00:00" score="90" notes="great" date_start="2024-01-01" date_finish="0000-00-00" />
	</queue>
</history>
"#;

    #[test]
    fn parses_anime_database() {
        let anime = parse_anime_database(ANIME_XML).unwrap();
        assert_eq!(anime.len(), 2);

        let monster = &anime[0];
        assert_eq!(monster.source, Some(ServiceId::AniList));
        assert_eq!(monster.title, "MONSTER");
        assert_eq!(monster.english_title.as_deref(), Some("Monster"));
        assert_eq!(monster.series_type, SeriesType::Tv);
        assert_eq!(monster.airing_status, SeriesStatus::FinishedAiring);
        assert_eq!(monster.episode_count, 74);
        assert_eq!(monster.episode_length, 24);
        assert_eq!(monster.date_start.as_deref(), Some("2004-04-07"));
        assert!((monster.score - 8.8).abs() < 0.01);
        assert_eq!(monster.genres, vec!["Drama", "Horror", "Mystery"]);
        assert_eq!(monster.popularity, 356033);
        assert_eq!(monster.last_modified, Some(1797094627));
        assert_eq!(monster.id_on(ServiceId::MyAnimeList), Some("19"));

        // Second entry has no genres/synopsis: defaults must apply.
        let steins = &anime[1];
        assert_eq!(steins.title, "STEINS;GATE");
        assert!(steins.genres.is_empty());
        assert!(steins.synopsis.is_empty());
    }

    #[test]
    fn parses_library() {
        let entries = parse_library(LIBRARY_XML, ServiceId::AniList).unwrap();
        assert_eq!(entries.len(), 2);

        let first = &entries[0];
        assert_eq!(first.anime_id, "19");
        assert_eq!(first.library_id, "290036481");
        assert_eq!(first.status, MyStatus::PlanToWatch);
        // 0000-00-00 sentinel becomes None.
        assert_eq!(first.date_start, None);
        assert_eq!(first.date_end, None);

        let second = &entries[1];
        assert_eq!(second.progress, 26);
        assert_eq!(second.status, MyStatus::Completed);
        assert_eq!(second.score, 100);
        assert_eq!(second.rewatched_times, 6);
        assert_eq!(second.date_end.as_deref(), Some("2020-04-02"));
        assert_eq!(second.notes, "rewatched 6 times");
    }

    #[test]
    fn parses_history_and_queue() {
        let (history, queue) = parse_history(HISTORY_XML, ServiceId::AniList).unwrap();

        assert_eq!(history.len(), 3);
        assert_eq!(history[0].anime_id, "156891");
        assert_eq!(history[0].episode, 12);
        assert_eq!(history[0].time, "2024-03-29 23:21:10");

        assert_eq!(queue.len(), 2);
        assert_eq!(queue[0].mode, QueueMode::Update);
        assert_eq!(queue[0].episode, Some(26));
        assert_eq!(queue[0].status, Some(MyStatus::Completed));

        assert_eq!(queue[1].mode, QueueMode::Add);
        assert_eq!(queue[1].score, Some(90));
        assert_eq!(queue[1].notes.as_deref(), Some("great"));
        assert_eq!(queue[1].date_start.as_deref(), Some("2024-01-01"));
        // Unset finish date in attributes is dropped too.
        assert_eq!(queue[1].date_finish, None);
    }

    #[test]
    fn missing_source_falls_back_to_known_ids() {
        let xml = r#"<?xml version="1.0"?>
<meta><version>1.4.1</version></meta>
<database>
	<anime>
		<id name="anilist">42</id>
		<title><![CDATA[Fallback]]></title>
	</anime>
</database>"#;
        let anime = parse_anime_database(xml).unwrap();
        assert_eq!(anime.len(), 1);
        assert_eq!(anime[0].source, Some(ServiceId::AniList));
    }

    #[test]
    fn entry_without_any_known_id_is_skipped() {
        let xml = r#"<?xml version="1.0"?>
<meta><version>1.4.1</version></meta>
<database>
	<anime>
		<id name="kitsu">7</id>
		<title><![CDATA[Kitsu only]]></title>
	</anime>
</database>"#;
        let anime = parse_anime_database(xml).unwrap();
        assert!(anime.is_empty());
    }

    #[test]
    fn account_dir_parsing() {
        assert_eq!(
            parse_account_dir("qbCassio@anilist"),
            Some(("qbCassio", ServiceId::AniList))
        );
        assert_eq!(
            parse_account_dir("trckpxl@myanimelist"),
            Some(("trckpxl", ServiceId::MyAnimeList))
        );
        // Kitsu dirs from v1 are not importable.
        assert_eq!(parse_account_dir("someone@kitsu"), None);
        assert_eq!(parse_account_dir("no-at-sign"), None);
        assert_eq!(parse_account_dir("@anilist"), None);
    }

    #[test]
    fn full_import_into_database() {
        let db = Database::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();

        std::fs::create_dir_all(tmp.path().join("db")).unwrap();
        std::fs::create_dir_all(tmp.path().join("user").join("qbCassio@anilist")).unwrap();
        std::fs::write(tmp.path().join("db").join("anime.xml"), ANIME_XML).unwrap();
        std::fs::write(
            tmp.path()
                .join("user")
                .join("qbCassio@anilist")
                .join("anime.xml"),
            LIBRARY_XML,
        )
        .unwrap();
        std::fs::write(
            tmp.path()
                .join("user")
                .join("qbCassio@anilist")
                .join("history.xml"),
            HISTORY_XML,
        )
        .unwrap();

        let report = import_v1_directory(&db, tmp.path()).unwrap();
        assert_eq!(report.anime, 2);
        assert_eq!(report.library, 2);
        assert_eq!(report.history, 3);
        assert_eq!(report.queue, 2);
        assert_eq!(report.skipped_files, 0);

        // Re-import must be idempotent for history/queue (UNIQUE indexes),
        // while library rows are upserted.
        let report = import_v1_directory(&db, tmp.path()).unwrap();
        assert_eq!(report.anime, 2);
        assert_eq!(db.library_count().unwrap(), 2);
        assert_eq!(db.history_count().unwrap(), 3);
        assert_eq!(db.queue_count().unwrap(), 2);

        // The library entry resolves against the imported cache.
        let found = db.find_anime(ServiceId::AniList, "19").unwrap().unwrap();
        assert_eq!(found.title, "MONSTER");
    }

    #[test]
    fn import_tolerates_missing_files() {
        let db = Database::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let report = import_v1_directory(&db, tmp.path()).unwrap();
        assert_eq!(report.anime, 0);
        assert!(report.skipped_files > 0);
    }
}
