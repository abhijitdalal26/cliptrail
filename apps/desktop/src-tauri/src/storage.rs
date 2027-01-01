//! Count app-owned files once, regardless of the number of history and
//! Trash references. Never follow links or open user-selected file paths.
use crate::state::AppState;
use std::{
    fs, io,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};
use tauri::{AppHandle, Manager};

static LAST: AtomicU64 = AtomicU64::new(0);

fn bytes(path: &Path, folder: bool) -> io::Result<u64> {
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    if meta.is_symlink() {
        return Ok(0);
    }
    if !folder {
        return Ok(if meta.is_file() { meta.len() } else { 0 });
    }
    let mut sum = 0u64;
    for entry in fs::read_dir(path)? {
        sum = sum.saturating_add(bytes(&entry?.path(), false)?);
    }
    Ok(sum)
}

fn measure(root: &Path) -> io::Result<[u64; 3]> {
    let mut db = 0u64;
    for suffix in ["", "-wal", "-shm"] {
        db = db.saturating_add(bytes(&root.join(format!("clips.db{suffix}")), false)?);
    }
    Ok([
        db,
        bytes(&root.join("images"), true)?,
        bytes(&root.join("thumbs"), true)?,
    ])
}

pub fn refresh(app: &AppHandle) -> Result<[u64; 3], String> {
    let result = measure(&app.state::<AppState>().data_dir)
        .map_err(|_| "Storage estimate unavailable".to_string())?;
    LAST.store(result.iter().sum(), Ordering::Relaxed);
    Ok(result)
}

pub fn at_limit(mb: u32) -> bool {
    mb != 0 && LAST.load(Ordering::Relaxed) >= u64::from(mb) * 1024 * 1024
}

#[tauri::command]
pub async fn storage_usage(app: AppHandle) -> Result<[u64; 5], String> {
    let pipeline = crate::commands::pipeline(&app)?;
    crate::commands::blocking(move || {
        let [db, images, thumbs] = refresh(&app)?;
        let state = app.state::<AppState>();
        let root = &state.data_dir;
        let refs = pipeline
            .store()
            .media_references()
            .map_err(|_| "Storage estimate unavailable")?;
        let [protected, trash] =
            breakdown(root, &refs).map_err(|_| "Storage estimate unavailable")?;
        Ok([db, images, thumbs, protected, trash])
    })
    .await
}

use clipd_core::store::MediaUse;
use std::{collections::HashMap, path::PathBuf};

fn breakdown(root: &Path, refs: &HashMap<PathBuf, MediaUse>) -> io::Result<[u64; 2]> {
    let mut counts = [0u64; 2];
    for subdir in ["images", "thumbs"] {
        let dir = root.join(subdir);
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
            _ => {}
        }
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let index = match refs.get(&path) {
                Some(MediaUse::Protected) => 0,
                Some(MediaUse::Trash) => 1,
                _ => continue,
            };
            counts[index] = counts[index].saturating_add(bytes(&path, false)?);
        }
    }
    Ok(counts)
}

#[test]
fn count_owned_files_only() {
    let root = std::env::temp_dir().join(format!("cliptrail-size-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("images")).unwrap();
    for file in ["clips.db", "clips.db-wal", "images/a", "export"] {
        fs::write(root.join(file), [0; 10]).unwrap();
    }
    assert_eq!(measure(&root).unwrap(), [20, 10, 0]);
    let mut refs = HashMap::from([
        (root.join("images/a"), MediaUse::Protected),
        (root.join("export"), MediaUse::Trash),
    ]);
    assert_eq!(breakdown(&root, &refs).unwrap(), [10, 0]);
    refs.insert(root.join("images/a"), MediaUse::Trash);
    assert_eq!(breakdown(&root, &refs).unwrap(), [0, 10]);
    fs::remove_dir_all(root).unwrap();
}
