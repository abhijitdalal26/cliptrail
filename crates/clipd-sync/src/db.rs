//! `sync.db`: everything sync keeps, separate from the clip store.
//!
//! Holds no plaintext clip content: the hub log and the client outbox are
//! sealed envelopes, device tokens are sealed under the space key, and
//! hashes only appear as keyed tags or as the raw dedup hash the clip
//! store already has.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clipd_core::Millis;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::envelope::{Envelope, SeqEnvelope};

const MIGRATIONS: &[&str] = &[SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5];

const SCHEMA_V1: &str = r#"
CREATE TABLE state (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
-- Hub: every paired device (and itself). Client: mirror of the hub's list.
CREATE TABLE devices (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    platform     TEXT NOT NULL,
    token_sealed BLOB,
    paired_at    INTEGER NOT NULL,
    revoked_at   INTEGER,
    last_seen    INTEGER,
    is_self      INTEGER NOT NULL DEFAULT 0
);
-- Hub: the space log. seq is the order every device applies events in.
CREATE TABLE envelopes (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id    TEXT    NOT NULL UNIQUE,
    device_id   TEXT    NOT NULL,
    ts          INTEGER NOT NULL,
    nonce       TEXT    NOT NULL,
    ct          TEXT    NOT NULL,
    hash_tag    TEXT,
    ev_kind     TEXT,
    received_at INTEGER NOT NULL
);
CREATE INDEX envelopes_tag ON envelopes(hash_tag);
-- Hub: which clip an opaque blob id refers to (blobs are sealed on demand).
CREATE TABLE blob_index (
    blob_id      TEXT PRIMARY KEY,
    content_hash BLOB NOT NULL
);
-- Last-writer-wins clocks per clip.
CREATE TABLE clocks (
    content_hash BLOB PRIMARY KEY,
    pin_at       INTEGER,
    pin_dev      TEXT,
    deleted_at   INTEGER
);
-- Client: sealed events not yet accepted by the hub.
CREATE TABLE outbox (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id   TEXT    NOT NULL UNIQUE,
    envelope   TEXT    NOT NULL,
    blob_id    TEXT,
    blob_hash  BLOB,
    created_at INTEGER NOT NULL
);
-- Full images still to fetch (client) or to receive (hub).
CREATE TABLE pending_blobs (
    blob_id      TEXT PRIMARY KEY,
    content_hash BLOB    NOT NULL,
    attempts     INTEGER NOT NULL DEFAULT 0,
    next_try     INTEGER NOT NULL DEFAULT 0
);
"#;

/// v2: off-LAN relays.
const SCHEMA_V2: &str = r#"
-- Relays this space syncs through (from SpaceConfig). The enroll key is
-- sealed under the space wrap key; cursors are per relay.
CREATE TABLE relays (
    url           TEXT PRIMARY KEY,
    enroll_sealed BLOB    NOT NULL,
    added_at      INTEGER NOT NULL,
    enrolled      INTEGER NOT NULL DEFAULT 0,
    pull_seq      INTEGER NOT NULL DEFAULT 0,
    push_seq      INTEGER NOT NULL DEFAULT 0,
    last_ok       INTEGER,
    last_error    TEXT
);
-- Events already applied/forwarded (dedup across hub and relays).
-- src: 'hub', 'out:<url>' (forwarded there) or the relay url it came from.
CREATE TABLE seen_events (
    event_id TEXT PRIMARY KEY,
    src      TEXT    NOT NULL,
    at       INTEGER NOT NULL
);
-- Hub: devices whose relay key was already deleted on a relay.
CREATE TABLE relay_revoked (
    url       TEXT NOT NULL,
    device_id TEXT NOT NULL,
    at        INTEGER NOT NULL,
    PRIMARY KEY (url, device_id)
);
-- Hub: images to upload to a relay once their full file is here.
CREATE TABLE relay_blobs (
    url          TEXT NOT NULL,
    blob_id      TEXT NOT NULL,
    content_hash BLOB NOT NULL,
    PRIMARY KEY (url, blob_id)
);
"#;

/// v3: the user state an event last set on a clip, so it can be applied
/// when the clip itself arrives later (log compaction can reorder a clip's
/// add after its pin). `collection`: NULL = never set, '' = none.
const SCHEMA_V3: &str = r#"
ALTER TABLE clocks ADD COLUMN pinned INTEGER;
ALTER TABLE clocks ADD COLUMN collection TEXT;
"#;

/// Existing devices keep their original log. At each subsequent enrollment
/// we retire missing clips for this and future peers only. Re-copying a
/// clip produces a fresh envelope, so no list of blocked hashes is needed.
const SCHEMA_V4: &str = r#"
ALTER TABLE devices ADD COLUMN generation INTEGER NOT NULL DEFAULT 0;
ALTER TABLE devices ADD COLUMN lan_only INTEGER NOT NULL DEFAULT 0;
ALTER TABLE envelopes ADD COLUMN hidden_from INTEGER;
"#;

const SCHEMA_V5: &str = r#"
CREATE TABLE incoming (event_id TEXT PRIMARY KEY, envelope TEXT NOT NULL);
ALTER TABLE envelopes ADD COLUMN revision INTEGER;
CREATE INDEX envelopes_by_revision ON envelopes(hash_tag, ev_kind, revision);
"#;

/// A relay as stored locally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayRow {
    pub url: String,
    pub enroll_sealed: Vec<u8>,
    pub added_at: Millis,
    /// This device's key is registered on the relay.
    pub enrolled: bool,
    /// Last relay seq applied here.
    pub pull_seq: i64,
    /// Hub: last hub-log seq forwarded to the relay.
    pub push_seq: i64,
    pub last_ok: Option<Millis>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Hub,
    Client,
}

