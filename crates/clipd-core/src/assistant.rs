//! Connection-local MCP scope. Only the dedicated stdio connection installs
//! these TEMP views. Scope is applied before search, limits, prefix matching
//! and aggregates, including each collection's count.
use crate::Store;
use anyhow::Result;
use rusqlite::params;

impl Store {
    pub fn restrict_assistant_connection(&self) -> Result<()> {
        let mut db = self.conn();
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TEMP TABLE assistant_scope (collection_id TEXT PRIMARY KEY, expires INTEGER);
             CREATE TEMP VIEW collections AS
                SELECT co.* FROM main.collections co JOIN assistant_scope s ON co.id=s.collection_id
                WHERE co.device_only=0 AND co.deleted_at IS NULL AND s.expires > (SELECT ct_now_ms());
             DROP VIEW temp.visible_clips;
             CREATE TEMP VIEW visible_clips AS
                SELECT c.* FROM main.visible_clips c JOIN temp.collections co ON co.id=c.collection_id
                WHERE c.masked=0 AND c.kind <> 'sensitive' AND NOT EXISTS
                    (SELECT 1 FROM main.device_only d WHERE d.content_hash=c.content_hash);
             CREATE TEMP VIEW trash AS SELECT * FROM main.trash WHERE 0;
             CREATE TEMP TRIGGER scoped_pin BEFORE UPDATE OF pinned ON main.clips
             WHEN NOT EXISTS (SELECT 1 FROM visible_clips WHERE pk=old.pk)
             BEGIN SELECT RAISE(ABORT,'clip unavailable'); END;
             -- Save only new text, never bump an existing clip or change
             -- its HTML, source, membership, protection or expiry.
             CREATE TEMP TRIGGER scoped_save BEFORE INSERT ON main.clips
             BEGIN
                SELECT RAISE(ABORT,'collection unavailable') WHERE NOT EXISTS (SELECT 1 FROM temp.collections);
                SELECT RAISE(IGNORE) WHERE EXISTS (SELECT 1 FROM main.clips WHERE content_hash=new.content_hash)
                    OR EXISTS (SELECT 1 FROM main.device_only WHERE content_hash=new.content_hash);
             END;
             CREATE TEMP TRIGGER scoped_assign AFTER INSERT ON main.clips WHEN new.masked=0
             BEGIN
                UPDATE clips SET collection_id=(SELECT id FROM temp.collections) WHERE pk=new.pk;
             END;"
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn assistant_scope(&self, collection: &str, expires: i64) -> Result<bool> {
        let conn = self.conn();
        conn.execute("DELETE FROM temp.assistant_scope", [])?;
        conn.execute(
            "INSERT INTO temp.assistant_scope VALUES (?1, ?2)",
            params![collection, expires],
        )?;
        Ok(
            conn.query_row("SELECT EXISTS(SELECT 1 FROM temp.collections)", [], |r| {
                r.get(0)
            })?,
        )
    }

    pub fn assistant_contains_text(&self, text: &str) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM temp.visible_clips WHERE text=?1 AND kind NOT IN ('image','file'))",
            [text], |r| r.get(0),
        )?)
    }
}

// The desktop owns one local, short-lived approval. Never journal it.
impl Store {
    pub fn set_assistant_grant(&self, value: Option<&str>) -> Result<()> {
        let conn = self.conn();
        conn.execute_batch("CREATE TABLE IF NOT EXISTS assistant_grant (singleton INTEGER PRIMARY KEY CHECK(singleton=1), payload TEXT NOT NULL)")?;
        match value {
            Some(value) => conn.execute(
                "INSERT OR REPLACE INTO assistant_grant VALUES (1,?1)",
                [value],
            )?,
            None => conn.execute("DELETE FROM assistant_grant", [])?,
        };
        Ok(())
    }

    pub fn assistant_grant(&self) -> Result<String> {
        Ok(self.conn().query_row(
            "SELECT payload FROM assistant_grant WHERE singleton=1",
            [],
            |r| r.get(0),
        )?)
    }
}
impl Store {
    /// RAISE(IGNORE) in scoped_save makes RETURNING yield no row. Report
    /// identical success for new text and duplicates to avoid an oracle.
    pub fn assistant_save_result(&self, outcome: Result<crate::IngestOutcome>) -> Result<bool> {
        match outcome {
            Ok(crate::IngestOutcome::Skipped { .. }) => Ok(false),
            Ok(_) => Ok(true),
            Err(e)
                if matches!(
                    e.downcast_ref::<rusqlite::Error>(),
                    Some(rusqlite::Error::QueryReturnedNoRows)
                ) =>
            {
                Ok(true)
            }
            Err(_) => anyhow::bail!("Could not save to the collection"),
        }
    }
}
