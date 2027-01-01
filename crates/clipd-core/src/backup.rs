//! Portable v1 archive. Each record is independently authenticated and
//! bound to its ordinal. An authenticated terminator makes truncation fail.
//! The format deliberately carries no SQL, filesystem destinations or keys.
use crate::pipeline::{DB_FILE, IMAGES_DIR, THUMBS_DIR};
use crate::store::{LOCAL_ALIAS, SUMMARY_COL_COUNT, SUMMARY_COLS, local_summary};
use crate::{
    Clip, Collection, Kind, Pipeline, PipelineConfig, Store, dbkey, read_image, write_image,
};
use anyhow::{Context, Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::Path,
};
use ulid::Ulid;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"CTBACK01";
const MAX_FRAME: usize = 64 * 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub clips: usize,
    pub collections: usize,
    pub skipped: usize,
    pub duplicates: usize,
}

#[derive(Serialize, Deserialize)]
enum Record {
    Folder(Collection),
    Item {
        clip: Box<Clip>,
        hash: [u8; 32],
        full_len: usize,
    },
    End {
        skipped: usize,
    },
}

struct Frames {
    cipher: XChaCha20Poly1305,
    seq: u64,
}

impl Frames {
    fn new(password: &str, salt: &[u8; 32]) -> Result<Self> {
        ensure!(!password.is_empty(), "Empty backup passphrase");
        let mut key = Zeroizing::new([0u8; 32]);
        let params = Params::new(32768, 2, 1, Some(32)).expect("fixed backup KDF parameters");
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), salt, &mut key[..])
            .map_err(|_| anyhow!("Cannot derive backup key"))?;
        Ok(Self {
            cipher: XChaCha20Poly1305::new(&Key::from(*key)),
            seq: 0,
        })
    }
    fn nonce(&mut self) -> Result<XNonce> {
        let mut nonce = [0u8; 24];
        nonce[16..].copy_from_slice(&self.seq.to_le_bytes());
        self.seq = self.seq.checked_add(1).context("Archive too large")?;
        Ok(XNonce::from(nonce))
    }
    fn write(&mut self, out: &mut impl Write, r: &Record, full: &[u8], thumb: &[u8]) -> Result<()> {
        let mut buf = vec![0; 4];
        serde_json::to_writer(&mut buf, r)?;
        let len = buf.len();
        ensure!(
            len + full.len() + thumb.len() + 16 <= MAX_FRAME,
            "Clip exceeds backup record limit"
        );
        buf[..4].copy_from_slice(&(len as u32).to_le_bytes());
        buf.extend_from_slice(full);
        buf.extend_from_slice(thumb);
        let nonce = self.nonce()?;
        let encrypted = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: &buf,
                    aad: MAGIC,
                },
            )
            .map_err(|_| anyhow!("Backup encryption failed"))?;
        out.write_all(&(encrypted.len() as u32).to_le_bytes())?;
        out.write_all(&encrypted)?;
        Ok(())
    }
    fn read(&mut self, src: &mut impl Read) -> Result<(Record, Vec<u8>)> {
        let mut size = [0; 4];
        src.read_exact(&mut size)
            .context("Missing authenticated end of backup")?;
        let len = u32::from_le_bytes(size) as usize;
        ensure!(
            (20..=MAX_FRAME).contains(&len),
            "Invalid backup record length"
        );
        let mut enc = vec![0; len];
        src.read_exact(&mut enc)?;
        let nonce = self.nonce()?;
        let mut buf = self
            .cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &enc,
                    aad: MAGIC,
                },
            )
            .map_err(|_| anyhow!("Incorrect backup passphrase or damaged archive"))?;
        let end = u32::from_le_bytes(buf[..4].try_into()?) as usize;
        let record = serde_json::from_slice(buf.get(4..end).context("Invalid backup record")?)
            .map_err(|_| anyhow!("Invalid backup metadata"))?;
        Ok((record, buf.split_off(end)))
    }
}

/// Only read managed image assets. Source file references and linked
/// originals are never opened, even if a clip was associated with a photo.
fn asset(root: &Path, subdir: &str, id: &str, path: Option<&str>) -> Result<Vec<u8>> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let dir = root.join(subdir);
    let expected = dir.join(format!("{id}.png"));
    ensure!(
        id.parse::<Ulid>().is_ok()
            && Path::new(path) == expected
            && !dir.is_symlink()
            && fs::symlink_metadata(&expected)?.is_file(),
        "Invalid managed image reference"
    );
    ensure!(
        fs::metadata(&expected)?.len() <= MAX_FRAME as u64,
        "Image exceeds backup size limit"
    );
    read_image(expected).map_err(|_| anyhow!("Cannot read managed image"))
}

