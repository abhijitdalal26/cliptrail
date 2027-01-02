//! SQLite storage + full-text search.
//!
//! One `clips` table plus an FTS5 trigram index (`clips_fts`) over text,
//! file paths and source app, kept in sync by triggers. Masked (sensitive)
//! clips are never written to the index. Schema changes go through
//! [`MIGRATIONS`], tracked with `PRAGMA user_version`.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::model::*;

/// Priority for shared references. Only files used solely by Trash are reclaimable there.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum MediaUse {
    Trash,
    History,
    Protected,
}

fn search_terms(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut term = String::new();
    let mut quoted = false;
    for ch in input.chars() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch.is_whitespace() && !quoted {
            if !term.is_empty() {
                words.push(std::mem::take(&mut term));
            }
        } else {
            term.push(ch);
        }
    }
    if !term.is_empty() {
        words.push(term);
    }
    if words.is_empty() || quoted {
        return vec![input.to_owned()];
    }
    words
}

/// A clip ready to persist, built by the pipeline.
#[derive(Debug, Clone)]
pub struct NewClip {
    pub id: String,
    /// SHA-256 of the normalized content (dedup key).
    pub content_hash: Vec<u8>,
    pub kind: Kind,
    pub subkind: Option<String>,
    pub text: Option<String>,
    pub html: Option<String>,
    pub files: Vec<String>,
    pub image_path: Option<String>,
    pub thumb_path: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub char_count: i64,
    pub line_count: i64,
    pub source_app: Option<String>,
    pub device_id: String,
    pub created_at: Millis,
    pub masked: bool,
    pub expires_at: Option<Millis>,
}

/// Placeholder shown instead of the body of a masked clip.
pub const MASKED_PREVIEW: &str = "••••••";
/// Characters of text kept in [`ClipSummary::preview`].
pub const PREVIEW_CHARS: usize = 400;
/// Default and maximum row counts for [`Store::list`].
pub const DEFAULT_LIST_LIMIT: u32 = 100;
pub const MAX_LIST_LIMIT: u32 = 1000;

// Keep the on-disk view readable by older clients. Store connections shadow
// it with the same predicate using Rust's clock, including sub-tick deadlines
// that SQLite's Windows clock can miss. Evaluate the clock once per statement.
macro_rules! visible_rows {
    ($prefix:literal,$now:literal) => {
        concat!(
            $prefix,
            " visible_clips AS SELECT * FROM clips WHERE pk NOT IN (
       SELECT pk FROM clips WHERE expires_at IS NOT NULL
       AND (masked=1 OR content_hash IN (SELECT content_hash FROM device_only))
       AND expires_at <= ",
            $now,
            "
     );"
        )
    };
}

/// Ordered schema migrations; entry `i` upgrades `user_version` i → i+1.
const MIGRATIONS: &[&str] = &[
    SCHEMA_V1,
    SCHEMA_V2,
    crate::trash::SCHEMA_V3,
    crate::collections::SCHEMA_V4,
    "CREATE TABLE journal_progress (id INTEGER PRIMARY KEY CHECK(id=1), cursor INTEGER NOT NULL);",
    SCHEMA_V6,
    SCHEMA_V7,
    SCHEMA_V8,
    SCHEMA_V9,
    SCHEMA_V10,
    // Reclassify long text with the full disclosure scan in migrate().
    "SELECT 1;",
    "ALTER TABLE clip_paths ADD COLUMN captured_digest BLOB;",
    "CREATE TABLE IF NOT EXISTS copy_dates(
        clip_pk INTEGER NOT NULL REFERENCES clips(pk) ON DELETE CASCADE,
        copied_at INTEGER NOT NULL, PRIMARY KEY(clip_pk,copied_at)
     ) WITHOUT ROWID;
     CREATE INDEX IF NOT EXISTS copy_dates_time ON copy_dates(copied_at,clip_pk);
     CREATE TRIGGER IF NOT EXISTS forget_copy_dates AFTER UPDATE OF masked ON clips
       WHEN new.masked=1 BEGIN DELETE FROM copy_dates WHERE clip_pk=new.pk; END;",
    visible_rows!("DROP VIEW main.visible_clips; CREATE VIEW", "CAST(unixepoch('subsec') * 1000 AS INTEGER)"),
    "CREATE TABLE IF NOT EXISTS inbox_settings(id INTEGER PRIMARY KEY CHECK(id=1),enabled INTEGER NOT NULL);
     CREATE TABLE IF NOT EXISTS inbox(id TEXT PRIMARY KEY,hash BLOB UNIQUE NOT NULL, body TEXT,revision INTEGER NOT NULL,received INTEGER NOT NULL);
     CREATE INDEX IF NOT EXISTS inbox_age ON inbox(received);",
    "CREATE TABLE IF NOT EXISTS clip_labels(
        clip_pk INTEGER NOT NULL REFERENCES clips(pk) ON DELETE CASCADE,
        label TEXT NOT NULL, PRIMARY KEY(clip_pk,label)
     ) WITHOUT ROWID;
     CREATE INDEX IF NOT EXISTS by_label ON clip_labels(label,clip_pk);
     CREATE TRIGGER IF NOT EXISTS clear_private_labels AFTER UPDATE OF masked ON clips
       WHEN new.masked=1 BEGIN DELETE FROM clip_labels WHERE clip_pk=new.pk; END;",
];

const SCHEMA_V10: &str = r#"
ALTER TABLE collections ADD COLUMN device_only INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER private_collection_journal AFTER INSERT ON clip_journal
WHEN new.op='collection' AND EXISTS(SELECT 1 FROM collections WHERE id=new.clip_id AND device_only=1) BEGIN
    DELETE FROM clip_journal WHERE seq=new.seq;
END;
"#;

// Local restrictions are sticky across unpin, delete, restore, duplicate
// capture and settings changes. Hold only the hash in the encrypted DB.
const SCHEMA_V9: &str = r#"
CREATE TABLE device_only (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    content_hash BLOB NOT NULL UNIQUE
);
CREATE INDEX clip_journal_hash ON clip_journal(content_hash);
CREATE TRIGGER private_history AFTER INSERT ON device_only BEGIN
    DELETE FROM clip_journal WHERE content_hash=new.content_hash;
END;
CREATE TRIGGER private_journal AFTER INSERT ON clip_journal
WHEN EXISTS(SELECT 1 FROM device_only WHERE content_hash = new.content_hash) BEGIN
    DELETE FROM clip_journal WHERE seq = new.seq;
END;
"#;

// Separate from clips, Trash and the replication journal. A remote unpin
// invalidates the local name just like a local unpin.
const SCHEMA_V8: &str = r#"
CREATE TABLE favorite_aliases (
    clip_pk INTEGER PRIMARY KEY REFERENCES clips(pk) ON DELETE CASCADE,
    name TEXT NOT NULL,
    normalized TEXT NOT NULL UNIQUE
);
CREATE TRIGGER forget_alias AFTER UPDATE OF pinned, masked ON clips
WHEN new.pinned = 0 OR new.masked = 1 BEGIN
    DELETE FROM favorite_aliases WHERE clip_pk = new.pk;
END;
"#;

pub(crate) const LOCAL_ALIAS: &str = "CASE WHEN c.pinned=1 AND c.masked=0 THEN
    (SELECT name FROM favorite_aliases WHERE clip_pk=c.pk) END";

const SCHEMA_V7: &str = r#"
CREATE INDEX clips_timeline ON clips(last_seen_at DESC, id DESC);
DROP INDEX clips_last_seen;
CREATE INDEX trash_timeline ON trash(deleted_at DESC, id DESC);
DROP INDEX trash_deleted;

-- UPDATE OF fires when a column occurs in SET, even if its value is identical.
DROP TRIGGER clips_fts_au;
CREATE TRIGGER clips_fts_au AFTER UPDATE OF text, files, source_app, masked ON clips
WHEN new.masked IS NOT old.masked OR new.source_app IS NOT old.source_app
  OR new.files IS NOT old.files OR new.text IS NOT old.text BEGIN
    INSERT INTO clips_fts(clips_fts, rowid, text, files, source_app)
    SELECT 'delete', old.pk, old.text, old.files, old.source_app WHERE old.masked = 0;
    INSERT INTO clips_fts(rowid, text, files, source_app)
    SELECT new.pk, new.text, new.files, new.source_app WHERE new.masked = 0;
END;

-- An exact, case-sensitive membership test for preview requests. The
-- relation lives inside the same keyed DB. Trash/delete/restore and sync
-- all go through the same triggers and transactional FK cascades.
CREATE TABLE clip_paths (
    path TEXT NOT NULL,
    clip_pk INTEGER NOT NULL REFERENCES clips(pk) ON DELETE CASCADE,
    PRIMARY KEY(path, clip_pk)
) WITHOUT ROWID;
CREATE INDEX clip_paths_by_clip ON clip_paths(clip_pk);
INSERT OR IGNORE INTO clip_paths(path, clip_pk)
    SELECT j.value, c.pk FROM clips c, json_each(c.files) j
    WHERE c.masked = 0 AND c.files <> '[]' AND j.type = 'text';
CREATE TRIGGER clip_paths_ai AFTER INSERT ON clips WHEN new.masked=0 AND new.files <> '[]' BEGIN
    INSERT INTO clip_paths(path, clip_pk)
    SELECT DISTINCT value, new.pk FROM json_each(new.files) WHERE type = 'text';
END;
CREATE TRIGGER clip_paths_au AFTER UPDATE OF files, masked ON clips
WHEN new.files IS NOT old.files OR new.masked IS NOT old.masked BEGIN
    DELETE FROM clip_paths WHERE clip_pk=old.pk;
    INSERT INTO clip_paths(path, clip_pk)
    SELECT DISTINCT value, new.pk FROM json_each(new.files) WHERE new.masked=0 AND type = 'text';
END;
"#;

/// Old builds explicitly protected saved secrets. Preserve that decision,
/// then start a one-hour grace period when the last protection is removed.
/// New sensitive captures always carry an expiry and cannot be protected.
const SCHEMA_V6: &str = r#"
UPDATE clips SET expires_at = NULL
 WHERE masked = 1 AND (pinned = 1 OR collection_id IS NOT NULL);
CREATE TRIGGER saved_secret_released AFTER UPDATE OF pinned, collection_id ON clips
WHEN new.masked = 1 AND new.expires_at IS NULL AND new.pinned = 0
     AND new.collection_id IS NULL AND (old.pinned = 1 OR old.collection_id IS NOT NULL)
BEGIN
    UPDATE clips SET expires_at = CAST(unixepoch('subsec') * 1000 AS INTEGER) + 3600000
     WHERE pk = new.pk;
END;

-- Enforce the deadline at read time even without a running maintenance thread.
-- Restrict the exclusion set via clips_expires. This avoids loading each body
-- to evaluate the deadline for otherwise covering timeline/count indexes.
CREATE VIEW visible_clips AS SELECT * FROM clips WHERE pk NOT IN (
    SELECT pk FROM clips WHERE expires_at IS NOT NULL AND masked = 1
     AND expires_at <= CAST(unixepoch('subsec') * 1000 AS INTEGER)
);
"#;

const SCHEMA_V1: &str = r#"
CREATE TABLE clips (
    pk           INTEGER PRIMARY KEY,
    id           TEXT    NOT NULL UNIQUE,
    content_hash BLOB    NOT NULL UNIQUE,
    kind         TEXT    NOT NULL,
    subkind      TEXT,
    text         TEXT,
    html         TEXT,
    files        TEXT    NOT NULL DEFAULT '[]',
    image_path   TEXT,
    thumb_path   TEXT,
    width        INTEGER,
    height       INTEGER,
    char_count   INTEGER NOT NULL DEFAULT 0,
    line_count   INTEGER NOT NULL DEFAULT 0,
    source_app   TEXT,
    device_id    TEXT    NOT NULL,
    created_at   INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    copy_count   INTEGER NOT NULL DEFAULT 1,
    pinned       INTEGER NOT NULL DEFAULT 0,
    masked       INTEGER NOT NULL DEFAULT 0,
    expires_at   INTEGER
);
CREATE INDEX clips_last_seen ON clips(last_seen_at DESC);
CREATE INDEX clips_kind_last_seen ON clips(kind, last_seen_at DESC);
CREATE INDEX clips_expires ON clips(expires_at) WHERE expires_at IS NOT NULL;

CREATE VIRTUAL TABLE clips_fts USING fts5(
    text, files, source_app,
    content = 'clips', content_rowid = 'pk',
    tokenize = 'trigram'
);

