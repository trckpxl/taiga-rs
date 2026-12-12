//! SQL schema for Taiga's SQLite database.
//!
//! The schema replaces Taiga v1's XML files (`db/anime.xml`,
//! `user/<account>/anime.xml`, `user/<account>/history.xml`). Field names
//! follow the v1 XML node names where a direct equivalent exists, so the
//! importer mapping stays one-to-one and easy to audit.

/// Schema version, recorded in the `meta` table after migration.
pub const SCHEMA_VERSION: i64 = 1;

/// Full schema for `PRAGMA user_version = 1`.
///
/// Design notes:
/// - Anime metadata is cached once per series (`anime`), with cross-service
///   IDs in `anime_ids`. v1 re-declared the full metadata for every account
///   file; here it is normalized.
/// - `library`, `history` and `sync_queue` are keyed by account
///   (`service` + `username`) because v1 supports multiple accounts and
///   stores their data in separate directories.
/// - No foreign keys to `anime`: v1 tolerates list entries whose anime is
///   missing from the cache, and the importer must not lose those rows.
pub const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS anime (
    local_id           INTEGER PRIMARY KEY AUTOINCREMENT,
    source             TEXT,                -- service slug the data came from
    title              TEXT NOT NULL DEFAULT '',
    english            TEXT,
    japanese           TEXT,
    type               INTEGER NOT NULL DEFAULT 0,   -- SeriesType (v1 <type>)
    status             INTEGER NOT NULL DEFAULT 0,   -- SeriesStatus (v1 <status>)
    age_rating         INTEGER NOT NULL DEFAULT 0,   -- AgeRating (v1 <age_rating>)
    genres             TEXT NOT NULL DEFAULT '',     -- comma-separated, as v1
    tags               TEXT NOT NULL DEFAULT '',
    producers          TEXT NOT NULL DEFAULT '',
    studios            TEXT NOT NULL DEFAULT '',
    synopsis           TEXT NOT NULL DEFAULT '',
    modified           INTEGER,                      -- unix timestamp
    score              REAL NOT NULL DEFAULT 0,      -- v1 <score>, 0..10
    date_start         TEXT,                         -- YYYY-MM-DD or NULL
    date_end           TEXT,
    episode_length     INTEGER NOT NULL DEFAULT 0,   -- minutes
    episode_count      INTEGER NOT NULL DEFAULT 0,
    slug               TEXT,
    image              TEXT,
    trailer_id         TEXT,
    last_aired_episode INTEGER NOT NULL DEFAULT 0,
    next_episode_time  INTEGER,                      -- unix timestamp
    popularity         INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS anime_ids (
    service    TEXT NOT NULL,   -- service slug (anilist, myanimelist)
    service_id TEXT NOT NULL,   -- id on that service
    local_id   INTEGER NOT NULL REFERENCES anime (local_id) ON DELETE CASCADE,
    PRIMARY KEY (service, service_id)
);

CREATE INDEX IF NOT EXISTS idx_anime_ids_local ON anime_ids (local_id);

CREATE TABLE IF NOT EXISTS anime_synonyms (
    local_id INTEGER NOT NULL REFERENCES anime (local_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    synonym  TEXT NOT NULL,
    PRIMARY KEY (local_id, position)
);

CREATE TABLE IF NOT EXISTS library (
    service         TEXT NOT NULL,
    username        TEXT NOT NULL,
    anime_id        TEXT NOT NULL,   -- id on `service`
    library_id      TEXT,            -- v1 <library_id>
    progress        INTEGER NOT NULL DEFAULT 0,
    date_start      TEXT,
    date_end        TEXT,
    score           INTEGER NOT NULL DEFAULT 0,   -- v1 scale, 0..100
    status          INTEGER NOT NULL DEFAULT 0,   -- MyStatus
    private         INTEGER NOT NULL DEFAULT 0,
    rewatched_times INTEGER NOT NULL DEFAULT 0,
    rewatching      INTEGER NOT NULL DEFAULT 0,
    rewatching_ep   INTEGER NOT NULL DEFAULT 0,
    notes           TEXT NOT NULL DEFAULT '',
    last_updated    INTEGER,                      -- unix timestamp
    PRIMARY KEY (service, username, anime_id)
);

CREATE TABLE IF NOT EXISTS history (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    service  TEXT NOT NULL,
    username TEXT NOT NULL,
    anime_id TEXT NOT NULL,
    episode  INTEGER NOT NULL,
    time     TEXT NOT NULL,    -- YYYY-MM-DD HH:MM:SS, verbatim from v1
    UNIQUE (service, username, anime_id, episode, time)
);

CREATE INDEX IF NOT EXISTS idx_history_account
    ON history (service, username, time);

CREATE TABLE IF NOT EXISTS sync_queue (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    service          TEXT NOT NULL,
    username         TEXT NOT NULL,
    anime_id         TEXT NOT NULL,
    mode             TEXT NOT NULL,    -- add | delete | update (v1 spelling)
    time             TEXT NOT NULL,
    episode          INTEGER,
    score            INTEGER,
    status           INTEGER,
    enable_rewatching INTEGER,
    rewatched_times  INTEGER,
    notes            TEXT,
    date_start       TEXT,
    date_finish      TEXT,
    UNIQUE (service, username, anime_id, mode, time)
);

CREATE INDEX IF NOT EXISTS idx_queue_account
    ON sync_queue (service, username, id);
"#;
