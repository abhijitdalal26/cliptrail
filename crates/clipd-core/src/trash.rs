//! Trash: deleted clips you can restore for a while.
//!
//! [`Pipeline::trash`] moves a row from `clips` into the `trash` table (same
//! columns plus `deleted_at`) in one transaction. Leaving `clips` fires the
//! usual delete triggers, so search forgets it and paired devices delete it;
//! [`Pipeline::restore`] moves it back, which syncs as a new copy. Image files
//! stay on disk until the clip is purged. Masked (sensitive) clips skip the
//! trash and are deleted right away.
//!
//! Only the desktop dashboard uses the trash; other delete paths (sync,
//! retention, CLI, Android) delete permanently.

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::model::{Clip, ClipSummary, Millis};
use crate::pipeline::{Pipeline, remove_files};
use crate::store::{SUMMARY_COL_COUNT, SUMMARY_COLS, Store, summary_from_row};

/// Trashed clips older than this are purged by [`Pipeline::purge_old_trash`].
pub const TRASH_KEEP_MS: Millis = 30 * 24 * 60 * 60 * 1000;

/// Every column of `clips` except `pk`, in the order both tables use.
const CLIP_COLS: &str = "id, content_hash, kind, subkind, text, html, files, image_path, \
     thumb_path, width, height, char_count, line_count, source_app, device_id, created_at, \
     last_seen_at, copy_count, pinned, masked, expires_at, collection_id";

/// Migration v3 (see `store::MIGRATIONS`).
pub(crate) const SCHEMA_V3: &str = r#"
CREATE TABLE trash (
    id           TEXT    NOT NULL PRIMARY KEY,
    deleted_at   INTEGER NOT NULL,
    content_hash BLOB    NOT NULL,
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
CREATE INDEX trash_deleted ON trash(deleted_at DESC);
"#;

/// A clip in the trash.
#[derive(Debug, Clone, Serialize)]
pub struct TrashedClip {
    #[serde(flatten)]
    pub summary: ClipSummary,
    pub deleted_at: Millis,
}

/// What [`Pipeline::trash`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashOutcome {
    Trashed,
    /// Sensitive clips aren't kept: deleted for good.
    Deleted,
    Missing,
}

/// Image/thumbnail paths of trash rows matching `where_sql`, then delete them.
fn purge_where(store: &Store, where_sql: &str, arg: rusqlite::types::Value) -> Result<Vec<String>> {
    let conn = store.conn();
    let mut stmt = conn.prepare(&format!(
        "DELETE FROM trash WHERE {where_sql} RETURNING image_path, thumb_path"
    ))?;
    let rows = stmt.query_map([arg], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<String>>(1)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (a, b) = row?;
        out.extend(a);
        out.extend(b);
    }
    Ok(out)
}

impl Store {
    /// Trashed clips, most recently deleted first.
    pub fn list_trash(&self, limit: u32, before: Option<Millis>) -> Result<Vec<TrashedClip>> {
        self.list_trash_page(limit, before, None)
    }

