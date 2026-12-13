use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, params};
use taiga_core::{Anime, HistoryItem, LibraryEntry, MyStatus, QueueItem, QueueMode, ServiceId};

use crate::error::Result;
use crate::schema::{SCHEMA, SCHEMA_VERSION};

/// Open handle to Taiga's SQLite database.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens (creating if needed) the database at `path` and applies
    /// migrations.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::from_connection(conn)
    }

    /// In-memory database, used by tests.
    pub fn open_in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![SCHEMA_VERSION.to_string()],
        )?;
        Ok(Self { conn })
    }

    // ---------------------------------------------------------------- anime

    /// Inserts or replaces an anime cache entry together with its
    /// cross-service IDs and synonyms.
    ///
    /// A row is identified by its ID on the **source** service — the same
    /// key v1 uses. Matching on any known ID would be wrong: real data
    /// contains several AniList entries sharing one MyAnimeList ID (e.g.
    /// 195230/206609/206610 all map to MAL 61926), and treating that shared
    /// ID as identity would delete sibling rows on re-import.
    ///
    /// Returns the local row id.
    pub fn upsert_anime(&self, anime: &Anime) -> Result<i64> {
        // Locate an existing row through its source-service ID.
        if let (Some(source), Some(source_id)) =
            (anime.source, anime.source.and_then(|s| anime.id_on(s)))
            && let Some(local_id) = self.find_local_id_by(source, source_id)?
        {
            // Cascades to anime_ids and anime_synonyms.
            self.conn
                .execute("DELETE FROM anime WHERE local_id = ?1", params![local_id])?;
        }

        self.conn.execute(
            "INSERT INTO anime (
                 source, title, english, japanese, type, status, age_rating,
                 genres, tags, producers, studios, synopsis, modified, score,
                 date_start, date_end, episode_length, episode_count, slug,
                 image, trailer_id, last_aired_episode, next_episode_time,
                 popularity
             ) VALUES (
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24
             )",
            params![
                anime.source.map(ServiceId::slug),
                anime.title,
                anime.english_title,
                anime.japanese_title,
                anime.series_type.to_v1(),
                anime.airing_status.to_v1(),
                anime.age_rating.to_v1(),
                anime.genres.join(", "),
                anime.tags.join(", "),
                anime.producers.join(", "),
                anime.studios.join(", "),
                anime.synopsis,
                anime.last_modified,
                anime.score,
                anime.date_start,
                anime.date_end,
                anime.episode_length as i64,
                anime.episode_count as i64,
                anime.slug,
                anime.image_url,
                anime.trailer_id,
                anime.last_aired_episode as i64,
                anime.next_episode_time,
                anime.popularity as i64,
            ],
        )?;
        let local_id = self.conn.last_insert_rowid();

        for (service, id) in &anime.ids {
            self.conn.execute(
                "INSERT INTO anime_ids (service, service_id, local_id)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (service, service_id)
                 DO UPDATE SET local_id = excluded.local_id",
                params![service.slug(), id, local_id],
            )?;
        }

        self.conn.execute(
            "DELETE FROM anime_synonyms WHERE local_id = ?1",
            params![local_id],
        )?;
        for (position, synonym) in anime.synonyms.iter().enumerate() {
            self.conn.execute(
                "INSERT INTO anime_synonyms (local_id, position, synonym)
                 VALUES (?1, ?2, ?3)",
                params![local_id, position as i64, synonym],
            )?;
        }

        Ok(local_id)
    }

    /// Looks up an anime by its ID on `service`.
    pub fn find_anime(&self, service: ServiceId, service_id: &str) -> Result<Option<Anime>> {
        let local_id = self.find_local_id_by(service, service_id)?;
        match local_id {
            Some(local_id) => self.anime_by_local_id(local_id),
            None => Ok(None),
        }
    }

    fn find_local_id_by(&self, service: ServiceId, service_id: &str) -> Result<Option<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT local_id FROM anime_ids WHERE service = ?1 AND service_id = ?2")?;
        let mut rows = stmt.query(params![service.slug(), service_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    fn anime_by_local_id(&self, local_id: i64) -> Result<Option<Anime>> {
        let mut stmt = self.conn.prepare(
            "SELECT source, title, english, japanese, type, status, age_rating,
                    genres, tags, producers, studios, synopsis, modified, score,
                    date_start, date_end, episode_length, episode_count, slug,
                    image, trailer_id, last_aired_episode, next_episode_time,
                    popularity
             FROM anime WHERE local_id = ?1",
        )?;
        let mut rows = stmt.query(params![local_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };

        let raw = AnimeRow {
            source: row.get(0)?,
            title: row.get(1)?,
            english: row.get(2)?,
            japanese: row.get(3)?,
            series_type: row.get(4)?,
            status: row.get(5)?,
            age_rating: row.get(6)?,
            genres: row.get(7)?,
            tags: row.get(8)?,
            producers: row.get(9)?,
            studios: row.get(10)?,
            synopsis: row.get(11)?,
            modified: row.get(12)?,
            score: row.get(13)?,
            date_start: row.get(14)?,
            date_end: row.get(15)?,
            episode_length: row.get(16)?,
            episode_count: row.get(17)?,
            slug: row.get(18)?,
            image: row.get(19)?,
            trailer_id: row.get(20)?,
            last_aired_episode: row.get(21)?,
            next_episode_time: row.get(22)?,
            popularity: row.get(23)?,
        };
        drop(rows);
        drop(stmt);

        let mut ids = BTreeMap::new();
        let mut stmt = self
            .conn
            .prepare("SELECT service, service_id FROM anime_ids WHERE local_id = ?1")?;
        let mut rows = stmt.query(params![local_id])?;
        while let Some(row) = rows.next()? {
            let (slug, id): (String, String) = (row.get(0)?, row.get(1)?);
            if let Some(service) = ServiceId::from_slug(&slug) {
                ids.insert(service, id);
            }
        }
        drop(rows);
        drop(stmt);

        let mut synonyms = Vec::new();
        let mut stmt = self
            .conn
            .prepare("SELECT synonym FROM anime_synonyms WHERE local_id = ?1 ORDER BY position")?;
        let mut rows = stmt.query(params![local_id])?;
        while let Some(row) = rows.next()? {
            synonyms.push(row.get::<_, String>(0)?);
        }

        Ok(Some(raw.into_anime(ids, synonyms)))
    }

    /// Number of anime rows in the cache (test helper).
    pub fn anime_count(&self) -> Result<usize> {
        self.count("anime")
    }

    // -------------------------------------------------------------- library

    /// Inserts or replaces a library entry for an account.
    ///
    /// `username` is the account name within `entry.service` (v1 keeps one
    /// directory per account under `user/`).
    pub fn upsert_library(&self, username: &str, entry: &LibraryEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO library (
                 service, username, anime_id, library_id, progress,
                 date_start, date_end, score, status, private,
                 rewatched_times, rewatching, rewatching_ep, notes, last_updated
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                       ?14, ?15)
             ON CONFLICT (service, username, anime_id) DO UPDATE SET
                 library_id = excluded.library_id,
                 progress = excluded.progress,
                 date_start = excluded.date_start,
                 date_end = excluded.date_end,
                 score = excluded.score,
                 status = excluded.status,
                 private = excluded.private,
                 rewatched_times = excluded.rewatched_times,
                 rewatching = excluded.rewatching,
                 rewatching_ep = excluded.rewatching_ep,
                 notes = excluded.notes,
                 last_updated = excluded.last_updated",
            params![
                entry.service.slug(),
                username,
                entry.anime_id,
                entry.library_id,
                entry.progress as i64,
                entry.date_start,
                entry.date_end,
                entry.score as i64,
                entry.status.to_v1(),
                i64::from(entry.private),
                entry.rewatched_times as i64,
                i64::from(entry.rewatching),
                entry.rewatching_ep as i64,
                entry.notes,
                entry.last_updated,
            ],
        )?;
        Ok(())
    }

    /// Number of library rows (test helper).
    pub fn library_count(&self) -> Result<usize> {
        self.count("library")
    }

    /// Reads one account's library entry for `anime_id`, if present.
    pub fn find_library(
        &self,
        service: ServiceId,
        username: &str,
        anime_id: &str,
    ) -> Result<Option<LibraryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT library_id, progress, date_start, date_end, score, status,
                    private, rewatched_times, rewatching, rewatching_ep, notes,
                    last_updated
             FROM library
             WHERE service = ?1 AND username = ?2 AND anime_id = ?3",
        )?;
        let mut rows = stmt.query(params![service.slug(), username, anime_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };

        Ok(Some(LibraryEntry {
            service,
            anime_id: anime_id.to_string(),
            library_id: row.get(0)?,
            progress: clamp_u32(row.get::<_, i64>(1)?),
            date_start: row.get(2)?,
            date_end: row.get(3)?,
            score: clamp_u32(row.get::<_, i64>(4)?),
            status: MyStatus::from_v1(row.get::<_, i64>(5)? as i32),
            private: row.get::<_, i64>(6)? != 0,
            rewatched_times: clamp_u32(row.get::<_, i64>(7)?),
            rewatching: row.get::<_, i64>(8)? != 0,
            rewatching_ep: clamp_u32(row.get::<_, i64>(9)?),
            notes: row.get(10)?,
            last_updated: row.get(11)?,
        }))
    }

    /// Removes an account's library entry (after a successful remote
    /// delete).
    pub fn delete_library(&self, service: ServiceId, username: &str, anime_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM library
             WHERE service = ?1 AND username = ?2 AND anime_id = ?3",
            params![service.slug(), username, anime_id],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------- history

    /// Appends a history item, ignoring exact duplicates (the UNIQUE index
    /// makes repeated imports idempotent).
    pub fn insert_history(&self, username: &str, item: &HistoryItem) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO history
                 (service, username, anime_id, episode, time)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                item.service.slug(),
                username,
                item.anime_id,
                item.episode as i64,
                item.time,
            ],
        )?;
        Ok(())
    }

    /// Number of history rows (test helper).
    pub fn history_count(&self) -> Result<usize> {
        self.count("history")
    }

    // ---------------------------------------------------------------- queue

    /// Appends a pending sync event, ignoring exact duplicates.
    pub fn insert_queue_item(&self, username: &str, item: &QueueItem) -> Result<()> {
        let mode = match item.mode {
            taiga_core::QueueMode::Add => "add",
            taiga_core::QueueMode::Delete => "delete",
            taiga_core::QueueMode::Update => "update",
        };
        self.conn.execute(
            "INSERT OR IGNORE INTO sync_queue (
                 service, username, anime_id, mode, time, episode, score,
                 status, enable_rewatching, rewatched_times, notes,
                 date_start, date_finish
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                item.service.slug(),
                username,
                item.anime_id,
                mode,
                item.time,
                item.episode.map(i64::from),
                item.score.map(i64::from),
                item.status.map(|s| s.to_v1()),
                item.enable_rewatching.map(i64::from),
                item.rewatched_times.map(i64::from),
                item.notes,
                item.date_start,
                item.date_finish,
            ],
        )?;
        Ok(())
    }

    /// Number of queued sync events (test helper).
    pub fn queue_count(&self) -> Result<usize> {
        self.count("sync_queue")
    }

    /// Reads an account's pending sync events in application order
    /// (creation time, then insertion order).
    ///
    /// Each item is returned with its `sync_queue.id` so the caller can
    /// remove it after a successful flush ([`Database::delete_queue_item`]).
    pub fn list_queue(&self, service: ServiceId, username: &str) -> Result<Vec<(i64, QueueItem)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, anime_id, mode, time, episode, score, status,
                    enable_rewatching, rewatched_times, notes, date_start, date_finish
             FROM sync_queue
             WHERE service = ?1 AND username = ?2
             ORDER BY time, id",
        )?;
        let mut rows = stmt.query(params![service.slug(), username])?;

        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            let mode = match row.get::<_, String>(2)?.as_str() {
                "add" => QueueMode::Add,
                "delete" => QueueMode::Delete,
                _ => QueueMode::Update,
            };
            items.push((
                row.get::<_, i64>(0)?,
                QueueItem {
                    service,
                    anime_id: row.get(1)?,
                    mode,
                    time: row.get(3)?,
                    episode: row.get::<_, Option<i64>>(4)?.map(clamp_u32),
                    score: row.get::<_, Option<i64>>(5)?.map(clamp_u32),
                    status: row
                        .get::<_, Option<i64>>(6)?
                        .map(|v| MyStatus::from_v1(v as i32)),
                    enable_rewatching: row.get::<_, Option<i64>>(7)?.map(|v| v != 0),
                    rewatched_times: row.get::<_, Option<i64>>(8)?.map(clamp_u32),
                    notes: row.get(9)?,
                    date_start: row.get(10)?,
                    date_finish: row.get(11)?,
                },
            ));
        }
        Ok(items)
    }

    /// Removes one queued sync event after it has been applied.
    pub fn delete_queue_item(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM sync_queue WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Checks that every `library`/`history` row can be resolved to a cached
    /// anime through its service ID.
    ///
    /// Returns a human-readable description of each unresolved reference.
    /// v1 tolerates dangling references (they are dropped on load), so a
    /// non-empty result is a warning, not a hard error.
    pub fn verify_references(&self) -> Result<Vec<String>> {
        let mut issues = Vec::new();

        let mut stmt = self.conn.prepare(
            "SELECT service, username, anime_id FROM library
             WHERE NOT EXISTS (
                 SELECT 1 FROM anime_ids
                 WHERE anime_ids.service = library.service
                   AND anime_ids.service_id = library.anime_id
             )",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (service, username, anime_id): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            issues.push(format!(
                "library entry {username}@{service} anime {anime_id} has no cache entry"
            ));
        }
        drop(rows);
        drop(stmt);

        let mut stmt = self.conn.prepare(
            "SELECT service, username, anime_id, episode FROM history
             WHERE NOT EXISTS (
                 SELECT 1 FROM anime_ids
                 WHERE anime_ids.service = history.service
                   AND anime_ids.service_id = history.anime_id
             )",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (service, username, anime_id, episode): (String, String, String, i64) =
                (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            issues.push(format!(
                "history item {username}@{service} anime {anime_id} ep {episode} has no cache entry"
            ));
        }

        Ok(issues)
    }

    fn count(&self, table: &str) -> Result<usize> {
        // Table names come from string literals in this crate only.
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let n: i64 = self.conn.query_row(&sql, [], |row| row.get(0))?;
        Ok(n as usize)
    }
}