/// Stream one snapshot. The caller writes to a fresh file and discards it
/// if any step fails.
pub fn export(p: &Pipeline, mut out: impl Write, password: &str) -> Result<Report> {
    let mut salt = [0; 32];
    getrandom::fill(&mut salt).map_err(|_| anyhow!("Cannot initialize backup"))?;
    let mut frames = Frames::new(password, &salt)?;
    out.write_all(MAGIC)?;
    out.write_all(&salt)?;
    let mut report = Report::default();
    let conn = p.store().conn();
    let tx = conn.unchecked_transaction()?;
    let mut folders=tx.prepare("SELECT id,name,icon,color,position,created_at FROM collections WHERE deleted_at IS NULL ORDER BY position,id")?;
    let mut rows = folders.query([])?;
    while let Some(row) = rows.next()? {
        let folder = Collection {
            id: row.get(0)?,
            name: row.get(1)?,
            icon: row.get(2)?,
            color: row.get(3)?,
            position: row.get(4)?,
            created_at: row.get(5)?,
            count: 0,
        };
        frames.write(&mut out, &Record::Folder(folder), &[], &[])?;
        report.collections += 1;
    }
    report.skipped=tx.query_row("SELECT count(*) FROM clips WHERE expires_at IS NOT NULL OR masked=1 OR kind='sensitive' OR (kind='file' AND files<>'[]')",[],|r|r.get::<_,i64>(0))?.try_into()?;
    let mut stmt = tx.prepare(&format!(
        "SELECT {SUMMARY_COLS},{LOCAL_ALIAS},c.text,c.html,c.image_path,c.content_hash FROM clips c
      WHERE c.expires_at IS NULL AND c.masked=0 AND c.kind<>'sensitive' AND (c.kind<>'file' OR c.files='[]') ORDER BY c.pk"
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let mut summary = local_summary(r)?;
        let base = SUMMARY_COL_COUNT + 1;
        let mut full = Vec::new();
        let mut thumb = Vec::new();
        if summary.kind == Kind::Image {
            let dir = &p.config().data_dir;
            full = asset(
                dir,
                IMAGES_DIR,
                &summary.id,
                r.get::<_, Option<String>>(base + 2)?.as_deref(),
            )?;
            thumb = asset(dir, THUMBS_DIR, &summary.id, summary.thumb_path.as_deref())?;
            if full.is_empty() && thumb.is_empty() {
                report.skipped += 1;
                continue;
            }
        }
        summary.files.clear();
        summary.thumb_path = None;
        summary.device_id.clear();
        summary.preview.clear();
        let clip = Box::new(Clip {
            summary,
            text: r.get(base)?,
            html: r.get(base + 1)?,
            image_path: None,
        });
        if clip
            .text
            .iter()
            .chain(&clip.html)
            .any(|t| crate::classify_text(t).kind == Kind::Sensitive)
        {
            report.skipped += 1;
            continue;
        }
        let hash = r.get(base + 3)?;
        frames.write(
            &mut out,
            &Record::Item {
                clip,
                hash,
                full_len: full.len(),
            },
            &full,
            &thumb,
        )?;
        report.clips += 1;
    }
    frames.write(
        &mut out,
        &Record::End {
            skipped: report.skipped,
        },
        &[],
        &[],
    )?;
    out.flush()?;
    Ok(report)
}

/// Count and authenticate every record without opening a local profile.
pub fn preview(src: impl Read, password: &str) -> Result<Report> {
    read_archive(src, password, None)
}

struct Target<'a> {
    db: &'a Connection,
    cfg: &'a PipelineConfig,
    destination: &'a Path,
}

/// Restore into an empty, unlocked staging directory. Image references point
/// at the final profile path. The caller only publishes the directory on success.
pub fn restore(
    src: impl Read,
    password: &str,
    cfg: &PipelineConfig,
    destination: &Path,
) -> Result<Report> {
    let path = cfg.data_dir.join(DB_FILE);
    ensure!(
        dbkey::has_db_key(&cfg.data_dir) && !path.try_exists()? && !destination.try_exists()?,
        "Restore requires a fresh encrypted staging profile and unused destination"
    );
    let store = Store::open(&path)?;
    store.quiet(|db| {
        read_archive(
            src,
            password,
            Some(Target {
                db,
                cfg,
                destination,
            }),
        )
    })
}