-- Only unmasked rows are indexed; deletes mirror that condition so the
-- external-content index never sees a 'delete' for a row it doesn't hold.
CREATE TRIGGER clips_fts_ai AFTER INSERT ON clips WHEN new.masked = 0 BEGIN
    INSERT INTO clips_fts(rowid, text, files, source_app)
    VALUES (new.pk, new.text, new.files, new.source_app);
END;
CREATE TRIGGER clips_fts_ad AFTER DELETE ON clips WHEN old.masked = 0 BEGIN
    INSERT INTO clips_fts(clips_fts, rowid, text, files, source_app)
    VALUES ('delete', old.pk, old.text, old.files, old.source_app);
END;
CREATE TRIGGER clips_fts_au AFTER UPDATE OF text, files, source_app, masked ON clips BEGIN
    INSERT INTO clips_fts(clips_fts, rowid, text, files, source_app)
    SELECT 'delete', old.pk, old.text, old.files, old.source_app WHERE old.masked = 0;
    INSERT INTO clips_fts(rowid, text, files, source_app)
    SELECT new.pk, new.text, new.files, new.source_app WHERE new.masked = 0;
END;
"#;

/// v2: local change journal for sync. Triggers record every local insert,
/// repeat copy, pin change and delete of an unmasked clip, so a sync engine
/// can turn them into events even when they happened while it wasn't
/// running (CLI, retention aside). Changes applied *from* sync are written
/// through the quiet helpers in `crate::synced`, which drop their own
/// journal rows in the same transaction (no echo). Masked clips are never
/// journaled, so they never leave the device.
const SCHEMA_V2: &str = r#"
CREATE TABLE clip_journal (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    op           TEXT    NOT NULL,
    clip_id      TEXT    NOT NULL,
    content_hash BLOB    NOT NULL,
    at           INTEGER NOT NULL
);
CREATE INDEX clip_journal_at ON clip_journal(at);

CREATE TRIGGER clip_journal_ai AFTER INSERT ON clips WHEN new.masked = 0 BEGIN
    INSERT INTO clip_journal(op, clip_id, content_hash, at)
    VALUES ('upsert', new.id, new.content_hash, new.last_seen_at);
END;
CREATE TRIGGER clip_journal_au_seen AFTER UPDATE OF last_seen_at, copy_count ON clips
WHEN new.masked = 0
     AND (new.last_seen_at <> old.last_seen_at OR new.copy_count <> old.copy_count) BEGIN
    INSERT INTO clip_journal(op, clip_id, content_hash, at)
    VALUES ('upsert', new.id, new.content_hash, new.last_seen_at);