/// Raw projection of an `anime` row, converted to [`Anime`] once IDs and
/// synonyms are loaded.
struct AnimeRow {
    source: Option<String>,
    title: String,
    english: Option<String>,
    japanese: Option<String>,
    series_type: i64,
    status: i64,
    age_rating: i64,
    genres: String,
    tags: String,
    producers: String,
    studios: String,
    synopsis: String,
    modified: Option<i64>,
    score: f64,
    date_start: Option<String>,
    date_end: Option<String>,
    episode_length: i64,
    episode_count: i64,
    slug: Option<String>,
    image: Option<String>,
    trailer_id: Option<String>,
    last_aired_episode: i64,
    next_episode_time: Option<i64>,
    popularity: i64,
}

impl AnimeRow {
    fn into_anime(self, ids: BTreeMap<ServiceId, String>, synonyms: Vec<String>) -> Anime {
        use taiga_core::{AgeRating, SeriesStatus, SeriesType};

        Anime {
            source: self.source.as_deref().and_then(ServiceId::from_slug),
            ids,
            title: self.title,
            english_title: self.english,
            japanese_title: self.japanese,
            synonyms,
            series_type: SeriesType::from_v1(self.series_type as i32),
            airing_status: SeriesStatus::from_v1(self.status as i32),
            age_rating: AgeRating::from_v1(self.age_rating as i32),
            genres: split_list(&self.genres),
            tags: split_list(&self.tags),
            producers: split_list(&self.producers),
            studios: split_list(&self.studios),
            synopsis: self.synopsis,
            date_start: self.date_start,
            date_end: self.date_end,
            episode_count: self.episode_count.max(0) as u32,
            episode_length: self.episode_length.max(0) as u32,
            score: self.score,
            popularity: self.popularity.max(0) as u32,
            image_url: self.image.unwrap_or_default(),
            trailer_id: self.trailer_id.unwrap_or_default(),
            slug: self.slug.unwrap_or_default(),
            last_aired_episode: self.last_aired_episode.max(0) as u32,
            next_episode_time: self.next_episode_time,
            last_modified: self.modified,
        }
    }
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(", ")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Clamps a possibly negative SQLite integer into `u32` range.
fn clamp_u32(value: i64) -> u32 {
    value.clamp(0, u32::MAX as i64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use taiga_core::{MyStatus, QueueMode, SeriesStatus, SeriesType};

    fn sample_anime() -> Anime {
        let mut ids = BTreeMap::new();
        ids.insert(ServiceId::AniList, "19".into());
        ids.insert(ServiceId::MyAnimeList, "19".into());
        Anime {
            source: Some(ServiceId::AniList),
            ids,
            title: "MONSTER".into(),
            english_title: Some("Monster".into()),
            series_type: SeriesType::Tv,
            airing_status: SeriesStatus::FinishedAiring,
            genres: vec!["Drama".into(), "Horror".into()],
            studios: vec!["MADHOUSE".into()],
            synopsis: "A doctor is taught to believe that all life is equal.".into(),
            date_start: Some("2004-04-07".into()),
            date_end: Some("2005-09-28".into()),
            episode_count: 74,
            episode_length: 24,
            score: 8.8,
            popularity: 356033,
            image_url: "https://s4.anilist.co/file/anilistcdn/media/anime/cover/medium/bx19.jpg"
                .into(),
            ..Default::default()
        }
    }

    #[test]
    fn schema_creates_and_versions() {
        let db = Database::open_in_memory().unwrap();
        let version: String = db
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION.to_string());
        assert_eq!(db.anime_count().unwrap(), 0);
    }

    #[test]
    fn anime_upsert_and_find_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let anime = sample_anime();
        db.upsert_anime(&anime).unwrap();

        let found = db
            .find_anime(ServiceId::AniList, "19")
            .unwrap()
            .expect("anime should be found by anilist id");
        assert_eq!(found.title, "MONSTER");
        assert_eq!(found.series_type, SeriesType::Tv);
        assert_eq!(found.episode_count, 74);
        assert!((found.score - 8.8).abs() < f64::EPSILON);
        assert_eq!(found.genres, vec!["Drama", "Horror"]);
        assert_eq!(found.id_on(ServiceId::MyAnimeList), Some("19"));

        // Found by the other service's ID too.
        assert!(
            db.find_anime(ServiceId::MyAnimeList, "19")
                .unwrap()
                .is_some()
        );
        assert!(
            db.find_anime(ServiceId::AniList, "999999")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn anime_upsert_is_idempotent() {
        let db = Database::open_in_memory().unwrap();
        let anime = sample_anime();
        db.upsert_anime(&anime).unwrap();
        db.upsert_anime(&anime).unwrap();
        assert_eq!(db.anime_count().unwrap(), 1);
    }

    /// Regression test from real v1 data: three AniList entries share one
    /// MyAnimeList ID (195230/206609/206610 -> MAL 61926). Identity must
    /// follow the source service, or each import deletes its siblings.
    #[test]
    fn shared_id_on_other_service_does_not_collapse_rows() {
        fn entry(anilist_id: &str) -> Anime {
            let mut ids = BTreeMap::new();
            ids.insert(ServiceId::AniList, anilist_id.into());
            ids.insert(ServiceId::MyAnimeList, "61926".into());
            Anime {
                source: Some(ServiceId::AniList),
                ids,
                title: format!("Entry {anilist_id}"),
                ..Default::default()
            }
        }

        let db = Database::open_in_memory().unwrap();
        db.upsert_anime(&entry("195230")).unwrap();
        db.upsert_anime(&entry("206609")).unwrap();
        db.upsert_anime(&entry("206610")).unwrap();

        // All three AniList rows survive.
        assert_eq!(db.anime_count().unwrap(), 3);
        for id in ["195230", "206609", "206610"] {
            assert!(
                db.find_anime(ServiceId::AniList, id).unwrap().is_some(),
                "anilist {id} should survive"
            );
        }

        // Re-importing the whole set must stay stable.
        db.upsert_anime(&entry("195230")).unwrap();
        db.upsert_anime(&entry("206609")).unwrap();
        db.upsert_anime(&entry("206610")).unwrap();
        assert_eq!(db.anime_count().unwrap(), 3);
    }

    #[test]
    fn anime_upsert_updates_metadata_in_place() {
        let db = Database::open_in_memory().unwrap();
        let mut anime = sample_anime();
        db.upsert_anime(&anime).unwrap();

        anime.title = "MONSTER (updated)".into();
        anime.synonyms = vec!["Monster".into()];
        db.upsert_anime(&anime).unwrap();

        assert_eq!(db.anime_count().unwrap(), 1);
        let found = db.find_anime(ServiceId::AniList, "19").unwrap().unwrap();
        assert_eq!(found.title, "MONSTER (updated)");
        assert_eq!(found.synonyms, vec!["Monster"]);
    }

    #[test]
    fn library_upsert_overwrites() {
        let db = Database::open_in_memory().unwrap();
        let mut entry = LibraryEntry {
            service: ServiceId::AniList,
            anime_id: "19".into(),
            library_id: "290036481".into(),
            progress: 0,
            status: MyStatus::PlanToWatch,
            ..Default::default()
        };
        db.upsert_library("qbCassio", &entry).unwrap();
        entry.progress = 5;
        entry.status = MyStatus::Watching;
        db.upsert_library("qbCassio", &entry).unwrap();
        assert_eq!(db.library_count().unwrap(), 1);
    }

    #[test]
    fn history_duplicates_are_ignored() {
        let db = Database::open_in_memory().unwrap();
        let item = HistoryItem {
            service: ServiceId::AniList,
            anime_id: "156891".into(),
            episode: 12,
            time: "2024-03-29 23:21:10".into(),
        };
        db.insert_history("qbCassio", &item).unwrap();
        db.insert_history("qbCassio", &item).unwrap();
        assert_eq!(db.history_count().unwrap(), 1);
    }

    #[test]
    fn queue_item_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let item = QueueItem {
            service: ServiceId::MyAnimeList,
            anime_id: "30".into(),
            mode: QueueMode::Update,
            time: "2024-04-02 22:53:47".into(),
            episode: Some(26),
            score: None,
            status: Some(MyStatus::Completed),
            enable_rewatching: None,
            rewatched_times: None,
            notes: None,
            date_start: None,
            date_finish: None,
        };
        db.insert_queue_item("trckpxl", &item).unwrap();
        db.insert_queue_item("trckpxl", &item).unwrap();
        assert_eq!(db.queue_count().unwrap(), 1);
    }
}
