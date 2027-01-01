//! Offline archive commands. Restore never opens the user's active profile.
use anyhow::{Context, Result, ensure};
use clipd_core::{
    Pipeline, PipelineConfig,
    backup::{self, Report},
};
use std::{
    fs::{self, File},
    io::{Seek, SeekFrom},
    path::Path,
};
use zeroize::Zeroizing;

fn password(confirm: bool) -> Result<Zeroizing<String>> {
    if let Ok(secret) = std::env::var("CLIPTRAIL_BACKUP_PASSPHRASE") {
        return Ok(Zeroizing::new(secret));
    }
    let secret = Zeroizing::new(rpassword::prompt_password("Backup passphrase: ")?);
    if confirm {
        let second = Zeroizing::new(rpassword::prompt_password("Repeat backup passphrase: ")?);
        ensure!(second == secret, "Backup passphrases differ");
    }
    Ok(secret)
}

fn show(r: &Report) {
    println!(
        "{} clips, {} collections, {} skipped, {} duplicates",
        r.clips, r.collections, r.skipped, r.duplicates
    );
}

pub fn export(p: &Pipeline, out: &Path) -> Result<()> {
    let secret = password(true)?;
    let mut file = File::create_new(out).context("Choose a new file for the archive")?;
    let result = backup::export(p, &mut file, &secret).and_then(|report| {
        file.sync_all()?;
        Ok(report)
    });
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(out);
    }
    show(&result?);
    Ok(())
}

pub fn restore(archive: &Path, into: Option<&Path>) -> Result<()> {
    let mut input = File::open(archive)?;
    let secret = password(false)?;
    let report = backup::preview(&mut input, &secret)?;
    show(&report);
    let Some(into) = into else {
        println!("Verified. To restore offline, specify --into with a new directory.");
        return Ok(());
    };
    input.seek(SeekFrom::Start(0))?;
    let destination = std::path::absolute(into)?;
    ensure!(
        !destination.try_exists()?,
        "Restore requires a new directory"
    );
    let parent = destination.parent().context("Missing parent directory")?;
    let stage = parent.join(format!(
        ".cliptrail-restore-{}-{}",
        std::process::id(),
        clipd_core::now_millis()
    ));
    fs::create_dir(&stage)?;
    let result = (|| -> Result<()> {
        let cfg = PipelineConfig::with_defaults(stage.clone())?;
        let ks = clipd_sync::default_keystore(&stage, &cfg.device_id);
        clipd_sync::unlock_data_dir(&stage, ks.as_ref())?;
        let result = backup::restore(&mut input, &secret, &cfg, &destination)?;
        ensure!(result == report, "Archive changed during restore");
        // Reuse the default exclusion list. Do not import pairing state,
        // login preferences or opt-ins from the original machine.
        let settings = serde_json::json!({"sync_enabled":false,"device_only":true,"excluded_apps":cfg.excluded_apps});
        fs::write(stage.join("settings.json"), serde_json::to_vec(&settings)?)?;
        ensure!(
            !destination.try_exists()?,
            "Restore destination already exists"
        );
        fs::rename(&stage, &destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result?;
    println!("Restored a separate profile with sync disabled.");
    Ok(())
}
