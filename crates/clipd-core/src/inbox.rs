//! Optional phone staging area inside the encrypted local database. Never
//! place a delivery on the OS clipboard or into the replication journal.
use crate::{Kind, Pipeline, RawClip, RawContent, Store, classify_text, now_millis};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use ulid::Ulid;

const DAY: i64 = 86_400_000;

impl Store {
    pub fn inbox_mode(&self, enabled: Option<bool>) -> Result<bool> {
        let db = self.conn();
        if let Some(on) = enabled {
            db.execute("INSERT OR REPLACE INTO inbox_settings VALUES (1,?1)", [on])?;
        }
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_settings WHERE enabled=1)",
            [],
            |r| r.get(0),
        )?)
    }

    /// One current body per content hash. Dismissal keeps a bounded replay
    /// marker in the encrypted database but removes the readable body.
    pub fn receive_inbox(&self, text: &str, revision: i64) -> Result<bool> {
        let hash = crate::pipeline::text_hash(text);
        if text.trim().is_empty()
            || text.len() > 1024 * 1024
            || classify_text(text).kind == Kind::Sensitive
            || self.is_device_only(&hash)?
        {
            return Ok(false);
        }
        let mut db = self.conn();
        let tx = db.transaction()?;
        let changed = tx.execute(
            "INSERT INTO inbox(id,hash,body,revision,received) VALUES (?1,?2,?3,?4,?5)
            ON CONFLICT(hash) DO UPDATE SET id=excluded.id,body=excluded.body,revision=excluded.revision,received=excluded.received
            WHERE excluded.revision>inbox.revision",
            params![Ulid::generate().to_string(), hash, text, revision, now_millis()],
        )?;
        tx.execute_batch("UPDATE inbox SET body=NULL WHERE id IN (SELECT id FROM inbox WHERE body IS NOT NULL ORDER BY received DESC,rowid DESC LIMIT -1 OFFSET 32);
            DELETE FROM inbox WHERE id IN (SELECT id FROM inbox ORDER BY received DESC,rowid DESC LIMIT -1 OFFSET 1024);")?;
        tx.commit()?;
        Ok(changed > 0)
    }

    pub fn expire_inbox(&self) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE inbox SET body=NULL WHERE body IS NOT NULL
             AND (received<=?1 OR hash IN (SELECT content_hash FROM device_only))",
            [now_millis() - DAY],
        )?)
    }

    pub fn inbox_items(&self) -> Result<Vec<(String, String)>> {
        self.expire_inbox()?;
        let db = self.conn();
        let mut stmt = db.prepare(
            "SELECT id,body FROM inbox WHERE body IS NOT NULL ORDER BY received DESC,rowid DESC",
        )?;
        Ok(stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
}

impl Pipeline {
    pub fn finish_inbox(&self, id: &str, save: bool) -> Result<()> {
        let s = self.store();
        if save {
            let text: String = s
                .conn()
                .query_row(
                    "SELECT body FROM inbox WHERE id=?1 AND received>?2 AND body IS NOT NULL",
                    params![id, now_millis() - DAY],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| anyhow::anyhow!("Item unavailable"))?;
            let hash = crate::pipeline::text_hash(&text);
            ensure!(
                classify_text(&text).kind != Kind::Sensitive && !s.is_device_only(&hash)?,
                "Item unavailable"
            );
            if s.id_for_hash(&hash)?.is_none() {
                let result = self.ingest(RawClip {
                    content: RawContent::Text { text, html: None },
                    source_app: None,
                    captured_at: now_millis(),
                    source_url: None,
                })?;
                ensure!(
                    !matches!(result, crate::IngestOutcome::Skipped { .. }),
                    "Unable to save item"
                );
            }
        }
        s.conn()
            .execute("UPDATE inbox SET body=NULL WHERE id=?1", [id])?;
        Ok(())
    }
}

#[test]
fn inbox_replay_and_dismiss_are_independent_of_history() -> Result<()> {
    let s = Store::open_in_memory()?;
    assert!(!s.inbox_mode(None)?);
    assert!(s.inbox_mode(Some(true))?);
    assert!(s.receive_inbox("an ordinary note", 1)?);
    assert!(!s.receive_inbox("an ordinary note", 1)?);
    assert!(!s.receive_inbox("123456", 2)?);
    assert_eq!(s.inbox_items()?.len(), 1);
    assert_eq!(s.stats()?.total, 0);
    s.conn().execute("UPDATE inbox SET body=NULL", [])?;
    assert!(!s.receive_inbox("an ordinary note", 1)?);
    assert!(s.inbox_items()?.is_empty());
    assert!(s.receive_inbox("an ordinary note", 2)?);
    assert_eq!(s.journal_head()?, 0);
    Ok(())
}

#[test]
fn eviction_and_expiry_keep_replay_markers() -> Result<()> {
    let s = Store::open_in_memory()?;
    for i in 0..33 {
        assert!(s.receive_inbox(&format!("ordinary note {i}"), 1)?);
    }
    let visible = s.inbox_items()?;
    assert_eq!(visible.len(), 32);
    assert!(!visible.iter().any(|(_, text)| text == "ordinary note 0"));
    for i in 0..33 {
        assert!(!s.receive_inbox(&format!("ordinary note {i}"), 1)?);
    }
    s.conn()
        .execute("UPDATE inbox SET received=?1", [now_millis() - DAY])?;
    assert!(s.inbox_items()?.is_empty());
    for i in 0..33 {
        assert!(!s.receive_inbox(&format!("ordinary note {i}"), 1)?);
    }
    assert!(s.receive_inbox("ordinary note 1", 2)?);
    assert_eq!(s.inbox_items()?.len(), 1);
    Ok(())
}