END;
CREATE TRIGGER clip_journal_au_pin AFTER UPDATE OF pinned ON clips
WHEN new.masked = 0 AND new.pinned <> old.pinned BEGIN
    INSERT INTO clip_journal(op, clip_id, content_hash, at)
    VALUES ('pin', new.id, new.content_hash, CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER clip_journal_ad AFTER DELETE ON clips WHEN old.masked = 0 BEGIN
    INSERT INTO clip_journal(op, clip_id, content_hash, at)
    VALUES ('delete', old.id, old.content_hash, CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
"#;

/// Columns read into a [`ClipSummary`] (see [`summary_from_row`]). Masked
/// rows never have their text read for lists.
pub(crate) const SUMMARY_COLS: &str = "c.id, c.kind, c.subkind, \
     CASE WHEN c.masked THEN NULL ELSE substr(c.text, 1, 401) END, \
     c.char_count, c.line_count, c.files, c.thumb_path, c.width, c.height, \
     c.source_app, c.device_id, c.created_at, c.last_seen_at, c.copy_count, \
     c.pinned, c.masked, c.expires_at, c.collection_id";
pub(crate) const SUMMARY_COL_COUNT: usize = 19;

/// What a repeat copy updates on the existing row.
const BUMP_SET: &str = "last_seen_at = ?2, \
     copy_count = copy_count + 1, \
     source_app = coalesce(?3, source_app), \
     device_id = ?4, \
     expires_at = CASE WHEN expires_at IS NULL OR ?5 IS NULL THEN expires_at \
                       ELSE max(expires_at, ?5) END";

/// Thread-safe handle (internally a mutex-guarded connection), cheap to share
/// behind an `Arc`.
pub struct Store {
    conn: Mutex<Connection>,
    stats_cache: Mutex<Option<StatsSnapshot>>,
}

#[derive(Clone, Copy, PartialEq)]
enum SearchPlan {
    Adaptive,
    Indexed,
    #[cfg(test)]
    Scan,
}

struct StatsSnapshot {
    local: u64,
    external: i64,
    measured: Millis,
    until: Millis,
    value: Stats,
}

impl Store {
    /// Open (creating + migrating if needed) the database at `path`.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create directory {}", parent.display()))?;
        }
        let conn = crate::dbkey::open_connection(path)
            .with_context(|| format!("open database {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // In-memory databases answer "memory"; that's fine.
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
        migrate(&conn)?;
        use rusqlite::functions::FunctionFlags;
        conn.create_scalar_function(
            "ct_now_ms",
            0,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS,
            |_| Ok(crate::now_millis()),
        )?;
        conn.execute_batch(visible_rows!("CREATE TEMP VIEW", "(SELECT ct_now_ms())"))?;
        conn.create_scalar_function(
            "ct_contains",
            2,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| {
                type BoxError = Box<dyn std::error::Error + Send + Sync>;
                let Ok(value) = ctx.get_raw(1).as_str() else {
                    return Ok(false);
                };
                // A byte-exact hit also satisfies the case-insensitive matcher.
                // On misses retain the full Unicode case folding path.
                if let Ok(needle) = ctx.get_raw(0).as_str()
                    && value.contains(needle)
                {
                    return Ok(true);
                }
                let matcher = ctx.get_or_create_aux(0, |arg| -> Result<_, BoxError> {
                    Ok(literal(arg.as_str()?)?)
                })?;
                Ok(matcher.is_match(value))
            },
        )?;
        Ok(Store {
            conn: Mutex::new(conn),
            stats_cache: Mutex::default(),
        })
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock can't leave SQLite half-written
        // (statements are atomic), so a poisoned lock is safe to reuse.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Schema version of the open database.
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    /// Insert, or if `content_hash` already exists bump that row's
    /// last_seen_at = clip.created_at and copy_count += 1.
    /// Returns (id, inserted?).
    pub fn upsert(&self, clip: NewClip) -> Result<(String, bool)> {
        let files = serde_json::to_string(&clip.files)?;
        // In the DO UPDATE clause unqualified columns are the existing row, so
        // BUMP_SET (?1..=?5) is shared with `bump_existing`.
        let sql = format!(
            "INSERT INTO clips (id, content_hash, kind, subkind, text, html, files, \
                 image_path, thumb_path, width, height, char_count, line_count, \
                 source_app, device_id, created_at, last_seen_at, masked, expires_at) \
             VALUES (?6, ?1, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
                 ?3, ?4, ?2, ?2, ?18, ?5) \
             ON CONFLICT(content_hash) DO UPDATE SET {BUMP_SET}, \
                 html = CASE WHEN masked OR excluded.masked THEN NULL ELSE excluded.html END, \
                 masked = max(masked, excluded.masked), \
                 kind = CASE WHEN excluded.masked THEN 'sensitive' ELSE kind END \
             RETURNING id"
        );
        let versions = if clip.kind == Kind::File {
            file_versions(&clip.files)
        } else {
            Vec::new()
        };
        let conn = self.conn();
        let tx = if versions.is_empty() {
            None
        } else {
            Some(conn.unchecked_transaction()?)
        };
        let id: String = conn.query_row(
            &sql,
            params![
                clip.content_hash,
                clip.created_at,
                clip.source_app,
                clip.device_id,
                clip.expires_at,
                clip.id,
                clip.kind.as_str(),
                clip.subkind,
                clip.text,
                clip.html,
                files,
                clip.image_path,
                clip.thumb_path,
                clip.width,
                clip.height,
                clip.char_count,
                clip.line_count,
                clip.masked,
            ],
            |r| r.get(0),
        )?;
        if let Some(tx) = tx {
            for (path, digest) in versions {
                tx.execute("UPDATE clip_paths SET captured_digest=?1 WHERE path=?2 AND clip_pk=(SELECT pk FROM clips WHERE id=?3)",params![digest,path,id])?;
            }
            tx.commit()?;
        }
        let inserted = id == clip.id;
        Ok((id, inserted))
    }

    /// Legacy and restored paths need a fresh copy before sharing.
    pub fn file_matches_capture(&self, id: &str, path: &str, bytes: &[u8]) -> Result<bool> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(bytes);
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM clip_paths p JOIN visible_clips c ON c.pk=p.clip_pk
             WHERE c.id=?1 AND p.path=?2 AND p.captured_digest=?3 AND c.masked=0)",
            params![id, path, &digest[..]],
            |r| r.get(0),
        )?)
    }

    /// Id of the clip with this content hash, if any.
    pub fn id_for_hash(&self, content_hash: &[u8]) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT id FROM clips WHERE content_hash = ?1",
                [content_hash],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Image references for the storage estimate. Callers must enumerate
    /// managed directories independently and never open a database path.
    pub fn media_references(
        &self,
    ) -> Result<std::collections::HashMap<std::path::PathBuf, MediaUse>> {
        let db = self.conn();
        let mut stmt = db.prepare(
            "SELECT image_path, thumb_path, pinned OR collection_id IS NOT NULL, 0
             FROM clips WHERE image_path IS NOT NULL OR thumb_path IS NOT NULL
             UNION ALL SELECT image_path, thumb_path, 0, 1 FROM trash
             WHERE image_path IS NOT NULL OR thumb_path IS NOT NULL",
        )?;
        let mut refs = std::collections::HashMap::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let usage = if row.get::<_, bool>(3)? {
                MediaUse::Trash
            } else if row.get::<_, bool>(2)? {
                MediaUse::Protected
            } else {
                MediaUse::History
            };
            let (image, thumb) = file_pair(row)?;
            for path in [image, thumb].into_iter().flatten() {
                let entry = refs.entry(std::path::PathBuf::from(path)).or_insert(usage);
                *entry = usage.max(*entry);
            }
        }
        Ok(refs)
    }

    /// A confirmed replay changes local recency only. Re-ingesting the
    /// clipboard here could erase HTML, re-share a clip or revive a deletion.
    pub fn note_reuse(&self, id: &str, at: Millis) -> Result<bool> {
        self.quiet(|db| {
            Ok(db.execute(
                "UPDATE clips SET last_seen_at=max(last_seen_at,?2), copy_count=copy_count+1
             WHERE id=?1 AND masked=0 AND kind!='sensitive'
             AND (expires_at IS NULL OR expires_at>(SELECT ct_now_ms()))",
                params![id, at],
            )? == 1)
        })
    }

    /// Bump an existing clip (same effect as an `upsert` that hits a
    /// duplicate) without building a full [`NewClip`]. Returns its id, or
    /// None if no clip has this hash.
    pub(crate) fn bump_existing(
        &self,
        content_hash: &[u8],
        seen_at: Millis,
        source_app: Option<&str>,
        device_id: &str,
        expires_at: Option<Millis>,
    ) -> Result<Option<String>> {
        let sql = format!("UPDATE clips SET {BUMP_SET} WHERE content_hash = ?1 RETURNING id");
        Ok(self
            .conn()
            .query_row(
                &sql,
                params![content_hash, seen_at, source_app, device_id, expires_at],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn list(&self, q: &ListQuery) -> Result<Vec<ClipSummary>> {
        Self::list_on(&self.conn(), q, &[])
    }

    /// Interrupt only this query while holding the connection, and discard
    /// stale queued work before it can begin scanning the history.
    pub fn list_cancellable(
        &self,
        q: &ListQuery,
        cancelled: impl Fn() -> bool + Send + 'static,
    ) -> Result<Vec<ClipSummary>> {
        if cancelled() {
            bail!("Search superseded");
        }
        let mut conn = self.conn();
        if cancelled() {
            bail!("Search superseded");
        }
        conn.progress_handler(1000, Some(cancelled))?;
        let (mut query, mut terms) = (q.clone(), Vec::new());
        if let Some(input) = q.search.as_deref() {
            if let Some(literal) = input.strip_prefix("= ") {
                query.search = Some(literal.into());
            } else if let Some(expr) = input.strip_prefix("? ") {
                terms = search_terms(expr);
                query.search = terms
                    .iter()
                    .position(|t| {
                        !t.starts_with('-')
                            && !t.starts_with("ext:")
                            && !t.starts_with("kind:")
                            && !t.starts_with("source:")
                            && !t.starts_with("label:")
                            && !t.starts_with("expires:")
                            && t != "copies:all"
                    })
                    .map(|i| terms.remove(i));
            }
        }
        let result = Self::list_on(&conn, &query, &terms);
        conn.progress_handler(0, None::<fn() -> bool>)?;
        result
    }

    /// Labels never modify pinning, collection membership or the sync journal.
    pub fn labels(
        &self,
        id: &str,
        seen: Millis,
        edit: Option<(&str, bool)>,
    ) -> Result<Vec<String>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let pk: i64 = tx.query_row(
            "SELECT pk FROM visible_clips WHERE id=?1 AND last_seen_at=?2 AND masked=0 AND kind!='sensitive'",
            params![id,seen], |r| r.get(0)
        ).optional()?.context("Clip changed or unavailable")?;
        if let Some((raw, add)) = edit {
            let label = raw.trim();
            anyhow::ensure!(
                !label.is_empty()
                    && label.chars().count() <= 48
                    && !label.contains('"')
                    && !label.chars().any(char::is_control),
                "Use up to 48 characters without double quotes or control characters"
            );
            if add {
                let count: i64 = tx.query_row(
                    "SELECT count(*) FROM clip_labels WHERE clip_pk=?1",
                    [pk],
                    |r| r.get(0),
                )?;
                anyhow::ensure!(count < 16, "Use up to 16 labels per clip");
                tx.execute(
                    "INSERT OR IGNORE INTO clip_labels VALUES(?1,?2)",
                    params![pk, label],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM clip_labels WHERE clip_pk=?1 AND label=?2",
                    params![pk, label],
                )?;
            }
        }
        let labels = tx
            .prepare("SELECT label FROM clip_labels WHERE clip_pk=?1 ORDER BY label")?
            .query_map([pk], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        tx.commit()?;
        Ok(labels)
    }

    /// Optional local capture timestamps. Never journal or duplicate a body.
    pub fn record_copy_date(&self, id: &str, at: Millis) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("INSERT OR IGNORE INTO copy_dates SELECT pk,?2 FROM visible_clips WHERE id=?1 AND masked=0 AND kind!='sensitive'",params![id,at])?;
        tx.execute("DELETE FROM copy_dates WHERE clip_pk=(SELECT pk FROM clips WHERE id=?1)
            AND copied_at IN (SELECT copied_at FROM copy_dates WHERE clip_pk=(SELECT pk FROM clips WHERE id=?1) ORDER BY copied_at DESC LIMIT -1 OFFSET 32)",[id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn copy_dates(&self, id: &str) -> Result<Vec<Millis>> {
        let conn = self.conn();
        let mut stmt=conn.prepare("SELECT copied_at FROM copy_dates d JOIN visible_clips c ON c.pk=d.clip_pk WHERE c.id=?1 AND c.masked=0 ORDER BY copied_at DESC LIMIT 32")?;
        Ok(stmt
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Saved expressions live alongside encrypted history and never enter the sync journal.
    pub fn saved_searches(
        &self,
        edit: Option<(&str, Option<&str>)>,
    ) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS saved_searches(name TEXT PRIMARY KEY, expression TEXT NOT NULL)")?;
        if let Some((name, value)) = edit {
            let name = name.trim();
            anyhow::ensure!(!name.is_empty() && name.len() <= 128, "Choose a short name");
            if let Some(expr) = value {
                anyhow::ensure!(
                    !expr.trim().is_empty() && expr.len() <= 2048,
                    "Enter a search"
                );
                conn.execute(
                    "INSERT INTO saved_searches VALUES(?1,?2)",
                    params![name, expr],
                )?;
            } else {
                conn.execute("DELETE FROM saved_searches WHERE name=?1", [name])?;
            }
        }
        let mut st = conn.prepare("SELECT name,expression FROM saved_searches ORDER BY name")?;
        Ok(st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn list_on(conn: &Connection, q: &ListQuery, terms: &[String]) -> Result<Vec<ClipSummary>> {
        Self::list_plan(conn, q, terms, SearchPlan::Adaptive)
    }

    fn list_plan(
        conn: &Connection,
        q: &ListQuery,
        terms: &[String],
        plan: SearchPlan,
    ) -> Result<Vec<ClipSummary>> {
        let search = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let select = if search.is_some() {
            "c.pk".to_owned()
        } else {
            format!("{SUMMARY_COLS}, {LOCAL_ALIAS}")
        };
        let mut sql = format!("SELECT {select} FROM visible_clips c WHERE 1 = 1");
        let mut args: Vec<Value> = Vec::new();

        anyhow::ensure!(terms.len() <= 16, "Use at most 16 extra terms");
        let occurrences = terms.iter().any(|t| t == "copies:all");
        for term in terms {
            if term == "copies:all" {
                continue;
            }
            sql.push_str(" AND c.masked=0 AND ");
            let value = if let Some(v) = term.strip_prefix('-') {
                sql.push_str("NOT ");
                v
            } else {
                term
            };
            anyhow::ensure!(!value.is_empty(), "Missing search term");
            if let Some(label) = value.strip_prefix("label:") {
                anyhow::ensure!(!label.trim().is_empty(), "Missing label");
                sql.push_str("EXISTS(SELECT 1 FROM clip_labels WHERE clip_pk=c.pk AND label=?)");
                args.push(Value::Text(label.into()));
            } else if let Some(scope) = value.strip_prefix("expires:") {
                anyhow::ensure!(scope == "scheduled", "Use expires:scheduled");
                sql.push_str("(c.expires_at IS NOT NULL AND c.kind='text' AND c.content_hash IN (SELECT content_hash FROM device_only))");
            } else if let Some(kind) = value.strip_prefix("kind:") {
                anyhow::ensure!(Kind::parse(kind).is_some(), "Unknown clip type");
                sql.push_str("c.kind=?");
                args.push(Value::Text(kind.into()));
            } else if let Some(app) = value.strip_prefix("source:") {
                anyhow::ensure!(!app.is_empty(), "Missing source");
                sql.push_str("coalesce(c.source_app,'')=?");
                args.push(Value::Text(app.into()));
            } else if let Some(ext) = value.strip_prefix("ext:") {
                anyhow::ensure!(
                    !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric()),
                    "Invalid extension"
                );
                sql.push_str("EXISTS(SELECT 1 FROM clip_paths WHERE clip_pk=c.pk AND lower(substr(path,-length(?)))=?)");
                args.extend((0..2).map(|_| Value::Text(format!(".{}", ext.to_ascii_lowercase()))));
            } else {
                sql.push_str("(ct_contains(?,coalesce(c.text,'')) OR ct_contains(?,coalesce(c.source_app,'')) OR EXISTS(SELECT 1 FROM clip_paths WHERE clip_pk=c.pk AND ct_contains(?,path)))");
                args.extend((0..3).map(|_| Value::Text(value.into())));
            }
        }
        if let Some(kind) = q.kind {
            sql.push_str(" AND c.kind = ?");
            args.push(Value::Text(kind.as_str().to_owned()));
        }
        if q.pinned_only {
            sql.push_str(" AND c.pinned = 1");
        }
        if let Some(col) = &q.collection_id {
            sql.push_str(" AND c.collection_id = ?");
            args.push(Value::Text(col.clone()));
        }
        if let Some(app) = &q.source_app {
            sql.push_str(" AND c.source_app = ?");
            args.push(Value::Text(app.clone()));
        }
        if let Some(dev) = &q.device_id {
            sql.push_str(" AND c.device_id = ?");
            args.push(Value::Text(dev.clone()));
        }
        if occurrences {
            anyhow::ensure!(
                q.from.is_some() || q.to.is_some(),
                "Choose a date range for copies:all"
            );
            sql.push_str(" AND c.masked=0 AND c.pk IN (SELECT clip_pk FROM copy_dates WHERE copied_at >= ? AND copied_at < ?)");
            args.push(Value::Integer(q.from.unwrap_or(i64::MIN)));
            args.push(Value::Integer(q.to.unwrap_or(i64::MAX)));
        }
        if let Some(from) = q.from.filter(|_| !occurrences) {
            sql.push_str(" AND c.last_seen_at >= ?");
            args.push(Value::Integer(from));
        }
        if let Some(to) = q.to.filter(|_| !occurrences) {
            sql.push_str(" AND c.last_seen_at < ?");
            args.push(Value::Integer(to));
        }
        match (q.before, q.before_id.as_deref()) {
            (Some(before), Some(before_id)) => {
                // Exact keyset: also continue past rows sharing the timestamp.
                sql.push_str(" AND (c.last_seen_at, c.id) < (?, ?)");
                args.push(Value::Integer(before));
                args.push(Value::Text(before_id.to_owned()));
            }
            (Some(before), None) => {
                sql.push_str(" AND c.last_seen_at < ?");
                args.push(Value::Integer(before));
            }
            (None, _) => {}
        }
        let mut sampled = false;
        if let Some(search) = search {
            sql.push_str(" AND c.masked = 0");
            // Use FTS to narrow ordinary queries, including JSON-escaped paths.
            // A shared literal check also rejects hits in JSON punctuation and
            // handles short strings, for which there is no trigram.
            if search.chars().take(3).count() == 3 && !search.contains('\0') {
                // An FTS posting probe avoids scanning any bodies for rare terms.
                // Its result only selects a plan. It never controls visibility.
                sampled = plan == SearchPlan::Adaptive && terms.is_empty() && q.before.is_none()
                    && conn.query_row("SELECT EXISTS(SELECT 1 FROM clips_fts WHERE clips_fts MATCH ?1 LIMIT 1 OFFSET 256)",
                        [fts_phrase(search)], |r| r.get::<_,bool>(0))?;
                if sampled {
                    // Try the newest rows first. A full page is already the correct
                    // answer. Never return a partial sample for sparse searches.
                    let limit = q.limit.unwrap_or(DEFAULT_LIST_LIMIT).min(MAX_LIST_LIMIT);
                    sql.push_str(" AND c.pk IN (SELECT pk FROM clips ORDER BY last_seen_at DESC,id DESC LIMIT ?)");
                    args.push(Value::Integer(i64::from(limit) * 2));
                } else if matches!(plan, SearchPlan::Adaptive | SearchPlan::Indexed) {
                    sql.push_str(" AND c.pk IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ? UNION ALL SELECT clip_pk FROM favorite_aliases WHERE ct_contains(?,name))");
                    let json = serde_json::to_string(search)?;
                    let escaped = &json[1..json.len() - 1];
                    let mut phrase = fts_phrase(search);
                    if escaped != search {
                        phrase.push_str(" OR files : ");
                        phrase.push_str(&fts_phrase(escaped));
                    }
                    args.push(Value::Text(phrase));
                    args.push(Value::Text(search.to_owned()));
                }
            }
            sql.push_str(
                " AND ((c.pinned=1 AND EXISTS (SELECT 1 FROM favorite_aliases
                    WHERE clip_pk = c.pk AND ct_contains(?,name)))
                    OR ct_contains(?, c.text) OR ct_contains(?, c.source_app)
                OR (c.files <> '[]' AND EXISTS (SELECT 1 FROM clip_paths paths
                    WHERE paths.clip_pk = c.pk AND ct_contains(?, paths.path))))",
            );
            args.extend((0..4).map(|_| Value::Text(search.to_owned())));
        }
        // Timeline order even for searches: results line up with the history
        // the user scrolls, and keyset pagination via `before` stays valid.
        sql.push_str(" ORDER BY c.last_seen_at DESC, c.id DESC LIMIT ?");
        let limit = q.limit.unwrap_or(DEFAULT_LIST_LIMIT).min(MAX_LIST_LIMIT);
        args.push(Value::Integer(i64::from(limit)));

        // Sort only keys when filtering. Read bodies for the selected page
        // inside this single statement, never across IPC or in N+1 queries.
        if search.is_some() {
            sql = format!(
                "WITH hits AS MATERIALIZED ({sql})
                SELECT {SUMMARY_COLS}, {LOCAL_ALIAS}, c.text FROM hits CROSS JOIN clips c ON hits.pk = c.pk"
            );
        }
        let mut stmt = conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(params_from_iter(args))?;
        let matcher = search.map(literal).transpose()?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let mut summary = local_summary(row)?;
            if let Some(re) = &matcher {
                let body = row.get_ref(SUMMARY_COL_COUNT + 1)?.as_str_or_null()?;
                summary.match_context = summary
                    .alias
                    .as_deref()
                    .and_then(|s| excerpt("alias", s, re))
                    .or_else(|| body.and_then(|s| excerpt("text", s, re)))
                    .or_else(|| {
                        summary
                            .source_app
                            .as_deref()
                            .and_then(|s| excerpt("source_app", s, re))
                    })
                    .or_else(|| summary.files.iter().find_map(|s| excerpt("files", s, re)));
            }
            out.push(summary);
        }
        if sampled && out.len() < limit as usize {
            drop(rows);
            drop(stmt);
            return Self::list_plan(conn, q, terms, SearchPlan::Indexed);
        }
        // Never put the full bodies in an SQLite sort buffer. Match the BINARY
        // ordering of the keyset on the bounded page of summary rows.
        if search.is_some() {
            out.sort_unstable_by(|a, b| (b.last_seen_at, &b.id).cmp(&(a.last_seen_at, &a.id)));
        }
        Ok(out)
    }

    /// Rename a favorite locally. The normalized value enforces uniqueness
    /// even when two windows race to claim the same name.
    pub fn set_alias(&self, id: &str, alias: Option<&str>) -> Result<()> {
        let conn = self.conn();
        let Some(name) = alias.map(str::trim).filter(|name| !name.is_empty()) else {
            conn.execute(
                "DELETE FROM favorite_aliases WHERE clip_pk=(SELECT pk FROM clips WHERE id=?1)",
                [id],
            )?;
            return Ok(());
        };
        if name.chars().count() > 80 || name.chars().any(char::is_control) {
            bail!("Use a single line with up to 80 characters");
        }
        let changed = conn
            .execute(
                "INSERT INTO favorite_aliases(clip_pk,name,normalized)
          SELECT pk,?2,?3 FROM visible_clips WHERE id=?1 AND pinned=1 AND masked=0
          ON CONFLICT(clip_pk) DO UPDATE SET name=excluded.name,normalized=excluded.normalized",
                params![id, name, name.to_lowercase()],
            )
            .map_err(|e| {
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
                    anyhow::anyhow!("Another favorite already has that name")
                } else {
                    e.into()
                }
            })?;
        if changed == 0 {
            bail!("Only non-sensitive favorites can be named");
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<Clip>> {
        let sql = format!(
            "SELECT {SUMMARY_COLS}, {LOCAL_ALIAS}, c.text, c.html, c.image_path FROM visible_clips c WHERE c.id = ?1"
        );
        Ok(self
            .conn()
            .query_row(&sql, [id], |r| {
                Ok(Clip {
                    summary: local_summary(r)?,
                    text: r.get(SUMMARY_COL_COUNT + 1)?,
                    html: crate::classify::safe_html(r.get(SUMMARY_COL_COUNT + 2)?),
                    image_path: r.get(SUMMARY_COL_COUNT + 3)?,
                })
            })
            .optional()?)
    }

    /// Ids starting with `prefix` (case-insensitive, ULIDs are uppercase),
    /// newest first, at most `limit`. Lets CLI users type a short id.
    pub fn ids_with_prefix(&self, prefix: &str, limit: u32) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id FROM visible_clips WHERE id LIKE ?1 ESCAPE '\\' \
             ORDER BY last_seen_at DESC LIMIT ?2",
        )?;
        let pattern = format!("{}%", like_escape(&prefix.to_uppercase()));
        let rows = stmt.query_map(params![pattern, limit], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Errors if no clip has this id.
    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE clips SET pinned = ?2 WHERE id = ?1 AND (masked = 0 OR ?2 = 0)",
            params![id, pinned],
        )?;
        if n == 0 {
            bail!(
                "The clip no longer exists or cannot be added to favorites because it is sensitive"
            );
        }
        Ok(())
    }

    /// Delete a clip. Returns paths of image/thumbnail files the caller
    /// should remove from disk. Deleting an unknown id is a no-op.
    pub fn delete(&self, id: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("DELETE FROM clips WHERE id = ?1 RETURNING image_path, thumb_path")?;
        let rows = stmt.query_map([id], file_pair)?;
        collect_paths(rows)
    }

    /// True when some clip in the history lists exactly this file path
    /// (a copied file, or the file a screenshot was linked to). The desktop
    /// app only previews files the user actually copied.
    pub fn has_file(&self, path: &str) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM clip_paths WHERE path = ?1)",
            [path],
            |r| r.get(0),
        )?)
    }

    /// How many clips [`Store::clear`] would remove right now.
    pub fn count_clearable(&self, keep_pinned: bool) -> Result<i64> {
        let sql = if keep_pinned {
            "SELECT count(*) FROM clips WHERE pinned = 0 AND collection_id IS NULL"
        } else {
            "SELECT count(*) FROM clips"
        };
        Ok(self.conn().query_row(sql, [], |r| r.get(0))?)
    }

    /// Delete every clip (except pinned and collection ones when
    /// `keep_pinned`). Returns
    /// paths of image/thumbnail files the caller should remove from disk.
    /// The delete triggers journal a tombstone per unmasked clip, so a sync
    /// engine will propagate them; use `Pipeline::clear_history` for the
    /// local-only variant.
    pub fn clear(&self, keep_pinned: bool) -> Result<Vec<String>> {
        Ok(clear_rows(&self.conn(), keep_pinned)?.1)
    }

    pub fn stats(&self) -> Result<Stats> {
        let mut db = self.conn();
        let tx = db.transaction()?;
        // total_changes observes writes by this handle, data_version observes
        // commits by other handles. Both are scoped to a single SQLite connection.
        // A grant can expire without a write. Never reuse unscoped aggregates
        // or cache an answer on the assistant's restricted connection.
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM temp.sqlite_schema WHERE name='assistant_scope')",
            [],
            |row| row.get::<_, bool>(0),
        )? {
            return Self::compute_stats(&tx);
        }
        let local = tx.total_changes();
        let external: i64 = tx.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let now = crate::now_millis();
        let mut cache = self.stats_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.as_ref()
            && entry.local == local
            && entry.external == external
            && (entry.measured..entry.until).contains(&now)
        {
            return Ok(entry.value.clone());
        }
        let value = Self::compute_stats(&tx)?;
        let until = tx
            .query_row(
                "SELECT min(deadline) FROM (
                SELECT min(expires_at) deadline FROM clips WHERE expires_at > ?1
                UNION ALL SELECT min(expires_at) FROM trash WHERE expires_at > ?1
             )",
                [now],
                |r| r.get::<_, Option<i64>>(0),
            )?
            .unwrap_or(i64::MAX);
        tx.commit()?;
        *cache = Some(StatsSnapshot {
            local,
            external,
            measured: now,
            until,
            value: value.clone(),
        });
        Ok(value)
    }

    fn compute_stats(conn: &Connection) -> Result<Stats> {
        let total = conn.query_row("SELECT count(*) FROM visible_clips", [], |r| r.get(0))?;
        let pinned = conn.query_row(
            "SELECT count(*) FROM visible_clips WHERE pinned = 1",
            [],
            |r| r.get(0),
        )?;
        let by_kind = conn
            .prepare(
                "SELECT kind, count(*) AS n FROM visible_clips GROUP BY kind ORDER BY n DESC, kind",
            )?
            .query_map([], |r| {
                Ok((kind_from_db(&r.get::<_, String>(0)?), r.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let top_apps = conn
            .prepare(
                "SELECT source_app, count(*) AS n FROM visible_clips WHERE source_app IS NOT NULL \
                 GROUP BY source_app ORDER BY n DESC, source_app LIMIT 10",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let trashed = conn.query_row("SELECT count(*) FROM trash WHERE expires_at IS NULL OR expires_at>(SELECT ct_now_ms())", [], |r| r.get(0))?;
        let by_device = conn
            .prepare(
                "SELECT device_id, count(*) AS n FROM visible_clips GROUP BY device_id ORDER BY n DESC, device_id",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Stats {
            total,
            by_kind,
            pinned,
            top_apps,
            trashed,
            by_device,
        })
    }

    /// Per-local-day counts over last_seen_at in [from, to).
    pub fn day_counts(&self, from: Millis, to: Millis) -> Result<Vec<DayCount>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT date(last_seen_at / 1000, 'unixepoch', 'localtime') AS day, count(*) \
             FROM visible_clips WHERE last_seen_at >= ?1 AND last_seen_at < ?2 \
             GROUP BY day ORDER BY day",
        )?;
        let rows = stmt.query_map([from, to], |r| {
            Ok(DayCount {
                day: r.get(0)?,
                count: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Local ordinary text only. A shared item must never be silently
    /// converted to a sync deletion, or a secret given a longer lifetime.
    pub fn set_local_deadline(
        &self,
        id: &str,
        seen: Millis,
        deadline: Option<Millis>,
    ) -> Result<()> {
        let now = crate::now_millis();
        anyhow::ensure!(deadline.is_none_or(|d| d > now), "Choose a future time");
        let changed = self.conn().execute(
            "UPDATE clips SET expires_at=?1 WHERE id=?2 AND last_seen_at=?3
            AND masked=0 AND kind IN ('text','link','contact','color','code')
            AND (expires_at IS NULL OR expires_at>?4)
            AND content_hash IN (SELECT content_hash FROM device_only)",
            params![deadline, id, seen, now],
        )?;
        anyhow::ensure!(changed == 1, "Choose an unchanged, device-only text item");
        Ok(())
    }

    /// Delete clips whose expires_at <= now. Returns file paths to remove.
    pub fn prune_expired(&self, now: Millis) -> Result<Vec<String>> {
        Ok(self.prune_expired_counted(now)?.1)
    }

    /// Like [`Store::prune_expired`], also returning how many rows went.
    /// Favorites and collections protect ordinary clips from pruning.
    pub fn prune_expired_counted(&self, now: Millis) -> Result<(usize, Vec<String>)> {
        delete_returning_paths(
            &self.conn(),
            "DELETE FROM clips WHERE expires_at IS NOT NULL AND expires_at <= ?1
             AND (masked = 1 OR (pinned = 0 AND collection_id IS NULL) OR content_hash IN (SELECT content_hash FROM device_only))
             RETURNING image_path, thumb_path",
            [now],
        )
    }

    /// Credit clips copied on device `from` to device `to` (the same phone
    /// paired again under a new id). Local only: not journaled or synced.
    /// Returns how many clips (trash included) changed.
    pub fn reassign_device(&self, from: &str, to: &str) -> Result<usize> {
        let conn = self.conn();
        let n = conn.execute(
            "UPDATE clips SET device_id = ?2 WHERE device_id = ?1",
            params![from, to],
        )?;
        let t = conn.execute(
            "UPDATE trash SET device_id = ?2 WHERE device_id = ?1",
            params![from, to],
        )?;
        Ok(n + t)
    }

    /// Distinct source apps, most used first.
    pub fn source_apps(&self) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT source_app FROM visible_clips WHERE source_app IS NOT NULL \
             GROUP BY source_app ORDER BY count(*) DESC, source_app",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

// Read one body at a time. Only rows that could have exceeded the old
// classifier prefix require another scan. Keep both history and Trash local.
fn protect_legacy_text(tx: &Connection) -> Result<()> {
    for table in ["clips", "trash"] {
        let mut scan = tx.prepare(&format!(
            "SELECT rowid, text, content_hash FROM {table}
             WHERE masked=0 AND length(CAST(text AS BLOB)) > ?1 AND rowid > ?2
             ORDER BY rowid LIMIT 1"
        ))?;
        let mut after = i64::MIN;
        while let Some((row, text, hash)) = scan
            .query_row(
                params![crate::classify::MAX_ANALYZE_CHARS as i64, after],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()?
        {
            after = row;
            let class = crate::classify_text(&text);
            if class.kind != Kind::Sensitive {
                continue;
            }
            tx.execute(
                "INSERT OR IGNORE INTO device_only(content_hash) VALUES(?1)",
                [&hash],
            )?;
            tx.execute(
                &format!(
                    "UPDATE {table} SET masked=1, kind='sensitive', subkind=?1, html=NULL,
                 expires_at=CASE WHEN pinned=1 OR collection_id IS NOT NULL THEN NULL
                 ELSE CAST(unixepoch('subsec')*1000 AS INTEGER)+3600000 END WHERE rowid=?2"
                ),
                params![class.subkind, row],
            )?;
        }
    }
    Ok(())
}

/// Budget reads across a selection. Unavailable and oversized files stay
/// useful locally but cannot be served without a captured version.
fn file_versions(paths: &[String]) -> Vec<(&str, Option<Vec<u8>>)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut remaining = 64 * 1024 * 1024u64;
    paths
        .iter()
        .map(|path| {
            let digest = (|| {
                // Clipboard paths can be remote or device namespaces on Windows.
                // Avoid opening them automatically to compute a fingerprint.
                #[cfg(windows)]
                {
                    use std::path::{Component, Prefix};
                    let Some(Component::Prefix(prefix)) = Path::new(path).components().next()
                    else {
                        return None;
                    };
                    if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
                        return None;
                    }
                }
                if !Path::new(path).is_absolute()
                    || !std::fs::symlink_metadata(path).ok()?.is_file()
                {
                    return None;
                }
                let file = std::fs::File::open(path).ok()?;
                let length = file.metadata().ok()?.len();
                if length > remaining {
                    return None;
                }
                remaining -= length;
                let mut hasher = Sha256::new();
                let mut reader = file.take(length + 1);
                let mut buf = [0u8; 16384];
                let mut size = 0;
                loop {
                    let n = reader.read(&mut buf).ok()?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                    size += n as u64;
                }
                (size == length).then(|| hasher.finalize().to_vec())
            })();
            (path.as_str(), digest)
        })
        .collect()
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let latest = MIGRATIONS.len() as i64;
    if version > latest {
        bail!("database schema v{version} is newer than this build supports (v{latest})");
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)
            .with_context(|| format!("migrate schema to v{}", i + 1))?;
        if i + 1 == 11 {
            protect_legacy_text(&tx)?;
        }
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub(crate) fn local_summary(row: &Row<'_>) -> rusqlite::Result<ClipSummary> {
    let mut summary = summary_from_row(row)?;
    summary.alias = row.get(SUMMARY_COL_COUNT)?;
    Ok(summary)
}

pub(crate) fn summary_from_row(r: &Row<'_>) -> rusqlite::Result<ClipSummary> {
    let masked: bool = r.get(16)?;
    let (preview, truncated) = if masked {
        (MASKED_PREVIEW.to_owned(), false)
    } else {
        make_preview(r.get::<_, Option<String>>(3)?.unwrap_or_default())
    };
    let files: String = r.get(6)?;
    Ok(ClipSummary {
        alias: None,
        match_context: None,
        id: r.get(0)?,
        kind: kind_from_db(&r.get::<_, String>(1)?),
        subkind: r.get(2)?,
        preview,
        truncated,
        char_count: r.get(4)?,
        line_count: r.get(5)?,
        files: serde_json::from_str(&files).unwrap_or_default(),
        thumb_path: r.get(7)?,
        width: r.get(8)?,
        height: r.get(9)?,
        source_app: r.get(10)?,
        device_id: r.get(11)?,
        created_at: r.get(12)?,
        last_seen_at: r.get(13)?,
        copy_count: r.get(14)?,
        pinned: r.get(15)?,
        masked,
        expires_at: r.get(17)?,
        collection_id: r.get(18)?,
    })
}

/// First [`PREVIEW_CHARS`] chars of `text` (char-boundary safe).
fn make_preview(mut text: String) -> (String, bool) {
    match text.char_indices().nth(PREVIEW_CHARS) {
        Some((cut, _)) => {
            text.truncate(cut);
            (text, true)
        }
        None => (text, false),
    }
}

fn kind_from_db(s: &str) -> Kind {
    Kind::parse(s).unwrap_or(Kind::Text)
}

/// Shared by [`Store::clear`] and the quiet (unjournaled) clear. Returns
/// (rows removed, file paths to delete).
pub(crate) fn clear_rows(conn: &Connection, keep_pinned: bool) -> Result<(usize, Vec<String>)> {
    let sql = if keep_pinned {
        "DELETE FROM clips WHERE pinned = 0 AND collection_id IS NULL \
         RETURNING image_path, thumb_path"
    } else {
        "DELETE FROM clips RETURNING image_path, thumb_path"
    };
    delete_returning_paths(conn, sql, [])
}

pub(crate) fn retention_rows(
    conn: &Connection,
    cutoff: Millis,
    limit: u32,
) -> Result<(usize, Vec<String>)> {
    delete_returning_paths(
        conn,
        "DELETE FROM clips WHERE pk IN (
             SELECT pk FROM clips WHERE last_seen_at < ?1 AND pinned = 0 AND collection_id IS NULL
             AND NOT (masked=0 AND expires_at IS NOT NULL AND content_hash IN (SELECT content_hash FROM device_only))
             ORDER BY last_seen_at LIMIT ?2
         ) RETURNING image_path, thumb_path",
        params![cutoff, limit],
    )
}

fn delete_returning_paths(
    conn: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
) -> Result<(usize, Vec<String>)> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(args, file_pair)?;
    let mut count = 0;
    let paths = collect_paths(rows.inspect(|_| count += 1))?;
    Ok((count, paths))
}

type FilePair = (Option<String>, Option<String>);

fn file_pair(r: &Row<'_>) -> rusqlite::Result<FilePair> {
    Ok((r.get(0)?, r.get(1)?))
}

fn collect_paths(rows: impl Iterator<Item = rusqlite::Result<FilePair>>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for row in rows {
        let (a, b) = row?;
        out.extend(a);
        out.extend(b);
    }
    Ok(out)
}

/// User text as a single FTS5 phrase. Inside double quotes everything is
/// literal except `"`, which is escaped by doubling, so no query syntax
/// (operators, column filters, `*`, `NEAR`) can be injected.
fn fts_phrase(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn literal(search: &str) -> Result<regex::Regex, regex::Error> {
    regex::RegexBuilder::new(&regex::escape(search))
        .case_insensitive(true)
        .build()
}

fn excerpt(field: &str, value: &str, re: &regex::Regex) -> Option<MatchContext> {
    let hit = re.find(value)?;
    let prefix = &value[..hit.start()];
    let start = prefix.char_indices().rev().nth(63).map_or(0, |(i, _)| i);
    Some(MatchContext {
        field: field.to_owned(),
        before: prefix[start..].to_owned(),
        hit: hit.as_str().chars().take(128).collect(),
        after: value[hit.end()..].chars().take(64).collect(),
        line: (field == "text").then(|| 1 + prefix.bytes().filter(|b| *b == b'\n').count()),
    })
}

/// Escape LIKE wildcards (`%`, `_`) and the escape char itself.
fn like_escape(s: &str) -> String {
    let mut p = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            p.push('\\');
        }
        p.push(ch);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_clip(id: &str, text: &str, at: Millis) -> NewClip {
        NewClip {
            id: id.to_owned(),
            content_hash: format!("hash:{text}").into_bytes(),
            kind: Kind::Text,
            subkind: None,
            text: Some(text.to_owned()),
            html: None,
            files: vec![],
            image_path: None,
            thumb_path: None,
            width: None,
            height: None,
            char_count: text.chars().count() as i64,
            line_count: text.lines().count() as i64,
            source_app: Some("notepad.exe".to_owned()),
            device_id: "dev1".to_owned(),
            created_at: at,
            masked: false,
            expires_at: None,
        }
    }

    fn ids(rows: &[ClipSummary]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    fn search(store: &Store, s: &str) -> Vec<String> {
        store
            .list(&ListQuery {
                search: Some(s.to_owned()),
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect()
    }

    #[test]
    fn copy_dates_are_local_bounded_and_deleted_with_parent() {
        let s = Store::open_in_memory().unwrap();
        s.upsert(text_clip("fixture", "a sample", 500)).unwrap();
        let head = s.journal_head().unwrap();
        for t in 1..=40 {
            s.record_copy_date("fixture", t).unwrap();
        }
        assert_eq!(
            s.copy_dates("fixture").unwrap(),
            (9..=40).rev().collect::<Vec<_>>()
        );
        let q = ListQuery {
            search: Some("? copies:all sample".into()),
            from: Some(10),
            to: Some(15),
            ..Default::default()
        };
        assert_eq!(
            ids(&s.list_cancellable(&q, || false).unwrap()),
            vec!["fixture"]
        );
        assert_eq!(head, s.journal_head().unwrap());
        s.delete("fixture").unwrap();
        assert_eq!(
            s.conn()
                .query_row("SELECT count(*) FROM copy_dates", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn protected_and_history_refs_override_trash_estimates() {
        let s = Store::open_in_memory().unwrap();
        let mut clip = text_clip("one", "sample", 12);
        clip.image_path = Some("shared".into());
        clip.thumb_path = Some("thumbnail".into());
        s.upsert(clip).unwrap();
        let path = std::path::Path::new("shared");
        assert_eq!(s.media_references().unwrap()[path], MediaUse::History);
        s.set_pinned("one", true).unwrap();
        assert_eq!(s.media_references().unwrap()[path], MediaUse::Protected);
        assert_eq!(
            s.media_references().unwrap()[std::path::Path::new("thumbnail")],
            MediaUse::Protected
        );
    }

    #[test]
    fn reuse_preserves_format_dates_and_journal() {
        let s = Store::open_in_memory().unwrap();
        let mut clip = text_clip("item", "sample", 12);
        clip.html = Some("<b>sample</b>".into());
        s.upsert(clip).unwrap();
        s.record_copy_date("item", 12).unwrap();
        let head = s.journal_head().unwrap();
        assert!(s.note_reuse("item", 30).unwrap());
        let row = s.get("item").unwrap().unwrap();
        assert_eq!(row.html.as_deref(), Some("<b>sample</b>"));
        assert_eq!(row.summary.last_seen_at, 30);
        assert_eq!(s.copy_dates("item").unwrap(), [12]);
        assert_eq!(s.journal_head().unwrap(), head);
        let mut latest = 30;
        for (index, at) in [0, 30, 31, 12, 99, i64::MAX, i64::MIN]
            .into_iter()
            .enumerate()
        {
            assert!(s.note_reuse("item", at).unwrap());
            let row = s.get("item").unwrap().unwrap();
            latest = latest.max(at);
            assert_eq!(row.summary.last_seen_at, latest);
            assert_eq!(row.summary.copy_count, index as i64 + 3);
            assert_eq!(row.summary.source_app.as_deref(), Some("notepad.exe"));
            assert_eq!(row.html.as_deref(), Some("<b>sample</b>"));
            assert_eq!(s.copy_dates("item").unwrap(), [12]);
            assert_eq!(s.journal_head().unwrap(), head);
        }
        s.delete("item").unwrap();
        assert!(!s.note_reuse("item", 40).unwrap());
    }

    #[test]
    fn independent_labels_are_local_revision_checked_and_deleted_with_parent() {
        let s = Store::open_in_memory().unwrap();
        s.upsert(text_clip("item", "a sample", 12)).unwrap();
        let head = s.journal_head().unwrap();
        assert!(s.labels("item", 11, Some(("work", true))).is_err());
        s.labels("item", 12, Some(("work", true))).unwrap();
        assert_eq!(
            s.labels("item", 12, Some(("field notes", true))).unwrap(),
            ["field notes", "work"]
        );
        let query = ListQuery {
            search: Some(r#"? label:work label:"field notes""#.into()),
            ..Default::default()
        };
        assert_eq!(
            ids(&s.list_cancellable(&query, || false).unwrap()),
            vec!["item"]
        );
        s.labels("item", 12, Some(("work", false))).unwrap();
        assert!(s.list_cancellable(&query, || false).unwrap().is_empty());
        assert_eq!(s.journal_head().unwrap(), head);
        s.delete("item").unwrap();
        assert_eq!(
            s.conn()
                .query_row("SELECT count(*) FROM clip_labels", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    #[ignore = "manual release profile, synthetic clips"]
    fn history_profile() {
        use std::time::Instant;
        let s = Store::open_in_memory().unwrap();
        let n: usize = std::env::var("CT_ROWS")
            .unwrap_or_else(|_| "50000".into())
            .parse()
            .unwrap();
        let start = Instant::now();
        s.conn().execute_batch("BEGIN").unwrap();
        for i in 0..n {
            let id = format!("row{i:08}");
            let prefix = if i % 1000 == 0 { "rare" } else { "notes" };
            s.upsert(text_clip(
                &id,
                &format!("{prefix} weekly meeting https://example.org/project/{i}"),
                (i / 10) as i64,
            ))
            .unwrap();
        }
        s.conn().execute_batch("COMMIT").unwrap();
        println!("fixture,{n},{}", start.elapsed().as_millis());
        for term in ["", "weekly", "notes", "rare", "absent", "we"] {
            let q = ListQuery {
                search: (!term.is_empty()).then(|| term.into()),
                limit: Some(50),
                ..Default::default()
            };
            let conn = s.conn();
            let baseline = Store::list_plan(&conn, &q, &[], SearchPlan::Indexed).unwrap();
            for (name, plan) in [
                ("fts", SearchPlan::Indexed),
                ("scan", SearchPlan::Scan),
                ("adaptive", SearchPlan::Adaptive),
            ] {
                let mut samples = Vec::new();
                for _ in 0..11 {
                    let now = Instant::now();
                    let result = Store::list_plan(&conn, &q, &[], plan).unwrap();
                    samples.push(now.elapsed().as_micros());
                    assert_eq!(ids(&result), ids(&baseline));
                }
                samples.sort_unstable();
                println!("{name},{term},{},{}", samples[5], samples[10]);
            }
        }
        let mut cold = Vec::new();
        for _ in 0..11 {
            let now = Instant::now();
            assert_eq!(Store::compute_stats(&s.conn()).unwrap().total, n as i64);
            cold.push(now.elapsed().as_micros());
        }
        cold.sort_unstable();
        println!("uncached,all,{},{}", cold[5], cold[10]);
        let _ = s.stats().unwrap();
        let mut samples = Vec::new();
        for _ in 0..11 {
            let now = Instant::now();
            assert_eq!(s.stats().unwrap().total, n as i64);
            samples.push(now.elapsed().as_micros());
        }
        samples.sort_unstable();
        println!("stats,all,{},{}", samples[5], samples[10]);
    }

    #[test]
    fn smart_search_and_saved_expressions() {
        let s = Store::open_in_memory().unwrap();
        let mut row = text_clip("file", "weekly notes new", 1);
        row.kind = Kind::File;
        row.files = vec!["/tmp/notes.PDF".into()];
        s.upsert(row).unwrap();
        s.upsert(text_clip("literal", "? yesterday", 2)).unwrap();
        let find = |term: &str| {
            s.list_cancellable(
                &ListQuery {
                    search: Some(term.into()),
                    ..Default::default()
                },
                || false,
            )
            .unwrap()
        };
        let expr = r#"? new "weekly notes" ext:pdf -draft"#;
        assert_eq!(ids(&find(expr)), vec!["file"]);
        assert!(find("? weekly -notes").is_empty());
        assert_eq!(ids(&find("? kind:file source:notepad.exe")), vec!["file"]);
        assert!(find("? kind:file source:other").is_empty());
        assert_eq!(ids(&find("= ? yesterday")), vec!["literal"]);
        assert_eq!(
            s.saved_searches(Some(("notes", Some(expr)))).unwrap()[0].1,
            expr
        );
        assert!(s.saved_searches(Some(("notes", None))).unwrap().is_empty());
        assert_eq!(ids(&find(expr)), vec!["file"]);
    }

    #[test]
    fn legacy_long_secret_is_removed_from_search_and_pending_sync() {
        let store = Store::open_in_memory().unwrap();
        let value = format!("{} AKIAIOSFODNN7EXAMPLE", "x".repeat(21_000));
        store.upsert(text_clip("legacy", &value, 1)).unwrap();
        store
            .conn()
            .pragma_update(None, "user_version", 10)
            .unwrap();
        store
            .conn()
            .execute_batch("ALTER TABLE clip_paths DROP COLUMN captured_digest")
            .unwrap();
        migrate(&store.conn()).unwrap();
        assert!(store.get("legacy").unwrap().unwrap().summary.masked);
        assert!(search(&store, "AKIA").is_empty());
        assert!(store.journal_since(0, 10).unwrap().is_empty());
    }

    #[test]
    fn migrates_to_latest_and_reopens() {
        let dir = std::env::temp_dir().join(format!("clipd-store-{}", ulid::Ulid::generate()));
        let path = dir.join("clips.db");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
            store.upsert(text_clip("a", "hello", 1)).unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.get("a").unwrap().unwrap().text.as_deref(),
            Some("hello")
        );
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn upsert_dedups_and_bumps() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(
            store.upsert(text_clip("a", "hello", 100)).unwrap(),
            ("a".to_owned(), true)
        );
        let mut again = text_clip("b", "hello", 200);
        again.source_app = Some("code.exe".to_owned());
        again.device_id = "dev2".to_owned();
        assert_eq!(store.upsert(again).unwrap(), ("a".to_owned(), false));

        let clip = store.get("a").unwrap().unwrap().summary;
        assert_eq!(clip.copy_count, 2);
        assert_eq!(clip.created_at, 100);
        assert_eq!(clip.last_seen_at, 200);
        assert_eq!(clip.source_app.as_deref(), Some("code.exe"));
        assert_eq!(clip.device_id, "dev2");
        assert!(store.get("b").unwrap().is_none());
        assert_eq!(store.list(&ListQuery::default()).unwrap().len(), 1);
        // The re-indexed row is still searchable under its new source app.
        assert_eq!(search(&store, "code.exe"), vec!["a"]);
        assert!(search(&store, "notepad").is_empty());
    }

    #[test]
    fn bump_existing_only_touches_known_hashes() {
        let store = Store::open_in_memory().unwrap();
        store.upsert(text_clip("a", "x", 1)).unwrap();
        let hash = b"hash:x".to_vec();
        assert_eq!(
            store.bump_existing(&hash, 5, None, "dev1", None).unwrap(),
            Some("a".to_owned())
        );
        assert_eq!(
            store.bump_existing(b"nope", 5, None, "d", None).unwrap(),
            None
        );
        let s = store.get("a").unwrap().unwrap().summary;
        assert_eq!((s.copy_count, s.last_seen_at), (2, 5));
        assert_eq!(s.source_app.as_deref(), Some("notepad.exe"));
        assert_eq!(store.id_for_hash(&hash).unwrap().as_deref(), Some("a"));
    }

    #[test]
    fn list_filters_and_orders() {
        let store = Store::open_in_memory().unwrap();
        store.upsert(text_clip("t1", "one", 10)).unwrap();
        let mut link = text_clip("l1", "https://example.com", 20);
        link.kind = Kind::Link;
        link.subkind = Some("example.com".into());
        link.source_app = Some("chrome.exe".into());
        store.upsert(link).unwrap();
        store.upsert(text_clip("t2", "two", 30)).unwrap();
        store.set_pinned("t1", true).unwrap();

        let all = store.list(&ListQuery::default()).unwrap();
        assert_eq!(ids(&all), ["t2", "l1", "t1"]);

        let q = |q: ListQuery| ids(&store.list(&q).unwrap()).join(",");
        assert_eq!(
            q(ListQuery {
                kind: Some(Kind::Link),
                ..Default::default()
            }),
            "l1"
        );
        assert_eq!(
            q(ListQuery {
                pinned_only: true,
                ..Default::default()
            }),
            "t1"
        );
        assert_eq!(
            q(ListQuery {
                source_app: Some("chrome.exe".into()),
                ..Default::default()
            }),
            "l1"
        );
        assert_eq!(
            q(ListQuery {
                from: Some(10),
                to: Some(30),
                ..Default::default()
            }),
            "l1,t1"
        );
        assert_eq!(
            q(ListQuery {
                limit: Some(1),
                ..Default::default()
            }),
            "t2"
        );
        assert_eq!(store.source_apps().unwrap(), ["notepad.exe", "chrome.exe"]);

        store.set_pinned("t1", false).unwrap();
        assert!(store.set_pinned("missing", true).is_err());
    }

    #[test]
    fn keyset_pagination() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..25 {
            store
                .upsert(text_clip(&format!("c{i:02}"), &format!("clip {i}"), i))
                .unwrap();
        }
        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let page = store
                .list(&ListQuery {
                    before,
                    limit: Some(10),
                    ..Default::default()
                })
                .unwrap();
            if page.is_empty() {
                break;
            }
            before = Some(page.last().unwrap().last_seen_at);
            seen.extend(page.into_iter().map(|r| r.id));
        }
        let expected: Vec<String> = (0..25).rev().map(|i| format!("c{i:02}")).collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn keyset_pagination_with_equal_timestamps() {
        let store = Store::open_in_memory().unwrap();
        // 12 clips copied in the same millisecond must not be skipped at a page edge.
        for i in 0..12 {
            store
                .upsert(text_clip(&format!("c{i:02}"), &format!("same ms {i}"), 7))
                .unwrap();
        }
        let mut seen = Vec::new();
        let (mut before, mut before_id) = (None, None);
        loop {
            let page = store
                .list(&ListQuery {
                    before,
                    before_id: before_id.clone(),
                    limit: Some(5),
                    ..Default::default()
                })
                .unwrap();
            let Some(last) = page.last() else { break };
            before = Some(last.last_seen_at);
            before_id = Some(last.id.clone());
            seen.extend(page.into_iter().map(|r| r.id));
        }
        let expected: Vec<String> = (0..12).rev().map(|i| format!("c{i:02}")).collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn limit_is_capped() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..1005 {
            store
                .upsert(text_clip(&format!("c{i}"), &format!("n{i}"), i))
                .unwrap();
        }
        let q = |limit| {
            store
                .list(&ListQuery {
                    limit,
                    ..Default::default()
                })
                .unwrap()
                .len()
        };
        assert_eq!(q(None), 100);
        assert_eq!(q(Some(5000)), 1000);
    }

    #[test]
    fn preview_is_truncated_on_char_boundary() {
        let store = Store::open_in_memory().unwrap();
        let long: String = "é".repeat(450);
        store.upsert(text_clip("long", &long, 1)).unwrap();
        store.upsert(text_clip("short", "short", 2)).unwrap();
        let rows = store.list(&ListQuery::default()).unwrap();
        let long_row = rows.iter().find(|r| r.id == "long").unwrap();
        assert!(long_row.truncated);
        assert_eq!(long_row.preview.chars().count(), PREVIEW_CHARS);
        let short_row = rows.iter().find(|r| r.id == "short").unwrap();
        assert!(!short_row.truncated);
        assert_eq!(short_row.preview, "short");
        assert_eq!(store.get("long").unwrap().unwrap().text.unwrap(), long);
    }

    #[test]
    fn search_substring_case_insensitive() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert(text_clip("a", "Hello World from Rust", 1))
            .unwrap();
        store
            .upsert(text_clip("b", "https://github.com/rust-lang/rust", 2))
            .unwrap();
        store
            .upsert(text_clip("c", "fn main() { println!(\"hi\"); }", 3))
            .unwrap();

        assert_eq!(search(&store, "world"), ["a"]);
        assert_eq!(search(&store, "RUST"), ["b", "a"]);
        assert_eq!(search(&store, "ust-la"), ["b"]);
        assert_eq!(search(&store, "  main()  "), ["c"]);
        assert_eq!(search(&store, "println!(\"hi\")"), ["c"]);
        assert!(search(&store, "nothing here").is_empty());
        // Empty search = no filter.
        assert_eq!(search(&store, "   ").len(), 3);
    }

    #[test]
    fn aliases_are_local_unique_and_follow_favorite_lifetime() {
        let s = Store::open_in_memory().unwrap();
        for id in ["one", "two"] {
            s.upsert(text_clip(id, id, 1)).unwrap();
            assert!(s.set_alias(id, Some("test")).is_err());
            s.set_pinned(id, true).unwrap();
        }
        let head = s.journal_head().unwrap();
        s.set_alias("one", Some(" Résumé ")).unwrap();
        assert_eq!(search(&s, "ré"), ["one"]);
        assert_eq!(search(&s, "RÉSUMÉ"), ["one"]);
        assert!(s.set_alias("two", Some("résumé")).is_err());
        assert!(s.set_alias("one", Some(&"x".repeat(81))).is_err());
        s.set_alias("one", Some("welcome")).unwrap();
        assert!(search(&s, "résumé").is_empty());
        assert_eq!(s.journal_head().unwrap(), head);
        let c = s.get("one").unwrap().unwrap();
        assert_eq!(c.text.as_deref(), Some("one"));
        assert_eq!(c.summary.alias.as_deref(), Some("welcome"));
        assert!(
            s.get_by_hash(b"hash:one")
                .unwrap()
                .unwrap()
                .clip
                .summary
                .alias
                .is_none()
        );
        s.set_pinned_synced(b"hash:one", false).unwrap();
        assert!(search(&s, "welcome").is_empty());
        s.set_alias("two", Some("welcome")).unwrap();
        s.delete("two").unwrap();
        assert!(search(&s, "welcome").is_empty());
        let mut secret = text_clip("secret", "secret", 1);
        secret.masked = true;
        s.upsert(secret).unwrap();
        assert!(s.set_alias("secret", Some("oops")).is_err());
    }

    #[test]
    fn search_excerpts_cover_unicode_paths_apps_and_long_text() {
        let store = Store::open_in_memory().unwrap();
        let mut c = text_clip(
            "a",
            &format!("{}\n<hello>界{}", "x".repeat(800), "長".repeat(500)),
            1,
        );
        c.files = vec!["first".into(), r"C:\Folder\Ä猫%_".into()];
        c.source_app = Some("Éditeur".into());
        store.upsert(c).unwrap();
        for (q, field) in [
            ("猫", "files"),
            ("ä猫", "files"),
            ("ä猫%", "files"),
            ("%_", "files"),
            (r"r\Ä", "files"),
            ("é", "source_app"),
            ("ÉD", "source_app"),
            ("éditeur", "source_app"),
            ("<hello>", "text"),
            ("界長", "text"),
            (&*"長".repeat(300), "text"),
        ] {
            let rows = store
                .list(&ListQuery {
                    search: Some(q.to_owned()),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(rows.len(), 1, "{q}");
            let ctx = rows[0].match_context.as_ref().unwrap();
            assert_eq!(ctx.field, field);
            assert_eq!(ctx.line, (field == "text").then_some(2));
            assert!(
                ctx.before.chars().count() <= 64
                    && ctx.after.chars().count() <= 64
                    && ctx.hit.chars().count() <= 128
            );
        }
        assert!(search(&store, r#"",""#).is_empty());
        assert!(
            store
                .get("a")
                .unwrap()
                .unwrap()
                .summary
                .match_context
                .is_none()
        );
    }

    #[test]
    fn superseded_scan_releases_connection() {
        let s = Store::open_in_memory().unwrap();
        for i in 0..200 {
            s.upsert(text_clip(&i.to_string(), &format!("abc{i}"), i))
                .unwrap();
        }
        let probes = std::sync::atomic::AtomicUsize::new(0);
        let q = ListQuery {
            search: Some("⊕".into()),
            ..Default::default()
        };
        assert!(
            s.list_cancellable(&q, move || probes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                >= 2)
                .is_err()
        );
        assert_eq!(
            s.list(&ListQuery::default()).unwrap().len(),
            DEFAULT_LIST_LIMIT as usize
        );
    }

    #[test]
    fn search_short_queries_are_literal() {
        let store = Store::open_in_memory().unwrap();
        store.upsert(text_clip("a", "50% off_today", 1)).unwrap();
        store.upsert(text_clip("b", "5000 offtoday", 2)).unwrap();
        store.upsert(text_clip("c", "Go is fun", 3)).unwrap();
        store.upsert(text_clip("d", r"C:\temp", 4)).unwrap();
        assert_eq!(search(&store, "%"), ["a"]);
        assert_eq!(search(&store, "_"), ["a"]);
        assert_eq!(search(&store, "go"), ["c"]);
        assert_eq!(search(&store, "GO"), ["c"]);
        assert_eq!(search(&store, r"\"), ["d"]);
        assert_eq!(search(&store, "0%"), ["a"]);
    }

    #[test]
    fn search_special_characters_are_literal() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert(text_clip("q", r#"say "hello" now"#, 1))
            .unwrap();
        store.upsert(text_clip("s", "SELECT * FROM t", 2)).unwrap();
        store.upsert(text_clip("o", "cats OR dogs", 3)).unwrap();
        store.upsert(text_clip("p", "100% sure", 4)).unwrap();
        store.upsert(text_clip("x", "it's fine", 5)).unwrap();

        assert_eq!(search(&store, r#""hello""#), ["q"]);
        assert_eq!(search(&store, r#"""""#), Vec::<String>::new());
        assert_eq!(search(&store, "* FROM"), ["s"]);
        assert_eq!(search(&store, "s OR d"), ["o"]);
        assert_eq!(search(&store, "0% s"), ["p"]);
        assert_eq!(search(&store, "it's"), ["x"]);
        // Would be FTS syntax or SQL if not quoted properly; must not error.
        for nasty in [
            "NEAR(a b)",
            "text:foo",
            "a AND b",
            "foo*",
            "^start",
            "'); DROP TABLE clips; --",
            "\"unbalanced",
            "{text files}: x",
        ] {
            assert!(search(&store, nasty).is_empty(), "{nasty}");
        }
        assert_eq!(store.list(&ListQuery::default()).unwrap().len(), 5);
    }

    #[test]
    fn masked_deadlines_block_reads_before_cleanup_even_if_protected() {
        let store = Store::open_in_memory().unwrap();
        let now = crate::now_millis();
        for id in ["plain", "pin", "folder"] {
            let mut c = text_clip(id, id, now);
            c.kind = Kind::Sensitive;
            c.masked = true;
            c.expires_at = Some(now + 60_000);
            store.upsert(c).unwrap();
            assert!(store.get(id).unwrap().is_some());
            assert!(store.set_pinned(id, true).is_err());
        }
        let conn = store.conn();
        conn.execute_batch(
            "INSERT INTO collections(id,name,position,created_at,updated_at) VALUES('test','test',1,1,1);"
        ).unwrap();
        drop(conn);
        assert!(store.set_collection("folder", Some("test")).is_err());
        for deadline in [i64::MIN, now - 1, now, now + 60_000, i64::MAX] {
            store
                .conn()
                .execute("UPDATE clips SET expires_at=?1", [deadline])
                .unwrap();
            let visible = deadline > now;
            for id in ["plain", "pin", "folder"] {
                assert_eq!(store.get(id).unwrap().is_some(), visible);
            }
            assert_eq!(store.stats().unwrap().total, if visible { 3 } else { 0 });
        }
        store
            .conn()
            .execute(
                "UPDATE clips SET expires_at=?1, pinned=(id='pin'),
                collection_id=CASE WHEN id='folder' THEN 'test' END",
                [now],
            )
            .unwrap();
        for id in ["plain", "pin", "folder"] {
            assert!(store.get(id).unwrap().is_none());
            assert!(
                store
                    .get_by_hash(format!("hash:{id}").as_bytes())
                    .unwrap()
                    .is_none()
            );
            assert!(store.ids_with_prefix(id, 2).unwrap().is_empty());
        }
        assert!(store.list(&ListQuery::default()).unwrap().is_empty());
        assert_eq!(store.stats().unwrap().total, 0);
        assert!(store.source_apps().unwrap().is_empty());
        assert!(store.day_counts(now, now + 1).unwrap().is_empty());
        assert_eq!(store.collections().unwrap()[0].count, 0);
        assert_eq!(store.prune_expired_counted(now - 1).unwrap().0, 0);
        assert_eq!(store.prune_expired_counted(now).unwrap().0, 3);
    }

    #[test]
    fn legacy_saved_masked_rows_get_a_grace_period_after_the_last_protection() {
        let conn = Connection::open_in_memory().unwrap();
        for ddl in &MIGRATIONS[..4] {
            conn.execute_batch(ddl).unwrap();
        }
        conn.execute_batch(
            "PRAGMA user_version=4;
             INSERT INTO collections(id,name,position,created_at,updated_at) VALUES('c','test',1,1,1);
             INSERT INTO clips(id,content_hash,kind,device_id,created_at,last_seen_at,masked,pinned,expires_at,collection_id)
             VALUES('legacy',x'01','sensitive','dev',1,1,1,1,2,'c');"
        ).unwrap();
        let st = Store::init(conn).unwrap();
        assert_eq!(st.prune_expired_counted(crate::now_millis()).unwrap().0, 0);
        assert_eq!(st.get("legacy").unwrap().unwrap().summary.expires_at, None);
        st.set_pinned("legacy", false).unwrap();
        assert_eq!(st.get("legacy").unwrap().unwrap().summary.expires_at, None);
        // The trigger uses SQLite's clock, which can have a different
        // resolution from SystemTime on Windows.
        let db_now = || {
            st.conn()
                .query_row(
                    "SELECT CAST(unixepoch('subsec')*1000 AS INTEGER)",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap()
        };
        let now = db_now();
        st.set_collection("legacy", None).unwrap();
        let expires = st
            .get("legacy")
            .unwrap()
            .unwrap()
            .summary
            .expires_at
            .unwrap();
        assert!((now + 3_600_000..=db_now() + 3_600_000).contains(&expires));
        assert_eq!(st.prune_expired_counted(expires).unwrap().0, 1);
    }

    #[test]
    fn masked_clips_are_hidden_from_search_and_previews() {
        let store = Store::open_in_memory().unwrap();
        let mut secret = text_clip("s", "ghp_secretsecretsecret123", 1);
        secret.kind = Kind::Sensitive;
        secret.masked = true;
        secret.expires_at = Some(crate::now_millis() + 60_000);
        store.upsert(secret).unwrap();
        store
            .upsert(text_clip("p", "public secret note", 2))
            .unwrap();

        assert_eq!(search(&store, "secret"), ["p"]);
        assert!(search(&store, "ghp").is_empty());
        assert!(search(&store, "gh").is_empty());
        let row = store.get("s").unwrap().unwrap();
        assert_eq!(row.summary.preview, MASKED_PREVIEW);
        assert!(row.summary.masked);
        // The full body is still available for pasting back.
        assert_eq!(row.text.as_deref(), Some("ghp_secretsecretsecret123"));

        // Deleting a masked row must not corrupt the index.
        store.delete("s").unwrap();
        store.delete("p").unwrap();
        assert!(search(&store, "secret").is_empty());
        let conn = store.conn();
        conn.execute(
            "INSERT INTO clips_fts(clips_fts) VALUES ('integrity-check')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn delete_returns_files() {
        let store = Store::open_in_memory().unwrap();
        let mut img = text_clip("i", "", 1);
        img.kind = Kind::Image;
        img.text = None;
        img.image_path = Some("/x/images/i.png".into());
        img.thumb_path = Some("/x/thumbs/i.png".into());
        store.upsert(img).unwrap();
        assert_eq!(
            store.delete("i").unwrap(),
            ["/x/images/i.png", "/x/thumbs/i.png"]
        );
        assert!(store.get("i").unwrap().is_none());
        assert!(store.delete("i").unwrap().is_empty());
    }

    #[test]
    #[ignore = "large local benchmark: cargo test -p clipd-core timeline_scale -- --ignored --nocapture"]
    fn timeline_scale() {
        // Isolate the index and keyset predicate from the FTS and journal costs.
        // Use the packaged engine, on disk, with ties and multibyte IDs.
        use std::time::Instant;
        let path = std::env::temp_dir().join(format!("ct-bench-{}.db", ulid::Ulid::generate()));
        for n in [10_000, 100_000, 1_000_000] {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE bench(id TEXT PRIMARY KEY,last_seen_at INTEGER NOT NULL);
               CREATE INDEX old ON bench(last_seen_at DESC);",
            )
            .unwrap();
            let start = Instant::now();
            db.execute(
                "WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i<?)
               INSERT INTO bench SELECT printf('λ%08d',i),i/250 FROM nums",
                [n],
            )
            .unwrap();
            let write = start.elapsed();
            let mut old = Vec::new();
            for modern in [false, true] {
                let start = Instant::now();
                if modern {
                    db.execute_batch("CREATE INDEX timeline ON bench(last_seen_at DESC,id DESC); DROP INDEX old;").unwrap();
                }
                let migration = start.elapsed();
                let size= db.query_row("SELECT (page_count-freelist_count)*page_size FROM pragma_page_count, pragma_freelist_count, pragma_page_size", [], |r|r.get::<_,i64>(0)).unwrap();
                let pred = if modern {
                    "(last_seen_at,id)<(?1,?2)"
                } else {
                    "last_seen_at<?1 OR (last_seen_at=?1 AND id<?2)"
                };
                let sql = format!(
                    "SELECT id FROM bench WHERE {pred} ORDER BY last_seen_at DESC,id DESC LIMIT 80"
                );
                for (page, before) in [n + 1, n - 79, 251].into_iter().enumerate() {
                    let mut times = Vec::new();
                    db.execute_batch("PRAGMA shrink_memory").unwrap();
                    for _ in 0..6 {
                        let start = Instant::now();
                        let rows: Vec<String> = db
                            .prepare_cached(&sql)
                            .unwrap()
                            .query_map(params![before / 250, format!("λ{before:08}")], |r| {
                                r.get(0)
                            })
                            .unwrap()
                            .collect::<rusqlite::Result<_>>()
                            .unwrap();
                        times.push(start.elapsed());
                        assert_eq!(rows.len(), 80);
                        assert_eq!(rows[0], format!("λ{:08}", before - 1));
                        if !modern && old.len() == page {
                            old.push(rows.clone());
                        }
                        if modern {
                            assert_eq!(rows, old[page]);
                        }
                    }
                    eprintln!(
                        "rows={n} new={modern} page={page} write={write:?} migration={migration:?} bytes={size} times={times:?}"
                    );
                }
            }
            drop(db);
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn timeline_uses_composite_index_without_sorting() {
        let s = Store::open_in_memory().unwrap();
        let conn = s.conn();
        let plan: Vec<String> = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM visible_clips
             WHERE (last_seen_at, id) < (10, 'z') ORDER BY last_seen_at DESC, id DESC LIMIT 80",
            )
            .unwrap()
            .query_map([], |r| r.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter().any(|p| p.contains("clips_timeline")),
            "{plan:?}"
        );
        assert!(!plan.iter().any(|p| p.contains("TEMP B-TREE")), "{plan:?}");
    }

    #[test]
    fn unchanged_repeat_does_not_rewrite_fts_but_preserves_journal() {
        let s = Store::open_in_memory().unwrap();
        let mut c = text_clip("test", &"indexed ".repeat(8_000), 1);
        s.upsert(c.clone()).unwrap();
        let changes = s.conn().total_changes();
        c.id = "repeat".to_owned();
        c.created_at += 1;
        s.upsert(c.clone()).unwrap();
        // Just the row and its journal record.
        assert_eq!(s.conn().total_changes() - changes, 2);
        let changes = s.conn().total_changes();
        s.bump_existing(&c.content_hash, 3, None, "dev1", None)
            .unwrap();
        assert_eq!(s.conn().total_changes() - changes, 2);
        let clip = s.get("test").unwrap().unwrap().summary;
        assert_eq!((clip.last_seen_at, clip.copy_count), (3, 3));
        assert_eq!(s.journal_since(0, 10).unwrap().len(), 3);
        s.bump_existing(&c.content_hash, 4, Some("studio"), "dev1", None)
            .unwrap();
        assert!(search(&s, "notepad").is_empty());
        assert_eq!(search(&s, "studio"), ["test"]);
        assert_eq!(search(&s, "indexed"), ["test"]);
        s.conn().execute("UPDATE clips SET masked=1", []).unwrap();
        assert!(search(&s, "studio").is_empty());
        s.conn()
            .execute("UPDATE clips SET masked=0,source_app=NULL", [])
            .unwrap();
        assert_eq!(search(&s, "indexed"), ["test"]);
        assert!(search(&s, "studio").is_empty());
    }

    #[test]
    fn file_membership_tracks_changes_and_multiple_references() {
        let s = Store::open_in_memory().unwrap();
        for id in ["one", "two"] {
            let mut file = text_clip(id, id, 1);
            file.kind = Kind::File;
            file.files = vec!["shared".into(), "shared".into()];
            s.upsert(file).unwrap();
        }
        s.delete("one").unwrap();
        assert!(s.has_file("shared").unwrap());
        s.conn()
            .execute("UPDATE clips SET files = '[\"other\"]'", [])
            .unwrap();
        assert!(!s.has_file("shared").unwrap());
        assert!(s.has_file("other").unwrap());
        s.conn().execute("UPDATE clips SET masked=1", []).unwrap();
        assert!(!s.has_file("other").unwrap());
        s.conn().execute("UPDATE clips SET masked=0", []).unwrap();
        assert!(s.has_file("other").unwrap());
        s.clear(false).unwrap();
        assert!(!s.has_file("other").unwrap());
    }

    #[test]
    fn has_file_matches_listed_paths_exactly() {
        let store = Store::open_in_memory().unwrap();
        let mut c = text_clip("f", "/home/u/b.png", 1);
        c.kind = Kind::File;
        c.files = vec!["/home/u/b.png".into(), "/home/u/c.mp4".into()];
        store.upsert(c).unwrap();
        assert!(store.has_file("/home/u/c.mp4").unwrap());
        assert!(!store.has_file("/home/u").unwrap());
        assert!(!store.has_file("/home/u/b.pn").unwrap());
        assert!(!store.has_file("/etc/passwd").unwrap());
    }

    #[test]
    fn id_prefix_lookup() {
        let store = Store::open_in_memory().unwrap();
        store.upsert(text_clip("01ABC", "a", 1)).unwrap();
        store.upsert(text_clip("01ABD", "b", 2)).unwrap();
        store.upsert(text_clip("01%X", "c", 3)).unwrap();
        assert_eq!(
            store.ids_with_prefix("01ab", 10).unwrap(),
            ["01ABD", "01ABC"]
        );
        assert_eq!(store.ids_with_prefix("01ABC", 10).unwrap(), ["01ABC"]);
        assert_eq!(store.ids_with_prefix("01%", 10).unwrap(), ["01%X"]);
        assert!(store.ids_with_prefix("01_", 10).unwrap().is_empty());
        assert_eq!(store.ids_with_prefix("", 2).unwrap().len(), 2);
    }

    #[test]
    fn local_deadline_is_independent_of_pin_and_never_extends_sensitive_items() {
        let s = Store::open_in_memory().unwrap();
        let now = crate::now_millis();
        s.upsert(text_clip("local", "value", now)).unwrap();
        assert!(
            s.set_local_deadline("local", now, Some(now + 60000))
                .is_err()
        );
        let hash = s.content_hash("local").unwrap().unwrap();
        s.restrict_to_device(&hash).unwrap();
        s.set_local_deadline("local", now, Some(now + 60000))
            .unwrap();
        let scheduled = ListQuery {
            search: Some("? expires:scheduled".into()),
            ..Default::default()
        };
        assert_eq!(
            ids(&s.list_cancellable(&scheduled, || false).unwrap()),
            vec!["local"]
        );
        assert_eq!(retention_rows(&s.conn(), now + 1, 20).unwrap().0, 0);
        s.set_pinned("local", true).unwrap();
        s.conn()
            .execute("UPDATE clips SET expires_at=?1", [now - 1])
            .unwrap();
        assert!(s.get("local").unwrap().is_none());
        assert!(s.set_local_deadline("local", now, None).is_err());
        assert!(s.list_cancellable(&scheduled, || false).unwrap().is_empty());
        assert_eq!(s.prune_expired_counted(now).unwrap().0, 1);
        let mut secret = text_clip("secret", "secret", now);
        secret.masked = true;
        secret.kind = Kind::Sensitive;
        secret.expires_at = Some(now + 5000);
        s.restrict_to_device(&secret.content_hash).unwrap();
        s.upsert(secret).unwrap();
        for deadline in [
            None,
            Some(now - 1),
            Some(now + 1000),
            Some(now + 5000),
            Some(now + 60000),
            Some(i64::MAX),
        ] {
            for seen in [now - 1, now, now + 1] {
                assert!(s.set_local_deadline("secret", seen, deadline).is_err());
            }
        }
        let expires: i64 = s
            .conn()
            .query_row("SELECT expires_at FROM clips WHERE id='secret'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(expires, now + 5000);
    }

    #[test]
    fn prune_removes_expired_unpinned_only() {
        let store = Store::open_in_memory().unwrap();
        for (id, exp) in [("old", Some(100)), ("later", Some(1000)), ("never", None)] {
            let mut c = text_clip(id, id, 1);
            c.expires_at = exp;
            store.upsert(c).unwrap();
        }
        let mut pinned = text_clip("pinned", "pinned", 1);
        pinned.expires_at = Some(50);
        store.upsert(pinned).unwrap();
        store.set_pinned("pinned", true).unwrap();

        assert_eq!(store.prune_expired_counted(500).unwrap().0, 1);
        assert!(store.get("old").unwrap().is_none());
        assert!(store.get("pinned").unwrap().is_some());
        assert!(store.prune_expired(500).unwrap().is_empty());
        assert_eq!(store.prune_expired_counted(1000).unwrap().0, 1);
        assert_eq!(store.list(&ListQuery::default()).unwrap().len(), 2);
    }

    #[test]
    fn repeat_sensitive_copy_extends_expiry() {
        let store = Store::open_in_memory().unwrap();
        let mut c = text_clip("s", "123456", 1);
        c.masked = true;
        let now = crate::now_millis();
        c.expires_at = Some(now + 100);
        store.upsert(c.clone()).unwrap();
        c.id = "s2".into();
        c.expires_at = Some(now + 60_000);
        store.upsert(c).unwrap();
        assert_eq!(
            store.get("s").unwrap().unwrap().summary.expires_at,
            Some(now + 60_000)
        );
    }

    #[test]
    fn property_scoped_stats_follow_grant_and_clock() -> Result<()> {
        use std::sync::{
            Arc,
            atomic::{AtomicI64, Ordering},
        };
        let s = Store::open_in_memory()?;
        let clock = Arc::new(AtomicI64::new(100));
        let current = clock.clone();
        s.conn().create_scalar_function(
            "ct_now_ms",
            0,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            move |_| Ok(current.load(Ordering::Relaxed)),
        )?;
        s.conn().execute_batch("INSERT INTO collections(id,name,position,created_at,updated_at) VALUES('test','test',1,1,1);")?;
        s.upsert(text_clip("a", "ordinary", 1))?;
        s.upsert(text_clip("b", "unrelated", 2))?;
        s.set_collection("a", Some("test"))?;
        assert_eq!(s.stats()?.total, 2);
        s.restrict_assistant_connection()?;
        assert_eq!(s.stats()?.total, 0);
        for deadline in [101, 201, 301] {
            clock.store(deadline - 1, Ordering::Relaxed);
            assert!(s.assistant_scope("test", deadline)?);
            for now in [deadline - 1, deadline, deadline + 1] {
                clock.store(now, Ordering::Relaxed);
                assert_eq!(s.stats()?.total, i64::from(now < deadline));
                assert_eq!(s.get("a")?.is_some(), now < deadline);
                assert!(s.get("b")?.is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn property_cached_counts_follow_both_database_handles_and_deadlines() {
        let path = std::env::temp_dir().join(format!("ct-stats-{}.db", ulid::Ulid::generate()));
        {
            let a = Store::init(Connection::open(&path).unwrap()).unwrap();
            let b = Store::init(Connection::open(&path).unwrap()).unwrap();
            for i in 0..32 {
                let writer = if i % 3 == 0 { &a } else { &b };
                let id = format!("item-{i}");
                writer.upsert(text_clip(&id, &id, i)).unwrap();
                writer.set_pinned(&id, i % 2 == 0).unwrap();
                if i >= 7 {
                    writer.delete(&format!("item-{}", i - 7)).unwrap();
                }
                for reader in [&a, &b] {
                    let actual = reader.stats().unwrap();
                    let independent = Store::compute_stats(&reader.conn()).unwrap();
                    assert_eq!(
                        serde_json::to_value(&actual).unwrap(),
                        serde_json::to_value(&independent).unwrap()
                    );
                    assert_eq!(reader.stats().unwrap().total, actual.total);
                }
            }
            let mut clip = text_clip("secret", "secret", 1);
            clip.masked = true;
            clip.expires_at = Some(crate::now_millis() + 200);
            a.upsert(clip).unwrap();
            let _ = a.stats().unwrap();
            std::thread::sleep(Duration::from_millis(220));
            assert_eq!(a.stats().unwrap().total, 7);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn property_search_plans_match_at_page_and_filter_boundaries() {
        let s = Store::open_in_memory().unwrap();
        for i in 0..367 {
            let id = format!("entry-{i:03}");
            let mut row = text_clip(
                &id,
                &format!("{} {i} 漢字例", if i % 7 == 0 { "rare" } else { "common" }),
                i / 5,
            );
            row.masked = i % 11 == 0;
            s.upsert(row).unwrap();
        }
        let conn = s.conn();
        for term in [
            "common",
            "rare",
            "漢字例",
            "absent",
            "mm",
            "notepad",
            "COMMON",
        ] {
            for limit in [0, 1, 5, 12, 50, 100] {
                let q = ListQuery {
                    search: Some(term.into()),
                    limit: Some(limit),
                    ..Default::default()
                };
                let reference = Store::list_plan(&conn, &q, &[], SearchPlan::Scan).unwrap();
                for plan in [SearchPlan::Adaptive, SearchPlan::Indexed] {
                    let actual = Store::list_plan(&conn, &q, &[], plan).unwrap();
                    assert_eq!(ids(&actual), ids(&reference), "{term} {limit}");
                    assert!(actual.iter().all(|item| !item.masked));
                }
            }
        }
    }

    #[test]
    fn stats_and_day_counts() {
        let store = Store::open_in_memory().unwrap();
        // Noon UTC; any local offset keeps t and t+1s on the same local day.
        let t = 1_718_452_800_000; // 2024-06-15T12:00:00Z
        store.upsert(text_clip("a", "a", t)).unwrap();
        store.upsert(text_clip("b", "b", t + 1000)).unwrap();
        let mut c = text_clip("c", "c", t + 2 * 86_400_000);
        c.kind = Kind::Code;
        c.source_app = None;
        c.device_id = "phone".to_owned();
        store.upsert(c).unwrap();
        store.set_pinned("a", true).unwrap();

        let days = store
            .day_counts(t - 86_400_000, t + 3 * 86_400_000)
            .unwrap();
        assert_eq!(days.iter().map(|d| d.count).collect::<Vec<_>>(), [2, 1]);
        assert!(days[0].day < days[1].day);
        assert_eq!(days[0].day.len(), 10);
        assert!(store.day_counts(t + 5000, t + 10_000).unwrap().is_empty());

        let s = store.stats().unwrap();
        assert_eq!(s.total, 3);
        assert_eq!(s.pinned, 1);
        assert_eq!(s.by_kind, [(Kind::Text, 2), (Kind::Code, 1)]);
        assert_eq!(s.top_apps, [("notepad.exe".to_owned(), 2)]);
        assert_eq!(
            s.by_device,
            [("dev1".to_owned(), 2), ("phone".to_owned(), 1)]
        );

        let from_phone = store
            .list(&ListQuery {
                device_id: Some("phone".to_owned()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            from_phone.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["c"]
        );
    }

    #[test]
    fn store_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Store>();
    }
}
