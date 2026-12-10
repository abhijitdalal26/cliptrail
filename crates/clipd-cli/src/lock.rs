//! `clipd lock`: optional passphrase protection for the local key store.
//! The passphrase itself is never stored — only an Argon2id-derived key
//! that wraps the secrets in the OS keychain / key file.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use clipd_sync::KeyStore;
use clipd_sync::lock::{self, LockState};

#[derive(Subcommand)]
pub enum LockCommand {
    /// Show whether the passphrase lock is on.
    Status,
    /// Turn the lock on: asks for a new passphrase twice.
    Enable,
    /// Change the passphrase (asks for the current one, then the new one twice).
    Change,
    /// Turn the lock off (asks for the passphrase).
    Disable,
}

/// `CLIPTRAIL_PASSPHRASE` wins; otherwise ask on the terminal without echo.
fn passphrase(prompt: &str) -> Result<String> {
    if let Ok(p) = std::env::var("CLIPTRAIL_PASSPHRASE") {
        return Ok(p);
    }
    rpassword::prompt_password(prompt)
        .context("no terminal to ask for the passphrase; set CLIPTRAIL_PASSPHRASE")
}

fn passphrase_twice(prompt: &str) -> Result<String> {
    let p = passphrase(prompt)?;
    let p2 = passphrase("Repeat the passphrase: ")?;
    if p != p2 {
        bail!("the passphrases don't match");
    }
    if p.is_empty() {
        bail!("the passphrase can't be empty");
    }
    Ok(p)
}

pub fn run(ks: &dyn KeyStore, cmd: &LockCommand) -> Result<()> {
    match cmd {
        LockCommand::Status => {
            let s = match lock::state(ks)? {
                LockState::Off => "off",
                LockState::Locked => "locked (passphrase required)",
                LockState::Unlocked => "on (unlocked)",
            };
            println!("passphrase lock: {s}");
            println!("keys in:        {}", ks.describe());
        }
        LockCommand::Enable => {
            let p = passphrase_twice("New ClipTrail passphrase: ")?;
            lock::enable(ks, &p)?;
            println!("passphrase lock on; your keys are wrapped. You'll need it on every start.");
        }
        LockCommand::Change => {
            let cur = passphrase("Current passphrase: ")?;
            let new = passphrase_twice("New passphrase: ")?;
            lock::change(ks, &cur, &new)?;
            println!("passphrase changed");
        }
        LockCommand::Disable => {
            let p = passphrase("Passphrase: ")?;
            lock::disable(ks, &p)?;
            println!("passphrase lock off; keys are stored as before");
        }
    }
    Ok(())
}

/// If the store is locked, get the passphrase (env or prompt) and unlock.
/// Called once at startup before `unlock_data_dir`.
pub fn ensure_unlocked(ks: &dyn KeyStore) -> Result<()> {
    if lock::state(ks)? != LockState::Locked {
        return Ok(());
    }
    let p = passphrase("ClipTrail passphrase: ")?;
    lock::unlock(ks, &p).context("could not unlock the key store")
}