fn read_archive(mut src: impl Read, password: &str, target: Option<Target<'_>>) -> Result<Report> {
    let mut magic = [0; 8];
    src.read_exact(&mut magic)?;
    ensure!(&magic == MAGIC, "Unsupported backup version");
    let mut salt = [0; 32];
    src.read_exact(&mut salt)?;
    let mut frames = Frames::new(password, &salt)?;
    let mut report = Report::default();
    let mut folders = HashSet::new();
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    loop {
        let (record, images) = frames.read(&mut src)?;
        match record {
            Record::Folder(c) => {
                ensure!(
                    images.is_empty() && folders.insert(c.id.clone()),
                    "Invalid backup collection"
                );
                if let Some(t) = &target {
                    t.db.execute("INSERT INTO collections(id,name,icon,color,position,created_at,updated_at,updated_dev,device_only) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1)",
                        params![c.id,c.name,c.icon,c.color,c.position,c.created_at,crate::now_millis(),t.cfg.device_id])?;
                }
                report.collections += 1;
            }
            Record::Item {
                clip,
                hash,
                full_len,
            } => {
                let s = &clip.summary;
                ensure!(
                    !s.masked
                        && s.expires_at.is_none()
                        && s.kind != Kind::Sensitive
                        && s.files.is_empty()
                        && s.thumb_path.is_none()
                        && clip.image_path.is_none()
                        && full_len <= images.len()
                        && (s.kind == Kind::Image) != images.is_empty(),
                    "Invalid backup clip"
                );
                ensure!(
                    s.collection_id
                        .as_ref()
                        .is_none_or(|id| folders.contains(id)),
                    "Unknown backup collection"
                );
                if clip
                    .text
                    .iter()
                    .chain(&clip.html)
                    .any(|t| crate::classify_text(t).kind == Kind::Sensitive)
                {
                    report.skipped += 1;
                    continue;
                }
                if !seen.insert(hash) {
                    report.duplicates += 1;
                    continue;
                }
                if let Some(name) = &s.alias {
                    ensure!(
                        s.pinned
                            && !name.is_empty()
                            && name.chars().count() <= 80
                            && !name.chars().any(char::is_control)
                            && names.insert(name.to_lowercase()),
                        "Invalid or duplicate favorite name"
                    );
                }
                if let Some(t) = &target {
                    let id = Ulid::generate().to_string();
                    let write = |subdir: &str, bytes: &[u8]| -> Result<Option<String>> {
                        if bytes.is_empty() {
                            return Ok(None);
                        }
                        let relative = Path::new(subdir).join(format!("{id}.png"));
                        write_image(t.cfg.data_dir.join(&relative), bytes)?;
                        Ok(Some(
                            t.destination.join(relative).to_string_lossy().into_owned(),
                        ))
                    };
                    let (full, thumb) = images.split_at(full_len);
                    t.db.execute("INSERT INTO device_only(content_hash) VALUES(?1)", [hash])?;
                    t.db.execute("INSERT INTO clips(id,content_hash,kind,subkind,text,html,image_path,thumb_path,width,height,char_count,line_count,source_app,device_id,created_at,last_seen_at,copy_count,pinned,collection_id)
                      VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
                      params![id,hash,s.kind.as_str(),s.subkind,clip.text,clip.html,write(IMAGES_DIR,full)?,write(THUMBS_DIR,thumb)?,
                      s.width,s.height,s.char_count,s.line_count,s.source_app,t.cfg.device_id,s.created_at,s.last_seen_at,s.copy_count,s.pinned,s.collection_id])?;
                    if let Some(name) = &s.alias {
                        t.db.execute("INSERT INTO favorite_aliases(clip_pk,name,normalized) SELECT pk,?2,?3 FROM clips WHERE id=?1",
                            params![id,name,name.to_lowercase()])?;
                    }
                }
                report.clips += 1;
            }
            Record::End { skipped } => {
                ensure!(
                    images.is_empty() && src.read(&mut [0])? == 0,
                    "Unexpected data after backup"
                );
                report.skipped = report
                    .skipped
                    .checked_add(skipped)
                    .context("Invalid skipped count")?;
                return Ok(report);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CollectionFields, ListQuery, RawClip, RawContent};

    #[test]
    fn portable_roundtrip_is_offline_and_rejects_incomplete_or_damaged_archives() {
        let root = std::env::temp_dir().join(format!("ct-portable-{}", Ulid::generate()));
        let source = root.join("source");
        let stage = root.join("stage");
        let destination = root.join("new");
        let cfg = PipelineConfig::with_defaults(source.clone()).unwrap();
        dbkey::set_db_key(&source, [12; 32]);
        let p = Pipeline::open(cfg).unwrap();
        let ingest = |content| {
            p.ingest(RawClip {
                content,
                source_app: None,
                source_url: None,
                captured_at: 12345,
            })
            .unwrap()
        };
        ingest(RawContent::Text {
            text: "portable fixture".into(),
            html: Some("<b>portable fixture</b>".into()),
        });
        let id = p.store().list(&ListQuery::default()).unwrap()[0].id.clone();
        p.store().set_pinned(&id, true).unwrap();
        p.store().set_alias(&id, Some("greeting")).unwrap();
        let folder = p
            .create_collection(CollectionFields {
                name: "folder".into(),
                ..Default::default()
            })
            .unwrap();
        p.store().set_collection(&id, Some(&folder.id)).unwrap();
        ingest(RawContent::Image {
            width: 2,
            height: 2,
            rgba: vec![61; 16],
        });
        ingest(RawContent::Files(vec!["/not/part/of/archive".into()]));
        ingest(RawContent::Text {
            text: "sensitive fixture".into(),
            html: None,
        });
        p.store()
            .conn()
            .execute(
                "UPDATE clips SET masked=1 WHERE text='sensitive fixture'",
                [],
            )
            .unwrap();
        ingest(RawContent::Text {
            text: "deadline fixture".into(),
            html: None,
        });
        p.store()
            .conn()
            .execute(
                "UPDATE clips SET expires_at=1 WHERE text='deadline fixture'",
                [],
            )
            .unwrap();
        let mut archive = Vec::new();
        let pw = "test-only passphrase";
        let report = export(&p, &mut archive, pw).unwrap();
        assert_eq!(
            (report.clips, report.collections, report.skipped),
            (2, 1, 3)
        );
        assert!(!archive.windows(8).any(|w| w == b"portable"));
        assert_eq!(preview(archive.as_slice(), pw).unwrap(), report);
        assert!(preview(&archive[..archive.len() - 1], pw).is_err());
        *archive.last_mut().unwrap() ^= 1;
        assert!(preview(archive.as_slice(), pw).is_err());
        *archive.last_mut().unwrap() ^= 1;
        let cfg = PipelineConfig::with_defaults(stage.clone()).unwrap();
        dbkey::set_db_key(&stage, [13; 32]);
        assert_eq!(
            restore(archive.as_slice(), pw, &cfg, &destination).unwrap(),
            report
        );
        fs::rename(stage, &destination).unwrap();
        dbkey::set_db_key(&destination, [13; 32]);
        let restored = Store::open(&destination.join(DB_FILE)).unwrap();
        assert_eq!(restored.journal_head().unwrap(), 0);
        assert!(restored.live_sync_hashes(None).unwrap().is_empty());
        assert!(restored.collection_states().unwrap().is_empty());
        let summaries = restored.list(&ListQuery::default()).unwrap();
        assert_eq!(summaries.len(), 2);
        let entry = summaries.iter().find(|c| c.pinned).unwrap();
        assert_eq!(entry.alias.as_deref(), Some("greeting"));
        assert_eq!(entry.collection_id.as_deref(), Some(folder.id.as_str()));
        let body = restored.get(&entry.id).unwrap().unwrap();
        assert_eq!(body.text.as_deref(), Some("portable fixture"));
        assert_eq!(body.html.as_deref(), Some("<b>portable fixture</b>"));
        let img = summaries.iter().find(|c| c.kind == Kind::Image).unwrap();
        let image_path = restored.get(&img.id).unwrap().unwrap().image_path.unwrap();
        assert!(crate::imagefile::is_encrypted(
            &fs::read(&image_path).unwrap()
        ));
        assert!(read_image(image_path).unwrap().starts_with(b"\x89PNG"));
        assert!(
            restored
                .list(&ListQuery {
                    search: Some("sensitive".to_owned()),
                    ..Default::default()
                })
                .unwrap()
                .is_empty()
        );
        drop(restored);
        drop(p);
        fs::remove_dir_all(root).unwrap();
    }
}
