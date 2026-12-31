//! Files the user imported to the phone from a copied-files clip.
//!
//! A copied file only syncs as a path; the phone fetches the file when the
//! user taps Import. This remembers which (clip, file) pairs were imported and
//! where they ended up (an Android content URI), so the clip can show Open and
//! Share instead of Import. It holds no file contents and no clip text.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "imported-files.json";
/// Oldest entries are dropped past this many.
const KEEP: usize = 20;
static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedFile {
    /// The private copy in the app's folder (Open, Share and Copy use it).
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    /// Set once the user saved it to Downloads/ClipTrail (a content URI).
    #[serde(default)]
    pub uri: Option<String>,
    pub mime: String,
    pub size: u64,
    pub at: i64,
}

/// A small JSON index in the data dir, keyed by `<clip id>:<file index>`.
pub struct ImportedFiles {
    path: PathBuf,
}

fn key(clip_id: &str, index: usize) -> String {
    format!("{clip_id}:{index}")
}

impl ImportedFiles {
    pub fn open(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(FILE_NAME),
        }
    }

    fn root(&self) -> &Path {
        self.path.parent().expect("index has a parent")
    }

    fn load(&self) -> Result<BTreeMap<String, ImportedFile>> {
        let sealed = self.root().join("private-index/imports");
        let data = if sealed.try_exists()? {
            crate::read_image(sealed)?
        } else if self.path.try_exists()? {
            std::fs::read(&self.path)?
        } else {
            return Ok(BTreeMap::new());
        };
        serde_json::from_slice(&data).context("invalid private import index")
    }

    fn save(&self, map: &BTreeMap<String, ImportedFile>) -> Result<()> {
        anyhow::ensure!(crate::dbkey::has_db_key(self.root()), "import store locked");
        let dir = self.root().join("private-index");
        std::fs::create_dir_all(&dir)?;
        crate::write_image(dir.join("imports"), &serde_json::to_vec(map)?)
    }

    pub fn get(&self, clip_id: &str, index: usize) -> Option<ImportedFile> {
        self.load().ok()?.remove(&key(clip_id, index))
    }

    fn commit(&self, mut map: BTreeMap<String, ImportedFile>) -> Result<()> {
        let mut by_age: Vec<_> = map.iter().map(|(k, v)| (v.at, k.clone())).collect();
        by_age.sort();
        for (_, k) in by_age.into_iter().take(map.len().saturating_sub(KEEP)) {
            map.remove(&k);
        }
        self.save(&map)?;
        let dir = self.root().join("private-imports");
        if dir.try_exists()? {
            for item in std::fs::read_dir(dir)? {
                let path = item?.path();
                if path.is_file() && !map.values().any(|v| Path::new(&v.path) == path) {
                    std::fs::remove_file(path)?;
                }
            }
        }
        Ok(())
    }

    pub fn put(&self, clip_id: &str, index: usize, file: ImportedFile) -> Result<()> {
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.load()?;
        map.insert(key(clip_id, index), file);
        self.commit(map)
    }

    pub fn store_file(
        &self,
        clip_id: &str,
        index: usize,
        name: &str,
        bytes: &[u8],
    ) -> Result<ImportedFile> {
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.load()?;
        let file = ImportedFile {
            path: write_private(self.root(), "private-imports", bytes)?,
            name: safe_file_name(name),
            uri: None,
            mime: mime_for(name).into(),
            size: bytes.len() as u64,
            at: crate::now_millis(),
        };
        map.insert(key(clip_id, index), file.clone());
        self.commit(map)?;
        Ok(file)
    }

    pub fn forget(&self, clip_id: &str, index: usize) -> Result<()> {
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.load()?;
        map.remove(&key(clip_id, index));
        self.commit(map)
    }

    /// Publish all converted paths together before retiring the old index.
    /// If conversion fails the next launch can retry from the original bytes.
    pub fn reconcile(&self, mut visible: impl FnMut(&str) -> Result<bool>) -> Result<()> {
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let root = self.root();
        let legacy = root.join("imported");
        let mut map = self.load()?;
        for k in map.keys().cloned().collect::<Vec<_>>() {
            let Some((id, _)) = k.rsplit_once(':') else {
                anyhow::bail!("invalid import id")
            };
            let f = map.get_mut(&k).unwrap();
            let path = Path::new(&f.path);
            if !visible(id)? || !path.try_exists()? || f.path.is_empty() {
                map.remove(&k);
                continue;
            }
            if path.parent() != Some(root.join("private-imports").as_path()) {
                anyhow::ensure!(
                    path.canonicalize()?.starts_with(legacy.canonicalize()?),
                    "invalid legacy import"
                );
                f.name = safe_file_name(&f.path);
                f.path = write_private(root, "private-imports", &std::fs::read(path)?)?;
            }
        }
        self.commit(map)?;
        if self.path.try_exists()? {
            std::fs::remove_file(&self.path)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        if tmp.try_exists()? {
            std::fs::remove_file(tmp)?;
        }
        if legacy.try_exists()? {
            std::fs::remove_dir_all(legacy)?;
        }
        Ok(())
    }
}