    pub fn list_trash_page(
        &self,
        limit: u32,
        before: Option<Millis>,
        before_id: Option<&str>,
    ) -> Result<Vec<TrashedClip>> {
        let args = params![limit.clamp(1, 500), before, before_id];
        let (cursor, bindings) = match (before, before_id) {
            (Some(_), Some(_)) => ("WHERE (c.deleted_at, c.id) < (?2, ?3)", args),
            (Some(_), None) => ("WHERE c.deleted_at < ?2", &args[..2]),
            (None, _) => ("", &args[..1]),
        };
        let sql = format!(
            "SELECT {SUMMARY_COLS}, c.deleted_at FROM (SELECT * FROM trash WHERE expires_at IS NULL OR expires_at>(SELECT ct_now_ms())) c \
             {cursor} ORDER BY c.deleted_at DESC, c.id DESC LIMIT ?1"
        );
        let conn = self.conn();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(bindings, |r| {
            Ok(TrashedClip {
                summary: summary_from_row(r)?,
                deleted_at: r.get(SUMMARY_COL_COUNT)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A clip in the trash, in full.
    pub fn get_trashed(&self, id: &str) -> Result<Option<Clip>> {
        let sql = format!(
            "SELECT {SUMMARY_COLS}, c.text, c.html, c.image_path FROM trash c WHERE c.id = ?1 AND (expires_at IS NULL OR expires_at>(SELECT ct_now_ms()))"
        );
        Ok(self
            .conn()
            .query_row(&sql, [id], |r| {
                Ok(Clip {
                    summary: summary_from_row(r)?,
                    text: r.get(SUMMARY_COL_COUNT)?,
                    html: crate::classify::safe_html(r.get(SUMMARY_COL_COUNT + 1)?),
                    image_path: r.get(SUMMARY_COL_COUNT + 2)?,
                })
            })
            .optional()?)
    }

    pub fn trash_count(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT count(*) FROM trash WHERE expires_at IS NULL OR expires_at>(SELECT ct_now_ms())", [], |r| r.get(0))?)
    }
}

impl Pipeline {
    /// Move a clip to the trash (sensitive clips are deleted instead).
    pub fn trash(&self, id: &str) -> Result<TrashOutcome> {
        let store = self.store();
        let mut conn = store.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let masked: Option<bool> = tx
            .query_row("SELECT masked FROM clips WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        match masked {
            None => return Ok(TrashOutcome::Missing),
            Some(true) => {
                tx.execute("DELETE FROM clips WHERE id = ?1", [id])?;
                tx.commit()?;
                return Ok(TrashOutcome::Deleted);
            }
            Some(false) => {}
        }
        tx.execute(
            &format!(
                "INSERT OR REPLACE INTO trash (deleted_at, {CLIP_COLS}) \
                 SELECT ?2, {CLIP_COLS} FROM clips WHERE id = ?1"
            ),
            params![id, crate::now_millis()],
        )?;
        tx.execute("DELETE FROM clips WHERE id = ?1", [id])?;
        // The journal trigger uses SQLite's clock. Record its exact value
        // even if copying the row and deleting it straddled a millisecond.
        tx.execute(
            "UPDATE trash SET deleted_at = (SELECT at FROM clip_journal ORDER BY seq DESC LIMIT 1)
             WHERE id = ?1 AND content_hash NOT IN (SELECT content_hash FROM device_only)",
            [id],
        )?;
        tx.commit()?;
        Ok(TrashOutcome::Trashed)
    }

    /// Put a trashed clip back. Returns false if it's no longer in the trash.
    /// If the same content was copied again meanwhile, the trashed copy is
    /// dropped (the live one already has it).
    pub fn restore(&self, id: &str) -> Result<bool> {
        let store = self.store();
        let mut stale_files = Vec::new();
        {
            let mut conn = store.conn();
            let tx = conn.transaction()?;
            let Some(hash): Option<Vec<u8>> = tx
                .query_row("SELECT content_hash FROM trash WHERE id = ?1 AND (expires_at IS NULL OR expires_at>(SELECT ct_now_ms()))", [id], |r| {
                    r.get(0)
                })
                .optional()?
            else {
                return Ok(false);
            };
            let live: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM clips WHERE content_hash = ?1 OR id = ?2)",
                params![hash, id],
                |r| r.get(0),
            )?;
            if live {
                let (a, b): (Option<String>, Option<String>) = tx.query_row(
                    "SELECT image_path, thumb_path FROM trash WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                stale_files.extend(a);
                stale_files.extend(b);
            } else {
                // The add trigger uses last_seen_at. An old timestamp would
                // be ignored by peers that already saw our tombstone.
                tx.execute(
                    "UPDATE trash SET last_seen_at = max(last_seen_at, ?2, deleted_at + 1),
                        collection_id = CASE WHEN EXISTS (
                            SELECT 1 FROM collections WHERE id = trash.collection_id AND deleted_at IS NOT NULL
                        ) THEN NULL ELSE collection_id END WHERE id = ?1",
                    params![id, crate::now_millis()],
                )?;
                tx.execute(
                    &format!("INSERT INTO clips ({CLIP_COLS}) SELECT {CLIP_COLS} FROM trash WHERE id = ?1"),
                    [id],
                )?;
            }
            tx.execute("DELETE FROM trash WHERE id = ?1", [id])?;
            tx.commit()?;
        }
        remove_files(&stale_files);
        Ok(true)
    }

    /// Delete one trashed clip for good.
    pub fn purge(&self, id: &str) -> Result<()> {
        let files = purge_where(self.store(), "id = ?1", id.to_owned().into())?;
        remove_files(&files);
        Ok(())
    }

    /// Empty the trash. Returns how many clips were removed.
    pub fn empty_trash(&self) -> Result<usize> {
        let n = self.store().trash_count()? as usize;
        let files = purge_where(self.store(), "?1 = 1", 1i64.into())?;
        remove_files(&files);
        Ok(n)
    }

    /// Purge clips trashed more than [`TRASH_KEEP_MS`] ago.
    pub fn purge_old_trash(&self) -> Result<()> {
        let cutoff = crate::now_millis() - TRASH_KEEP_MS;
        let files = purge_where(
            self.store(),
            "deleted_at < ?1 OR expires_at<=(SELECT ct_now_ms())",
            cutoff.into(),
        )?;
        remove_files(&files);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::model::{RawClip, RawContent};
    use crate::{IngestOutcome, Pipeline, PipelineConfig};

    use super::*;

    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn setup() -> (TempDir, Pipeline) {
        let dir = std::env::temp_dir().join(format!("clipd-trash-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Pipeline::open(PipelineConfig::with_defaults(dir.clone()).unwrap()).unwrap();
        (TempDir(dir), p)
    }

    fn ingest(p: &Pipeline, content: RawContent) -> String {
        match p
            .ingest(RawClip {
                content,
                source_app: Some("test.exe".into()),
                captured_at: crate::now_millis(),
                source_url: None,
            })
            .unwrap()
        {
            IngestOutcome::Stored { id, .. } | IngestOutcome::Bumped { id, .. } => id,
            other => panic!("{other:?}"),
        }
    }

    fn text(p: &Pipeline, t: &str) -> String {
        ingest(
            p,
            RawContent::Text {
                text: t.into(),
                html: None,
            },
        )
    }

    fn search(p: &Pipeline, q: &str) -> usize {
        p.store()
            .list(&crate::ListQuery {
                search: Some(q.into()),
                ..Default::default()
            })
            .unwrap()
            .len()
    }

    #[test]
    fn restored_add_is_newer_than_the_delete_and_keeps_creation_time() {
        let (_dir, p) = setup();
        let id = text(&p, "restore timestamp");
        let st = p.store();
        st.conn()
            .execute("UPDATE clips SET created_at=20, last_seen_at=30", [])
            .unwrap();
        st.set_pinned(&id, true).unwrap();
        p.trash(&id).unwrap();
        let e = st.journal_since(0, 100).unwrap().pop().unwrap();
        assert_eq!(e.op, crate::JournalOp::Delete);
        assert_eq!(st.list_trash(1, None).unwrap()[0].deleted_at, e.at);
        // Exercise a clock rollback or a same-tick restore too.
        let later = crate::now_millis() + 60_000;
        st.conn()
            .execute("UPDATE trash SET deleted_at = ?1", [later])
            .unwrap();
        p.restore(&id).unwrap();
        let restored = st.get(&id).unwrap().unwrap().summary;
        assert!(restored.pinned);
        assert_eq!(restored.created_at, 20);
        assert!(restored.last_seen_at > later);
        let journal = st.journal_since(e.seq, 100).unwrap();
        assert!(
            journal
                .iter()
                .any(|e| e.op == crate::JournalOp::Upsert && e.at == restored.last_seen_at)
        );
    }

    #[test]
    fn trash_paginates_tied_times_with_a_stable_id() {
        let (_dir, p) = setup();
        let st = p.store();
        for i in 0..81 {
            p.trash(&text(&p, &format!("trash item {i}"))).unwrap();
        }
        st.conn()
            .execute("UPDATE trash SET deleted_at=200", [])
            .unwrap();
        let first = st.list_trash_page(80, None, None).unwrap();
        assert_eq!(first.len(), 80);
        let last = first.last().unwrap();
        let next = st
            .list_trash_page(80, Some(last.deleted_at), Some(&last.summary.id))
            .unwrap();
        assert_eq!(next.len(), 1);
        assert!(next[0].summary.id < last.summary.id);
        assert!(
            st.list_trash_page(80, Some(200), Some(&next[0].summary.id))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn trash_restore_purge() {
        let (_d, p) = setup();
        let id = text(&p, "the quick brown fox");
        assert_eq!(p.trash(&id).unwrap(), TrashOutcome::Trashed);
        assert!(p.store().get(&id).unwrap().is_none());
        assert_eq!(search(&p, "brown"), 0);
        let t = p.store().list_trash(50, None).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].summary.id, id);
        assert!(p.store().get_trashed(&id).unwrap().unwrap().text.is_some());

        assert!(p.restore(&id).unwrap());
        assert!(p.store().get(&id).unwrap().is_some());
        assert_eq!(search(&p, "brown"), 1);
        assert_eq!(p.store().trash_count().unwrap(), 0);
        assert!(!p.restore(&id).unwrap());

        p.trash(&id).unwrap();
        p.purge(&id).unwrap();
        assert_eq!(p.store().trash_count().unwrap(), 0);
        assert_eq!(p.trash("missing").unwrap(), TrashOutcome::Missing);
    }

    #[test]
    fn image_files_live_until_purge_and_recopy_wins() {
        let (_d, p) = setup();
        let rgba = vec![200u8; 8 * 6 * 4];
        let img = || RawContent::Image {
            width: 8,
            height: 6,
            rgba: rgba.clone(),
        };
        let id = ingest(&p, img());
        let thumb = p
            .store()
            .get(&id)
            .unwrap()
            .unwrap()
            .summary
            .thumb_path
            .unwrap();
        p.trash(&id).unwrap();
        assert!(std::path::Path::new(&thumb).exists());

        // Copied again while in the trash: restore keeps the live copy.
        let again = ingest(&p, img());
        assert_ne!(again, id);
        assert!(p.restore(&id).unwrap());
        assert!(!std::path::Path::new(&thumb).exists());
        assert!(p.store().get(&again).unwrap().is_some());

        p.trash(&again).unwrap();
        assert_eq!(p.empty_trash().unwrap(), 1);
        assert_eq!(std::fs::read_dir(_d.0.join("thumbs")).unwrap().count(), 0);
    }
}
