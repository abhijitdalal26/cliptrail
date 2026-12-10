//! A private, receive-only space per Android phone. Only an explicit send
//! appends to the space log. Its databases are separate from desktop history.
use crate::{
    DB_KEY, FileKeyStore, HubConfig, HubHandle, KeyStore, MemoryKeyStore, OfferView,
    crypto::SecretKey, engine::open_db, keystore::MASTER_KEY,
};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn directory(root: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        id.strip_prefix("manual-")
            .and_then(|s| s.parse::<ulid::Ulid>().ok())
            .is_some(),
        "invalid phone pairing"
    );
    Ok(root.join("manual").join(id))
}

fn keys(root: &Path, ks: &dyn KeyStore, id: &str) -> Result<(Arc<MemoryKeyStore>, SecretKey)> {
    let dir = directory(root, id)?;
    crate::unlock_data_dir(root, ks)?;
    let raw = match crate::lock::ks_get(ks, DB_KEY)? {
        Some(raw) => raw,
        None => crate::lock::ks_get(&FileKeyStore::new(root), DB_KEY)?
            .context("local encryption key unavailable")?,
    };
    let private = SecretKey::from_slice(&raw)?.derive(&format!("cliptrail-manual-v1/{id}"));
    let master = private.derive("sync");
    let db = private.derive("database");
    let isolated = Arc::new(MemoryKeyStore::default());
    isolated.set(MASTER_KEY, master.as_bytes())?;
    clipd_core::dbkey::set_db_key(&dir, *db.as_bytes());
    Ok((isolated, master))
}

pub async fn create(root: &Path, ks: Arc<dyn KeyStore>) -> Result<(HubHandle, OfferView)> {
    let id = format!("manual-{}", ulid::Ulid::generate());
    let dir = directory(root, &id)?;
    std::fs::create_dir_all(root.join("manual"))?;
    std::fs::create_dir(&dir)?;
    let (isolated, master) = keys(root, ks.as_ref(), &id)?;
    crate::init_hub_with(
        &dir,
        isolated.as_ref(),
        &crate::default_device_name(),
        Some((&id, master)),
    )?;
    let mut config = HubConfig::new(dir, isolated);
    config.port = 0;
    let handle = crate::hub::start(config).await?;
    let offer = handle.create_offer();
    Ok((handle, offer))
}

pub fn list(root: &Path, ks: &dyn KeyStore) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(root.join("manual")) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut ids = vec![];
    for entry in entries {
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type()?.is_dir() || directory(root, &id).is_err() {
            continue;
        }
        keys(root, ks, &id)?;
        let db = open_db(&entry.path())?;
        if db
            .devices()?
            .iter()
            .any(|d| !d.is_self && d.revoked_at.is_none())
        {
            ids.push(id);
        }
    }
    ids.sort();
    Ok(ids)
}

pub async fn start(root: &Path, ks: Arc<dyn KeyStore>, id: &str) -> Result<HubHandle> {
    let dir = directory(root, id)?;
    ensure!(dir.is_dir(), "phone pairing missing");
    let (isolated, _) = keys(root, ks.as_ref(), id)?;
    let db = open_db(&dir)?;
    ensure!(
        db.space()?.is_some_and(|s| s.space_id == id),
        "phone pairing missing"
    );
    let port = db.get("port")?.context("phone port missing")?.parse()?;
    let mut config = HubConfig::new(dir, isolated);
    config.port = port;
    crate::hub::start(config).await
}