/// Identity and cursors of this data dir in its space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceState {
    pub role: Role,
    pub space_id: String,
    pub device_id: String,
    pub device_name: String,
    pub hub_device_id: String,
    pub hub_name: String,
    /// Client: `host:port` candidates for the hub, last working first.
    pub hub_hosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub paired_at: Millis,
    pub revoked_at: Option<Millis>,
    pub last_seen: Option<Millis>,
    pub is_self: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clock {
    pub pin_at: Option<Millis>,
    pub pin_dev: Option<String>,
    pub deleted_at: Option<Millis>,
    /// Pinned flag of the newest user-state event.
    pub pinned: Option<bool>,
    /// Collection of the newest user-state event that carried one
    /// (Some("") = in no collection).
    pub collection: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OutboxRow {
    pub env: Envelope,
    pub blob: Option<(String, Vec<u8>)>,
}

pub struct SyncDb {
    conn: Mutex<Connection>,
}

impl SyncDb {
    pub fn open(path: &Path) -> Result<SyncDb> {
        let conn = clipd_core::dbkey::open_connection(path)
            .with_context(|| format!("open sync database {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<SyncDb> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<SyncDb> {
        conn.busy_timeout(Duration::from_secs(5))?;
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        conn.execute_batch("PRAGMA synchronous = NORMAL;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > MIGRATIONS.len() as i64 {
            bail!("sync database is newer than this build supports");
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("migrate sync schema to v{}", i + 1))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        // Per-connection projection of the sticky restrictions in clips.db.
        // Rebuild after every restart; only keyed tags enter the sync store.
        conn.execute_batch(
            "CREATE TEMP TABLE device_only_tags(tag TEXT PRIMARY KEY) WITHOUT ROWID;",
        )?;
        Ok(SyncDb {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- state -------------------------------------------------------

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row("SELECT value FROM state WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO state(key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_i64(&self, key: &str) -> Result<i64> {
        Ok(self.get(key)?.and_then(|v| v.parse().ok()).unwrap_or(0))
    }

    pub fn set_i64(&self, key: &str, v: i64) -> Result<()> {
        self.set(key, &v.to_string())
    }

    pub(crate) fn finish_seed_row(&self, progress: i64, count: i64) -> Result<()> {
        self.conn().execute("INSERT INTO state(key,value) VALUES('seed_progress',?1),('seed_count',?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![progress.to_string(),count.to_string()])?;
        Ok(())
    }

    pub fn space(&self) -> Result<Option<SpaceState>> {
        let Some(role) = self.get("role")? else {
            return Ok(None);
        };
        let role = match role.as_str() {
            "hub" => Role::Hub,
            "client" => Role::Client,
            _ => return Ok(None),
        };
        let g = |k: &str| -> Result<String> { Ok(self.get(k)?.unwrap_or_default()) };
        Ok(Some(SpaceState {
            role,
            space_id: g("space_id")?,
            device_id: g("device_id")?,
            device_name: g("device_name")?,
            hub_device_id: g("hub_device_id")?,
            hub_name: g("hub_name")?,
            hub_hosts: serde_json::from_str(&g("hub_hosts")?).unwrap_or_default(),
        }))
    }

    pub fn save_space(&self, s: &SpaceState) -> Result<()> {
        let role = match s.role {
            Role::Hub => "hub",
            Role::Client => "client",
        };
        self.set("space_id", &s.space_id)?;
        self.set("device_id", &s.device_id)?;
        self.set("device_name", &s.device_name)?;
        self.set("hub_device_id", &s.hub_device_id)?;
        self.set("hub_name", &s.hub_name)?;
        self.set("hub_hosts", &serde_json::to_string(&s.hub_hosts)?)?;
        // Last: a half-written space never looks configured.
        self.set("role", role)?;
        Ok(())
    }

    /// Forget the space entirely (leave / reset).
    pub fn wipe(&self) -> Result<()> {
        self.conn().execute_batch(
            "DELETE FROM state; DELETE FROM incoming; DELETE FROM devices; DELETE FROM envelopes; \
             DELETE FROM blob_index; DELETE FROM clocks; DELETE FROM outbox; \
             DELETE FROM pending_blobs; DELETE FROM relays; DELETE FROM seen_events; \
             DELETE FROM relay_revoked; DELETE FROM relay_blobs;",
        )?;
        Ok(())
    }

    // ---- devices -----------------------------------------------------

    pub fn upsert_device(&self, d: &DeviceRow, token_sealed: Option<&[u8]>) -> Result<()> {
        Self::save_device(&self.conn(), d, token_sealed)
    }

    fn save_device(conn: &Connection, d: &DeviceRow, token_sealed: Option<&[u8]>) -> Result<()> {
        conn.execute(
            "INSERT INTO devices (id, name, platform, token_sealed, paired_at, revoked_at, \
                 last_seen, is_self) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, platform = excluded.platform, \
                 token_sealed = coalesce(excluded.token_sealed, devices.token_sealed), \
                 paired_at = excluded.paired_at, revoked_at = excluded.revoked_at, \
                 last_seen = coalesce(excluded.last_seen, devices.last_seen), \
                 is_self = excluded.is_self",
            params![
                d.id,
                d.name,
                d.platform,
                token_sealed,
                d.paired_at,
                d.revoked_at,
                d.last_seen,
                d.is_self
            ],
        )?;
        Ok(())
    }

    #[cfg(feature = "hub")]
    pub(crate) fn shareable_tags(&self) -> Result<std::collections::HashSet<String>> {
        let conn = self.conn();
        let mut stmt=conn.prepare("SELECT DISTINCT hash_tag FROM envelopes WHERE ev_kind='ClipAdded' AND hidden_from IS NULL")?;
        Ok(stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Save access and the enrollment boundary in one transaction, so even
    /// older clients starting at sequence zero only see eligible history.
    #[cfg(feature = "hub")]
    pub(crate) fn enroll_device(
        &self,
        d: &DeviceRow,
        token: &[u8],
        live_tags: &std::collections::HashSet<String>,
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let generation: i64 = tx.query_row(
            "SELECT coalesce(max(generation), 0) + 1 FROM devices",
            [],
            |r| r.get(0),
        )?;
        let mut hidden = Vec::new();
        {
            let mut tags = tx.prepare(
                "SELECT seq, hash_tag FROM envelopes WHERE hidden_from IS NULL
                 AND ev_kind IN ('ClipAdded', 'ClipUpdated')",
            )?;
            let mut rows = tags.query([])?;
            while let Some(r) = rows.next()? {
                if !live_tags.contains(&r.get::<_, String>(1)?) {
                    hidden.push(r.get::<_, i64>(0)?);
                }
            }
        }
        {
            let mut retire = tx.prepare("UPDATE envelopes SET hidden_from = ?1 WHERE seq = ?2")?;
            for seq in hidden {
                retire.execute(params![generation, seq])?;
            }
        }
        Self::save_device(&tx, d, Some(token))?;
        // A legacy relay replays from zero without device-specific filtering.
        // Never provision access to it if it could undo this restriction.
        tx.execute(
            "UPDATE devices SET generation = ?2, lan_only = EXISTS(
               SELECT 1 FROM envelopes WHERE hidden_from IS NOT NULL OR ev_kind='ClipDeleted'
               UNION ALL SELECT 1 FROM devices WHERE lan_only=1
             ) WHERE id = ?1",
            params![d.id, generation],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Sealed token of an active (not revoked) device.
    pub fn active_token(&self, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT token_sealed FROM devices WHERE id = ?1 AND revoked_at IS NULL \
                 AND token_sealed IS NOT NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn is_revoked(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT revoked_at IS NOT NULL FROM devices WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(true))
    }

    pub fn devices(&self) -> Result<Vec<DeviceRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, platform, paired_at, revoked_at, last_seen, is_self FROM devices \
             ORDER BY is_self DESC, paired_at",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DeviceRow {
                id: r.get(0)?,
                name: r.get(1)?,
                platform: r.get(2)?,
                paired_at: r.get(3)?,
                revoked_at: r.get(4)?,
                last_seen: r.get(5)?,
                is_self: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Revoke a paired device: its token stops working at once. Returns
    /// false when there is no such (non-self, active) device.
    pub fn revoke_device(&self, id: &str, at: Millis) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE devices SET revoked_at = ?2, token_sealed = NULL \
             WHERE id = ?1 AND revoked_at IS NULL AND is_self = 0",
            params![id, at],
        )? == 1)
    }

    pub fn touch_device(&self, id: &str, at: Millis) -> Result<()> {
        self.conn().execute(
            "UPDATE devices SET last_seen = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    /// Client: replace the mirrored device list.
    pub fn replace_devices(&self, devices: &[DeviceRow]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM devices", [])?;
        for d in devices {
            tx.execute(
                "INSERT INTO devices (id, name, platform, paired_at, revoked_at, last_seen, \
                     is_self) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    d.id,
                    d.name,
                    d.platform,
                    d.paired_at,
                    d.revoked_at,
                    d.last_seen,
                    d.is_self
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---- hub log -----------------------------------------------------

    /// Persist ciphertext until history application and log append both finish.
    pub(crate) fn queue_incoming(&self, env: &Envelope) -> Result<bool> {
        let conn = self.conn();
        if conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM envelopes WHERE event_id=?1)",
            [&env.event_id],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(false);
        }
        let body = serde_json::to_string(env)?;
        conn.execute(
            "INSERT OR IGNORE INTO incoming(event_id, envelope) VALUES(?1, ?2)",
            params![env.event_id, body],
        )?;
        Ok(conn.query_row(
            "SELECT envelope=?2 FROM incoming WHERE event_id=?1",
            params![env.event_id, body],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn next_incoming(&self) -> Result<Option<Envelope>> {
        let row = self
            .conn()
            .query_row(
                "SELECT envelope FROM incoming ORDER BY rowid LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok(row.map(|body| serde_json::from_str(&body)).transpose()?)
    }

    /// Compatibility entry point for opaque callers. Without an authenticated
    /// logical revision, the record cannot supersede earlier state.
    pub fn append_envelope(
        &self,
        env: &Envelope,
        hash_tag: &str,
        ev_kind: &str,
        now: Millis,
    ) -> Result<(i64, bool)> {
        self.append_revision(env, hash_tag, ev_kind, None, now)
    }

    #[cfg(test)]
    fn append_test_revision(
        &self,
        env: &Envelope,
        hash_tag: &str,
        ev_kind: &str,
        now: Millis,
    ) -> Result<(i64, bool)> {
        self.append_revision(env, hash_tag, ev_kind, Some(self.head_seq()? + 1), now)
    }

    pub(crate) fn append_revision(
        &self,
        env: &Envelope,
        hash_tag: &str,
        ev_kind: &str,
        revision: Option<Millis>,
        now: Millis,
    ) -> Result<(i64, bool)> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if let Some(seq) = tx
            .query_row(
                "SELECT seq FROM envelopes WHERE event_id = ?1",
                [&env.event_id],
                |r| r.get(0),
            )
            .optional()?
        {
            tx.execute("DELETE FROM incoming WHERE event_id=?1", [&env.event_id])?;
            tx.commit()?;
            return Ok((seq, false));
        }
        tx.execute(
            "INSERT INTO envelopes (event_id, device_id, ts, nonce, ct, hash_tag, ev_kind, \
                 received_at,revision) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                env.event_id,
                env.device_id,
                env.ts,
                env.nonce,
                env.ct,
                hash_tag,
                ev_kind,
                now,
                revision
            ],
        )?;
        let seq = tx.last_insert_rowid();
        // Arrival order is unrelated to conflict resolution. Never compact an
        // unknown legacy clock, a tie, or a newer revision from a different peer.
        if ev_kind == "ClipDeleted" {
            tx.execute(
                "DELETE FROM envelopes WHERE hash_tag=?1 AND ev_kind IN ('ClipAdded','ClipUpdated')
                 AND revision<=?2",
                params![hash_tag, revision],
            )?;
        } else {
            tx.execute(
                "DELETE FROM envelopes WHERE hash_tag=?1 AND ev_kind=?2 AND revision<?3",
                params![hash_tag, ev_kind, revision],
            )?;
        }
        tx.execute("DELETE FROM incoming WHERE event_id=?1", [&env.event_id])?;
        tx.commit()?;
        Ok((seq, true))
    }

    pub(crate) fn block_tags(&self, tags: impl Iterator<Item = String>) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("INSERT OR IGNORE INTO device_only_tags(tag) VALUES(?1)")?;
            for tag in tags {
                stmt.execute([tag])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn envelopes_since(&self, since: i64, limit: u32) -> Result<Vec<SeqEnvelope>> {
        self.envelopes_for(None, since, limit)
    }

    pub(crate) fn envelopes_for(
        &self,
        device: Option<&str>,
        since: i64,
        limit: u32,
    ) -> Result<Vec<SeqEnvelope>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT seq, event_id, device_id, ts, nonce, ct FROM envelopes
             WHERE seq > ?1 AND hash_tag NOT IN (SELECT tag FROM device_only_tags)
             AND (?3 IS NULL OR (
                (hidden_from IS NULL OR hidden_from > (SELECT generation FROM devices WHERE id = ?3))
                AND (ev_kind != 'SpaceConfig' OR (SELECT lan_only = 0 FROM devices WHERE id = ?3))
             )) ORDER BY seq LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit, device], |r| {
            Ok(SeqEnvelope {
                seq: r.get(0)?,
                env: Envelope {
                    v: crate::envelope::ENVELOPE_VERSION,
                    event_id: r.get(1)?,
                    device_id: r.get(2)?,
                    ts: r.get(3)?,
                    nonce: r.get(4)?,
                    ct: r.get(5)?,
                },
            })
        })?;
        Ok(crate::envelope::bounded_page(rows)?)
    }

    pub fn head_seq(&self) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'envelopes'), 0)",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn envelope_count(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT count(*) FROM envelopes", [], |r| r.get(0))?)
    }

    pub fn put_blob_index(&self, blob_id: &str, content_hash: &[u8]) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO blob_index (blob_id, content_hash) VALUES (?1, ?2)",
            params![blob_id, content_hash],
        )?;
        Ok(())
    }

    pub fn blob_hash(&self, blob_id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT content_hash FROM blob_index WHERE blob_id = ?1",
                [blob_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    // ---- clocks ------------------------------------------------------

    pub fn clock(&self, hash: &[u8]) -> Result<Clock> {
        Ok(self
            .conn()
            .query_row(
                "SELECT pin_at, pin_dev, deleted_at, pinned, collection FROM clocks \
                 WHERE content_hash = ?1",
                [hash],
                |r| {
                    Ok(Clock {
                        pin_at: r.get(0)?,
                        pin_dev: r.get(1)?,
                        deleted_at: r.get(2)?,
                        pinned: r.get(3)?,
                        collection: r.get(4)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_pin_clock(&self, hash: &[u8], at: Millis, dev: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO clocks (content_hash, pin_at, pin_dev) VALUES (?1, ?2, ?3) \
             ON CONFLICT(content_hash) DO UPDATE SET pin_at = ?2, pin_dev = ?3",
            params![hash, at, dev],
        )?;
        Ok(())
    }

    /// Advance the user-state clock and record the state it set.
    /// `collection` None leaves the recorded collection as it was (the
    /// event came from a build without collections).
    pub fn set_state_clock(
        &self,
        hash: &[u8],
        at: Millis,
        dev: &str,
        pinned: bool,
        collection: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO clocks (content_hash, pin_at, pin_dev, pinned, collection) \
                 VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(content_hash) DO UPDATE SET pin_at = ?2, pin_dev = ?3, pinned = ?4, \
                 collection = coalesce(?5, collection)",
            params![hash, at, dev, pinned, collection],
        )?;
        Ok(())
    }

    pub fn set_deleted_clock(&self, hash: &[u8], at: Millis) -> Result<()> {
        self.conn().execute(
            "INSERT INTO clocks (content_hash, deleted_at) VALUES (?1, ?2) \
             ON CONFLICT(content_hash) DO UPDATE SET \
                 deleted_at = max(coalesce(deleted_at, 0), ?2)",
            params![hash, at],
        )?;
        Ok(())
    }

    // ---- outbox ------------------------------------------------------

    pub fn push_outbox(
        &self,
        env: &Envelope,
        blob: Option<(&str, &[u8])>,
        now: Millis,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO outbox (event_id, envelope, blob_id, blob_hash, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                env.event_id,
                serde_json::to_string(env)?,
                blob.map(|b| b.0),
                blob.map(|b| b.1),
                now
            ],
        )?;
        Ok(())
    }

    pub fn outbox(&self, limit: u32) -> Result<Vec<OutboxRow>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT envelope, blob_id, blob_hash FROM outbox ORDER BY id LIMIT ?1")?;
        let rows = stmt.query_map([limit], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<Vec<u8>>>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        let mut bytes = 0;
        for row in rows {
            let (env, blob_id, blob_hash) = row?;
            bytes += env.len() + 1024;
            if !out.is_empty() && bytes > crate::envelope::PAGE_BYTES {
                break;
            }
            out.push(OutboxRow {
                env: serde_json::from_str(&env).context("corrupt outbox row")?,
                blob: blob_id.zip(blob_hash),
            });
        }
        Ok(out)
    }

    pub fn remove_outbox(&self, event_ids: &[String]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for id in event_ids {
            tx.execute("DELETE FROM outbox WHERE event_id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn outbox_len(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))?)
    }

    // ---- pending blobs -------------------------------------------------

    pub fn add_pending_blob(&self, blob_id: &str, hash: &[u8]) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO pending_blobs (blob_id, content_hash) VALUES (?1, ?2)",
            params![blob_id, hash],
        )?;
        Ok(())
    }

    pub fn due_pending_blobs(
        &self,
        now: Millis,
        limit: u32,
    ) -> Result<Vec<(String, Vec<u8>, i64)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT blob_id, content_hash, attempts FROM pending_blobs WHERE next_try <= ?1 \
             ORDER BY next_try LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![now, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn pending_blob_hash(&self, blob_id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT content_hash FROM pending_blobs WHERE blob_id = ?1",
                [blob_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn retry_pending_blob(&self, blob_id: &str, next_try: Millis) -> Result<()> {
        self.conn().execute(
            "UPDATE pending_blobs SET attempts = attempts + 1, next_try = ?2 WHERE blob_id = ?1",
            params![blob_id, next_try],
        )?;
        Ok(())
    }

    pub fn remove_pending_blob(&self, blob_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM pending_blobs WHERE blob_id = ?1", [blob_id])?;
        Ok(())
    }

    pub fn pending_blob_count(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT count(*) FROM pending_blobs", [], |r| r.get(0))?)
    }

    // ---- relays --------------------------------------------------------

    pub fn relays(&self) -> Result<Vec<RelayRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT url, enroll_sealed, added_at, enrolled, pull_seq, push_seq, last_ok, \
                 last_error FROM relays ORDER BY added_at, url",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(RelayRow {
                url: r.get(0)?,
                enroll_sealed: r.get(1)?,
                added_at: r.get(2)?,
                enrolled: r.get(3)?,
                pull_seq: r.get(4)?,
                push_seq: r.get(5)?,
                last_ok: r.get(6)?,
                last_error: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn relay(&self, url: &str) -> Result<Option<RelayRow>> {
        Ok(self.relays()?.into_iter().find(|r| r.url == url))
    }

    /// Add a relay or replace its enroll key; cursors and the enrolled flag
    /// of an existing row are kept.
    pub fn upsert_relay(
        &self,
        url: &str,
        enroll_sealed: &[u8],
        added_at: Millis,
        enrolled: bool,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO relays (url, enroll_sealed, added_at, enrolled) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(url) DO UPDATE SET enroll_sealed = excluded.enroll_sealed, \
                 enrolled = max(relays.enrolled, excluded.enrolled)",
            params![url, enroll_sealed, added_at, enrolled],
        )?;
        Ok(())
    }

    pub fn remove_relay(&self, url: &str) -> Result<bool> {
        let conn = self.conn();
        conn.execute("DELETE FROM relay_blobs WHERE url = ?1", [url])?;
        conn.execute("DELETE FROM relay_revoked WHERE url = ?1", [url])?;
        Ok(conn.execute("DELETE FROM relays WHERE url = ?1", [url])? == 1)
    }

    pub fn set_relay_enrolled(&self, url: &str, enrolled: bool) -> Result<()> {
        self.conn().execute(
            "UPDATE relays SET enrolled = ?2 WHERE url = ?1",
            params![url, enrolled],
        )?;
        Ok(())
    }

    pub fn set_relay_pull_seq(&self, url: &str, seq: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE relays SET pull_seq = max(pull_seq, ?2) WHERE url = ?1",
            params![url, seq],
        )?;
        Ok(())
    }

    pub fn set_relay_push_seq(&self, url: &str, seq: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE relays SET push_seq = max(push_seq, ?2) WHERE url = ?1",
            params![url, seq],
        )?;
        Ok(())
    }

    /// Record the outcome of talking to a relay (`error = None`: success).
    pub fn set_relay_result(&self, url: &str, at: Millis, error: Option<&str>) -> Result<()> {
        match error {
            None => self.conn().execute(
                "UPDATE relays SET last_ok = ?2, last_error = NULL WHERE url = ?1",
                params![url, at],
            )?,
            Some(e) => self.conn().execute(
                "UPDATE relays SET last_error = ?2 WHERE url = ?1",
                params![url, e],
            )?,
        };
        Ok(())
    }

    pub fn seen_src(&self, event_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT src FROM seen_events WHERE event_id = ?1",
                [event_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Remember event ids (first source wins).
    pub fn mark_seen(&self, event_ids: &[&str], src: &str, at: Millis) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for id in event_ids {
            tx.execute(
                "INSERT OR IGNORE INTO seen_events (event_id, src, at) VALUES (?1, ?2, ?3)",
                params![id, src, at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn prune_seen(&self, before: Millis) -> Result<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM seen_events WHERE at < ?1", [before])?)
    }

    pub fn relay_revoked(&self, url: &str, device_id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT 1 FROM relay_revoked WHERE url = ?1 AND device_id = ?2",
                params![url, device_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn mark_relay_revoked(&self, url: &str, device_id: &str, at: Millis) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO relay_revoked (url, device_id, at) VALUES (?1, ?2, ?3)",
            params![url, device_id, at],
        )?;
        Ok(())
    }

    pub fn add_relay_blob(&self, url: &str, blob_id: &str, hash: &[u8]) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO relay_blobs (url, blob_id, content_hash) VALUES (?1, ?2, ?3)",
            params![url, blob_id, hash],
        )?;
        Ok(())
    }

    pub fn relay_blobs(&self, url: &str, limit: u32) -> Result<Vec<(String, Vec<u8>)>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT blob_id, content_hash FROM relay_blobs WHERE url = ?1 LIMIT ?2")?;
        let rows = stmt.query_map(params![url, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn remove_relay_blob(&self, url: &str, blob_id: &str) -> Result<()> {
        self.conn().execute(
            "DELETE FROM relay_blobs WHERE url = ?1 AND blob_id = ?2",
            params![url, blob_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(id: &str) -> Envelope {
        Envelope {
            v: 1,
            event_id: id.into(),
            device_id: "D".into(),
            ts: 1,
            nonce: "n".repeat(32),
            ct: "c".into(),
        }
    }

    #[test]
    fn property_compaction_preserves_winners_across_arrival_orders() {
        // 409feff: insertion order cannot establish the winning revision.
        // A stale deletion, tied clocks and a legacy row may arrive anywhere.
        for seed in 1..=64u32 {
            let mut state = seed;
            let mut rows = [
                ("add", "ClipAdded", Some(100)),
                ("obsolete", "ClipAdded", Some(80)),
                ("legacy", "ClipAdded", None),
                ("winner", "ClipUpdated", Some(110)),
                ("tie", "ClipUpdated", Some(110)),
                ("old", "ClipUpdated", Some(85)),
                ("deleted", "ClipDeleted", Some(90)),
            ];
            for i in (1..rows.len()).rev() {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                rows.swap(i, (state >> 16) as usize % (i + 1));
            }
            let db = SyncDb::open_in_memory().unwrap();
            for (id, kind, clock) in rows {
                let event = env(id);
                let (seq, inserted) = db.append_revision(&event, "tag", kind, clock, 0).unwrap();
                assert!(inserted);
                assert_eq!(
                    db.append_revision(&event, "tag", kind, clock, 1).unwrap(),
                    (seq, false)
                );
            }
            let mut cursor = 0;
            let mut ids = Vec::new();
            loop {
                let page = db.envelopes_since(cursor, 1 + seed % 4).unwrap();
                if page.is_empty() {
                    break;
                }
                for row in page {
                    assert!(row.seq > cursor, "seed {seed}");
                    cursor = row.seq;
                    ids.push(row.env.event_id);
                }
            }
            for required in ["add", "legacy", "winner", "tie", "deleted"] {
                assert_eq!(
                    ids.iter().filter(|id| id.as_str() == required).count(),
                    1,
                    "seed {seed}: {ids:?}"
                );
            }
            db.block_tags(std::iter::once("tag".to_owned())).unwrap();
            assert!(db.envelopes_since(0, 10).unwrap().is_empty(), "seed {seed}");
        }
    }

    #[cfg(feature = "hub")]
    #[test]
    fn property_enrollment_preserves_prior_devices_and_scopes_new_history() {
        // 409feff: no pairing should recover previously retired history.
        // Compare each device to the live set at its own enrollment.
        let db = SyncDb::open_in_memory().unwrap();
        let mut live = std::collections::HashSet::new();
        for n in 0..32 {
            let tag = format!("tag-{n}");
            db.append_test_revision(&env(&tag), &tag, "ClipAdded", n)
                .unwrap();
            live.insert(tag);
        }
        let mut devices = Vec::new();
        for n in 0..12 {
            let phone = DeviceRow {
                id: format!("phone-{n}"),
                name: "phone".into(),
                platform: "android".into(),
                paired_at: n,
                revoked_at: None,
                last_seen: None,
                is_self: false,
            };
            for offset in 0..3 {
                live.remove(&format!("tag-{}", (n * 3 + offset) * 13 % 32));
            }
            db.enroll_device(&phone, b"token", &live).unwrap();
            devices.push((phone.id, live.clone()));
            for (id, allowed) in &devices {
                let actual = db
                    .envelopes_for(Some(id), 0, 64)
                    .unwrap()
                    .into_iter()
                    .map(|row| row.env.event_id)
                    .collect::<std::collections::HashSet<_>>();
                assert_eq!(&actual, allowed, "generation {n}, device {id}");
            }
        }
    }

    #[test]
    fn reversed_event_revisions_keep_winners_and_ties() {
        let db = SyncDb::open_in_memory().unwrap();
        for (id, kind, revision) in [
            ("new", "ClipAdded", 100),
            ("winner", "ClipUpdated", 110),
            ("older", "ClipUpdated", 90),
            ("tie", "ClipUpdated", 110),
            ("stale", "ClipDeleted", 95),
        ] {
            db.append_revision(&env(id), "tag", kind, Some(revision), 0)
                .unwrap();
        }
        let ids: Vec<_> = db
            .envelopes_since(0, 20)
            .unwrap()
            .into_iter()
            .map(|e| e.env.event_id)
            .collect();
        assert_eq!(ids, ["new", "winner", "tie", "stale"]);
    }

    #[test]
    fn log_appends_idempotently_and_compacts() {
        let db = SyncDb::open_in_memory().unwrap();
        assert_eq!(
            db.append_test_revision(&env("A1"), "h1", "ClipAdded", 0)
                .unwrap(),
            (1, true)
        );
        assert_eq!(
            db.append_test_revision(&env("U1"), "h1", "ClipUpdated", 0)
                .unwrap(),
            (2, true)
        );
        assert_eq!(
            db.append_test_revision(&env("A2"), "h1", "ClipAdded", 0)
                .unwrap(),
            (3, true)
        );
        assert_eq!(
            db.append_test_revision(&env("A2"), "h1", "ClipAdded", 0)
                .unwrap(),
            (3, false)
        );
        assert_eq!(
            db.append_test_revision(&env("B1"), "h2", "ClipAdded", 0)
                .unwrap(),
            (4, true)
        );
        let ids = |db: &SyncDb| -> Vec<String> {
            db.envelopes_since(0, 100)
                .unwrap()
                .into_iter()
                .map(|e| e.env.event_id)
                .collect()
        };
        assert_eq!(ids(&db), ["U1", "A2", "B1"]);
        db.append_test_revision(&env("D1"), "h1", "ClipDeleted", 0)
            .unwrap();
        assert_eq!(ids(&db), ["B1", "D1"]);
        // A later add keeps the tombstone.
        db.append_test_revision(&env("A3"), "h1", "ClipAdded", 0)
            .unwrap();
        assert_eq!(ids(&db), ["B1", "D1", "A3"]);
        assert_eq!(db.head_seq().unwrap(), 6);
        assert_eq!(db.envelopes_since(5, 10).unwrap().len(), 1);
    }

    #[test]
    #[cfg(feature = "hub")]
    fn enrollment_excludes_historical_rows_and_unscoped_relay_credentials() {
        let db = SyncDb::open_in_memory().unwrap();
        let mut device = DeviceRow {
            id: "old".into(),
            name: "phone".into(),
            platform: "android".into(),
            paired_at: 1,
            revoked_at: None,
            last_seen: None,
            is_self: false,
        };
        db.upsert_device(&device, Some(b"token")).unwrap();
        db.append_test_revision(&env("A"), "a", "ClipAdded", 1)
            .unwrap();
        db.append_test_revision(&env("B"), "b", "ClipAdded", 2)
            .unwrap();
        db.append_test_revision(&env("R"), "config", "SpaceConfig", 3)
            .unwrap();
        device.id = "new".into();
        db.enroll_device(&device, b"token", &["b".to_owned()].into())
            .unwrap();
        let seqs = |id| {
            db.envelopes_for(Some(id), 0, 100)
                .unwrap()
                .into_iter()
                .map(|s| s.seq)
                .collect::<Vec<_>>()
        };
        assert_eq!(seqs("old"), [1, 2, 3]);
        assert_eq!(seqs("new"), [2]);
        db.append_test_revision(&env("A2"), "a", "ClipAdded", 4)
            .unwrap();
        assert_eq!(seqs("new"), [2, 4]);
    }

    #[test]
    fn outgoing_pages_bound_encoded_bytes_and_keep_progress() {
        let db = SyncDb::open_in_memory().unwrap();
        for n in 0..6 {
            let mut row = env(&format!("event-{n}"));
            row.ct = "x".repeat(2 * 1024 * 1024 * 4 / 3);
            db.push_outbox(&row, None, 0).unwrap();
        }
        let page = db.outbox(100).unwrap();
        assert_eq!(page.len(), 4);
        db.remove_outbox(&page.into_iter().map(|r| r.env.event_id).collect::<Vec<_>>())
            .unwrap();
        assert_eq!(db.outbox(100).unwrap().len(), 2);
    }

    #[test]
    fn devices_and_revoke() {
        let db = SyncDb::open_in_memory().unwrap();
        let d = DeviceRow {
            id: "P1".into(),
            name: "Phone".into(),
            platform: "android".into(),
            paired_at: 1,
            revoked_at: None,
            last_seen: None,
            is_self: false,
        };
        db.upsert_device(&d, Some(b"sealed")).unwrap();
        assert_eq!(db.active_token("P1").unwrap(), Some(b"sealed".to_vec()));
        assert!(!db.is_revoked("P1").unwrap());
        assert!(db.revoke_device("P1", 5).unwrap());
        assert!(!db.revoke_device("P1", 6).unwrap());
        assert_eq!(db.active_token("P1").unwrap(), None);
        assert!(db.is_revoked("P1").unwrap());
        assert!(db.is_revoked("nobody").unwrap());
        assert_eq!(db.devices().unwrap()[0].revoked_at, Some(5));
    }

    #[test]
    fn relays_seen_and_migration() {
        let db = SyncDb::open_in_memory().unwrap();
        db.upsert_relay("https://r", b"sealed", 5, true).unwrap();
        db.set_relay_pull_seq("https://r", 7).unwrap();
        db.set_relay_pull_seq("https://r", 3).unwrap();
        // A new enroll key keeps cursors and the enrolled flag.
        db.upsert_relay("https://r", b"sealed2", 6, false).unwrap();
        let r = db.relay("https://r").unwrap().unwrap();
        assert_eq!(
            (
                r.enroll_sealed.as_slice(),
                r.pull_seq,
                r.enrolled,
                r.added_at
            ),
            (&b"sealed2"[..], 7, true, 5)
        );
        db.set_relay_result("https://r", 9, Some("down")).unwrap();
        db.set_relay_result("https://r", 10, None).unwrap();
        let r = db.relay("https://r").unwrap().unwrap();
        assert_eq!((r.last_ok, r.last_error), (Some(10), None));
        db.mark_seen(&["E1"], "hub", 1).unwrap();
        db.mark_seen(&["E1", "E2"], "https://r", 2).unwrap();
        assert_eq!(db.seen_src("E1").unwrap().as_deref(), Some("hub"));
        assert_eq!(db.prune_seen(2).unwrap(), 1);
        db.add_relay_blob("https://r", "b1", b"h").unwrap();
        db.mark_relay_revoked("https://r", "P1", 1).unwrap();
        assert!(db.relay_revoked("https://r", "P1").unwrap());
        assert!(db.remove_relay("https://r").unwrap());
        assert!(db.relay_blobs("https://r", 10).unwrap().is_empty());
        assert!(!db.relay_revoked("https://r", "P1").unwrap());
        db.append_test_revision(&env("C1"), "cfg", "SpaceConfig", 0)
            .unwrap();
        db.append_test_revision(&env("C2"), "cfg", "SpaceConfig", 0)
            .unwrap();
        assert_eq!(db.envelope_count().unwrap(), 1, "newest config only");
    }

    #[test]
    fn outbox_and_state() {
        let db = SyncDb::open_in_memory().unwrap();
        assert!(db.space().unwrap().is_none());
        db.push_outbox(&env("E1"), Some(("b1", b"h")), 0).unwrap();
        db.push_outbox(&env("E2"), None, 0).unwrap();
        db.push_outbox(&env("E2"), None, 0).unwrap();
        let rows = db.outbox(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].blob, Some(("b1".to_owned(), b"h".to_vec())));
        db.remove_outbox(&["E1".into()]).unwrap();
        assert_eq!(db.outbox_len().unwrap(), 1);
        db.set_i64("last_seq", 9).unwrap();
        assert_eq!(db.get_i64("last_seq").unwrap(), 9);
        db.set_deleted_clock(b"h", 10).unwrap();
        db.set_deleted_clock(b"h", 5).unwrap();
        assert_eq!(db.clock(b"h").unwrap().deleted_at, Some(10));
    }
}