fn write_private(root: &Path, folder: &str, bytes: &[u8]) -> Result<String> {
    anyhow::ensure!(crate::dbkey::has_db_key(root), "import store locked");
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(ulid::Ulid::generate().to_string());
    crate::write_image(&path, bytes)?;
    Ok(path.to_string_lossy().into_owned())
}

pub fn handoff(root: &Path, bytes: &[u8]) -> Result<String> {
    write_private(root, "clipboard-out", bytes)
}

/// Content type for a file name, by extension; unknown types are binary.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "mp4" | "m4v" => "video/mp4",
        "mp3" => "audio/mpeg",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// The file name to save an imported file under: the last component of a
/// Windows or Unix path, with characters Android and Windows both reject
/// removed, never empty, never a dot-name.
pub fn safe_file_name(path: &str) -> String {
    let base = path.rsplit(['\\', '/']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim().to_owned();
    if cleaned.is_empty() {
        "file".into()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_last_path_component() {
        assert_eq!(
            safe_file_name(r"C:\Users\me\Docs\Report 2026.pdf"),
            "Report 2026.pdf"
        );
        assert_eq!(safe_file_name("/home/me/a.txt"), "a.txt");
        assert_eq!(safe_file_name(r"C:\x\..\..\evil.pdf"), "evil.pdf");
        assert_eq!(safe_file_name(r"C:\x\a:b*c?.pdf"), "abc.pdf");
        assert_eq!(safe_file_name(r"C:\dir\"), "file");
        assert_eq!(safe_file_name(".."), "file");
        assert_eq!(safe_file_name(""), "file");
    }

    #[test]
    fn content_types_by_extension() {
        assert_eq!(mime_for("Report.PDF"), "application/pdf");
        assert_eq!(mime_for("a.b.png"), "image/png");
        assert_eq!(mime_for("noext"), "application/octet-stream");
    }

    #[test]
    fn old_index_entries_still_load() {
        let dir = std::env::temp_dir().join(format!("cliptrail-imp-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(FILE_NAME),
            br#"{"c1:0":{"uri":"content://x/1","mime":"application/pdf","size":5,"at":1}}"#,
        )
        .unwrap();
        let f = ImportedFiles::open(&dir).get("c1", 0).unwrap();
        assert_eq!(f.path, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn index_remembers_and_forgets() {
        let dir = std::env::temp_dir().join(format!("cliptrail-imp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::dbkey::set_db_key(&dir, [37; 32]);
        let idx = ImportedFiles::open(&dir);
        assert!(idx.get("c1", 0).is_none());
        let f = ImportedFile {
            name: String::new(),
            path: "/data/imported/c1-0/a.pdf".into(),
            uri: Some("content://media/external/downloads/42".into()),
            mime: "application/pdf".into(),
            size: 1234,
            at: 7,
        };
        idx.put("c1", 0, f.clone()).unwrap();
        idx.put("c1", 1, ImportedFile { at: 8, ..f.clone() })
            .unwrap();
        assert_eq!(idx.get("c1", 0), Some(f));
        // A new handle reads what the old one wrote.
        assert!(ImportedFiles::open(&dir).get("c1", 1).is_some());
        idx.forget("c1", 0).unwrap();
        assert!(idx.get("c1", 0).is_none());
        assert!(idx.get("c1", 1).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_imports_and_deletes_only_private_copies() {
        let dir = std::env::temp_dir().join(ulid::Ulid::generate().to_string());
        let old = dir.join("imported/c-0/report.txt");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, b"fixture").unwrap();
        std::fs::write(dir.join("export.txt"), b"export").unwrap();
        std::fs::write(
            dir.join(FILE_NAME),
            serde_json::to_vec(
                &serde_json::json!({"c:0":{"path":old,"mime":"text/plain","at":1,"size":7}}),
            )
            .unwrap(),
        )
        .unwrap();
        let idx = ImportedFiles::open(&dir);
        assert!(idx.reconcile(|_| Ok(true)).is_err());
        assert!(old.exists());
        crate::dbkey::set_db_key(&dir, [11; 32]);
        idx.reconcile(|_| Ok(true)).unwrap();
        let f = idx.get("c", 0).unwrap();
        assert_eq!(f.name, "report.txt");
        assert!(crate::imagefile::is_encrypted(
            &std::fs::read(&f.path).unwrap()
        ));
        assert!(crate::imagefile::is_encrypted(
            &std::fs::read(dir.join("private-index/imports")).unwrap()
        ));
        assert_eq!(crate::read_image(&f.path).unwrap(), b"fixture");
        assert!(!old.exists());
        idx.reconcile(|_| Ok(false)).unwrap();
        assert!(!Path::new(&f.path).exists());
        assert!(dir.join("export.txt").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn index_is_capped() {
        let dir = std::env::temp_dir().join(format!("cliptrail-imp-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::dbkey::set_db_key(&dir, [37; 32]);
        let idx = ImportedFiles::open(&dir);
        for i in 0..(KEEP as i64 + 5) {
            let f = ImportedFile {
                name: String::new(),
                path: format!("p{i}"),
                uri: None,
                mime: "x/y".into(),
                size: 1,
                at: i,
            };
            idx.put(&format!("c{i}"), 0, f).unwrap();
        }
        assert!(idx.get("c0", 0).is_none());
        assert!(idx.get(&format!("c{}", KEEP + 4), 0).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
