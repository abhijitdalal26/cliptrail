//! Optional passphrase lock for the local key store.
//!
//! The OS keychain (or the key file) protects keys from other users, but
//! anyone who can use this account — or who steals an unlocked machine —
//! can read them. With the lock on, every secret in the store is wrapped:
//!
//! - `lock-v1` entry: `PWL1 || salt(16) || nonce(24) || ct`, where `ct`
//!   is XChaCha20-Poly1305 under the KEK of `VERIFIER || store_key`.
//! - secret entries: `PWS1 || nonce(24) || ct(secret)`, sealed under the
//!   random `store_key` with the entry name as associated data, so a
//!   wrapped `db-key` can't be swapped for a wrapped `master-key`.
//!
//! KEK = Argon2id(passphrase, salt); the passphrase is never stored.
//! Changing the passphrase rewrites just the lock entry. Enabling or
//! disabling the lock also rewrites the secret entries. A successful
//! unlock finishes wrapping any entries left raw by an interrupted change.
//!
//! All secret traffic should go through [`ks_get`]/[`ks_set`] instead of
//! [`KeyStore::get`]/[`KeyStore::set`] so wrapping stays transparent.

use std::sync::Mutex;

use anyhow::{Result, anyhow, bail};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use zeroize::Zeroize;

use crate::crypto::{KEY_LEN, SecretKey, aad, random_bytes};
use crate::keystore::{DB_KEY, DEVICE_TOKEN, KeyStore, MASTER_KEY};

/// Keystore entry holding the lock parameters, verifier and store key.
pub const LOCK_ENTRY: &str = "lock-v1";

/// Every keystore entry that holds a secret worth wrapping.
const SECRET_NAMES: &[&str] = &[DB_KEY, MASTER_KEY, DEVICE_TOKEN, crate::relay::RELAY_KEY];

const LOCK_MAGIC: &[u8; 4] = b"PWL1";
const WRAP_MAGIC: &[u8; 4] = b"PWS1";
const NONCE_LEN: usize = 24;
const SALT_LEN: usize = 16;
const TAG_LEN: usize = 16;
/// Plaintext sealed inside the lock entry; proves the passphrase, then
/// the store key that wraps every secret.
const VERIFIER: &[u8] = b"cliptrail-lock-verifier-v1";

// Argon2id, one lane so it stays quick on phones. Above OWASP's minimum
// (19 MiB, 2 passes) without making every unlock feel slow.
const ARGON_M_KIB: u32 = 32_768;
const ARGON_T: u32 = 2;
const ARGON_P: u32 = 1;

/// A lock this process has unlocked: the passphrase KEK (for `change` /
/// `disable` bookkeeping) and the store key secrets are wrapped under.
struct Unlocked {
    kek: SecretKey,
    store_key: SecretKey,
}

/// Locks this process has unlocked, one per data dir / lock entry.
/// Each access authenticates the target lock entry against these sessions.
static UNLOCKED: Mutex<Vec<Unlocked>> = Mutex::new(Vec::new());

fn unlocked() -> std::sync::MutexGuard<'static, Vec<Unlocked>> {
    UNLOCKED.lock().unwrap_or_else(|e| e.into_inner())
}

fn register(kek: SecretKey, store_key: SecretKey) {
    let mut sessions = unlocked();
    if !sessions.iter().any(|u| u.kek == kek) {
        sessions.push(Unlocked { kek, store_key });
    }
}

fn deregister(kek: &SecretKey) {
    unlocked().retain(|u| u.kek != *kek);
}

fn session_key(entry: &[u8]) -> Result<SecretKey> {
    unlocked()
        .iter()
        .find_map(|u| open_lock_entry(&u.kek, entry).ok())
        .ok_or_else(|| anyhow!("the key store is locked; unlock it first"))
}

// A prior enable or disable may have stopped between individual writes.
// Finish wrapping before exposing the authenticated session to callers.
fn finish_wrapping(ks: &dyn KeyStore, store_key: &SecretKey) -> Result<()> {
    for name in SECRET_NAMES {
        let Some(value) = ks.get(name)? else { continue };
        if !is_wrapped(&value) {
            ks.set(name, &wrap_secret(store_key, name, &value)?)?;
        }
    }
    Ok(())
}

/// Lock state of a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockState {
    /// No passphrase lock: entries are stored raw.
    Off,
    /// Lock is on and this process hasn't unlocked it.
    Locked,
    /// Lock is on and a registered KEK opens the verifier.
    Unlocked,
}

fn derive_kek(passphrase: &str, salt: &[u8; SALT_LEN]) -> SecretKey {
    let params =
        Params::new(ARGON_M_KIB, ARGON_T, ARGON_P, Some(KEY_LEN)).expect("valid Argon2 params");
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut pw = passphrase.as_bytes().to_vec();
    let mut out = [0u8; KEY_LEN];
    argon
        .hash_password_into(&pw, salt, &mut out)
        .expect("Argon2id with valid params cannot fail");
    pw.zeroize();
    SecretKey::from_bytes(out)
}

fn cipher(key: &SecretKey) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(&Key::from(*key.as_bytes()))
}

fn seal(key: &SecretKey, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE_LEN] = random_bytes();
    let ct = cipher(key)
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| anyhow!("encrypt failed"))?;
    let mut out = Vec::with_capacity(4 + NONCE_LEN + ct.len());
    out.extend_from_slice(WRAP_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn open_with(key: &SecretKey, magic: &[u8], aad: &[u8], blob: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < magic.len() + NONCE_LEN + TAG_LEN || &blob[..magic.len()] != magic {
        bail!("not a wrapped secret");
    }
    let body = &blob[magic.len()..];
    let (nonce, ct) = body.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at NONCE_LEN");
    cipher(key)
        .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad })
        .map_err(|_| anyhow!("decryption failed (wrong passphrase or damaged data)"))
}

fn wrap_secret(store_key: &SecretKey, name: &str, value: &[u8]) -> Result<Vec<u8>> {
    seal(
        store_key,
        &aad(&[b"cliptrail-locked-secret-v1", name.as_bytes()]),
        value,
    )
}

fn open_secret(store_key: &SecretKey, name: &str, blob: &[u8]) -> Result<Vec<u8>> {
    open_with(
        store_key,
        WRAP_MAGIC,
        &aad(&[b"cliptrail-locked-secret-v1", name.as_bytes()]),
        blob,
    )
}

/// The raw lock entry, parsed into (salt, nonce, ct-with-tag).
fn parse_lock_entry(raw: &[u8]) -> Result<([u8; SALT_LEN], [u8; NONCE_LEN], &[u8])> {
    if raw.len() < LOCK_MAGIC.len() + SALT_LEN + NONCE_LEN + TAG_LEN
        || &raw[..LOCK_MAGIC.len()] != LOCK_MAGIC
    {
        bail!("the lock entry is corrupt");
    }
    let salt: [u8; SALT_LEN] = raw[LOCK_MAGIC.len()..LOCK_MAGIC.len() + SALT_LEN]
        .try_into()
        .expect("fixed-size slice");
    let nonce_start = LOCK_MAGIC.len() + SALT_LEN;
    let nonce: [u8; NONCE_LEN] = raw[nonce_start..nonce_start + NONCE_LEN]
        .try_into()
        .expect("fixed-size slice");
    let ct = &raw[nonce_start + NONCE_LEN..];
    Ok((salt, nonce, ct))
}

/// Open the lock entry under `kek`: checks the verifier and returns the
/// store key secrets are wrapped under.
fn open_lock_entry(kek: &SecretKey, raw: &[u8]) -> Result<SecretKey> {
    let (_salt, nonce, ct) = parse_lock_entry(raw)?;
    let mut pt = cipher(kek)
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: ct,
                aad: b"cliptrail-lock-verifier-v1",
            },
        )
        .map_err(|_| anyhow!("wrong passphrase"))?;
    if pt.len() != VERIFIER.len() + KEY_LEN || !pt.starts_with(VERIFIER) {
        bail!("the lock entry is corrupt");
    }
    let mut kb = [0u8; KEY_LEN];
    kb.copy_from_slice(&pt[VERIFIER.len()..]);
    let key = SecretKey::from_bytes(kb);
    kb.zeroize();
    pt.zeroize();
    Ok(key)
}

fn lock_entry_bytes(
    kek: &SecretKey,
    salt: &[u8; SALT_LEN],
    store_key: &SecretKey,
) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE_LEN] = random_bytes();
    let mut pt = Vec::with_capacity(VERIFIER.len() + KEY_LEN);
    pt.extend_from_slice(VERIFIER);
    pt.extend_from_slice(store_key.as_bytes());
    let ct = cipher(kek)
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &pt,
                aad: b"cliptrail-lock-verifier-v1",
            },
        )
        .map_err(|_| anyhow!("encrypt failed"))?;
    pt.zeroize();
    let mut out = Vec::with_capacity(LOCK_MAGIC.len() + SALT_LEN + NONCE_LEN + ct.len());
    out.extend_from_slice(LOCK_MAGIC);
    out.extend_from_slice(salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn is_wrapped(blob: &[u8]) -> bool {
    blob.starts_with(WRAP_MAGIC) && blob.len() >= WRAP_MAGIC.len() + NONCE_LEN + TAG_LEN
}

/// Derive the KEK for `passphrase` against the store's lock entry and
/// check the verifier. On success the session is registered process-wide.
fn unlock_inner(ks: &dyn KeyStore, passphrase: &str) -> Result<SecretKey> {
    let raw = ks
        .get(LOCK_ENTRY)?
        .ok_or_else(|| anyhow!("this key store has no passphrase lock"))?;
    let (salt, _, _) = parse_lock_entry(&raw)?;
    let kek = derive_kek(passphrase, &salt);
    let store_key = open_lock_entry(&kek, &raw)?;
    finish_wrapping(ks, &store_key)?;
    register(kek.clone(), store_key);
    Ok(kek)
}

/// Lock state of `ks`.
pub fn state(ks: &dyn KeyStore) -> Result<LockState> {
    let Some(raw) = ks.get(LOCK_ENTRY)? else {
        return Ok(LockState::Off);
    };
    let (_salt, _, _) = parse_lock_entry(&raw)?;
    let ok = unlocked()
        .iter()
        .any(|u| open_lock_entry(&u.kek, &raw).is_ok());
    Ok(if ok {
        LockState::Unlocked
    } else {
        LockState::Locked
    })
}

/// Turn the lock on: wrap every secret already in the store. The
/// passphrase is not stored; only its Argon2id-derived KEK is kept in
/// this process.
pub fn enable(ks: &dyn KeyStore, passphrase: &str) -> Result<()> {
    if passphrase.is_empty() {
        bail!("the passphrase can't be empty");
    }
    if ks.get(LOCK_ENTRY)?.is_some() {
        bail!("the passphrase lock is already on");
    }
    ks.check_lock_coverage(SECRET_NAMES)?;
    let salt: [u8; SALT_LEN] = random_bytes();
    let kek = derive_kek(passphrase, &salt);
    let store_key = SecretKey::generate();
    // Lock entry first: once it exists, ks_set wraps everything written.
    // A crash after this point still unlocks; raw secrets read through.
    ks.set(LOCK_ENTRY, &lock_entry_bytes(&kek, &salt, &store_key)?)?;
    finish_wrapping(ks, &store_key)?;
    register(kek, store_key);
    Ok(())
}

/// Unlock with the passphrase. Registers the session for this process.
pub fn unlock(ks: &dyn KeyStore, passphrase: &str) -> Result<()> {
    unlock_inner(ks, passphrase).map(|_| ())
}

/// Replace the passphrase (the salt rotates too). Secrets keep their
/// store key, so only the lock entry is rewritten.
pub fn change(ks: &dyn KeyStore, current: &str, new: &str) -> Result<()> {
    if new.is_empty() {
        bail!("the passphrase can't be empty");
    }
    let old_kek = unlock_inner(ks, current)?;
    let store_key = unlocked()
        .iter()
        .find(|u| u.kek == old_kek)
        .map(|u| u.store_key.clone())
        .ok_or_else(|| anyhow!("internal: unlock session missing"))?;
    let salt: [u8; SALT_LEN] = random_bytes();
    let new_kek = derive_kek(new, &salt);
    ks.set(LOCK_ENTRY, &lock_entry_bytes(&new_kek, &salt, &store_key)?)?;
    register(new_kek.clone(), store_key);
    deregister(&old_kek);
    Ok(())
}

/// Turn the lock off: secrets go back to raw storage.
pub fn disable(ks: &dyn KeyStore, passphrase: &str) -> Result<()> {
    let kek = unlock_inner(ks, passphrase)?;
    let mut secrets = Vec::new();
    for name in SECRET_NAMES {
        secrets.push((*name, ks_get(ks, name)?));
    }
    // Raw writes first (ks.set never wraps), then drop the lock entry.
    for (name, v) in secrets {
        if let Some(v) = v {
            ks.set(name, &v)?;
        }
    }
    ks.delete(LOCK_ENTRY)?;
    deregister(&kek);
    Ok(())
}

/// Read raw entries from an unprotected store or authenticate and unwrap
/// entries from the matching protected store.
pub fn ks_get(ks: &dyn KeyStore, name: &str) -> Result<Option<Vec<u8>>> {
    let Some(entry) = ks.get(LOCK_ENTRY)? else {
        return ks.get(name);
    };
    let key = session_key(&entry)?;
    ks.get(name)?
        .map(|raw| open_secret(&key, name, &raw))
        .transpose()
}

/// [`KeyStore::set`] that wraps secrets while the lock is on. Refuses to
/// write a raw secret into a locked store this process hasn't unlocked.
pub fn ks_set(ks: &dyn KeyStore, name: &str, value: &[u8]) -> Result<()> {
    if let Some(entry) = ks.get(LOCK_ENTRY)? {
        let store_key = session_key(&entry)?;
        return ks.set(name, &wrap_secret(&store_key, name, value)?);
    }
    ks.set(name, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::MemoryKeyStore;

    /// The unlock registry is process-global; run these tests one at a
    /// time so one test's session can't satisfy another's assertions.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn seeded() -> MemoryKeyStore {
        let ks = MemoryKeyStore::default();
        ks.set(DB_KEY, &[1u8; 32]).unwrap();
        ks.set(MASTER_KEY, &[2u8; 32]).unwrap();
        ks.set(DEVICE_TOKEN, &[3u8; 32]).unwrap();
        ks
    }

    fn raw(ks: &MemoryKeyStore, name: &str) -> Vec<u8> {
        ks.get(name).unwrap().expect("entry")
    }

    #[test]
    fn off_by_default_and_raw_passthrough() {
        let _g = SERIAL.lock().unwrap();
        let ks = seeded();
        assert_eq!(state(&ks).unwrap(), LockState::Off);
        assert_eq!(ks_get(&ks, DB_KEY).unwrap().unwrap(), vec![1u8; 32]);
        ks_set(&ks, MASTER_KEY, &[9u8; 32]).unwrap();
        assert_eq!(raw(&ks, MASTER_KEY), vec![9u8; 32]);
    }

    #[test]
    fn enable_wraps_and_unlock_reads_back() {
        let _g = SERIAL.lock().unwrap();
        let ks = seeded();
        enable(&ks, "correct horse").unwrap();
        assert_eq!(state(&ks).unwrap(), LockState::Unlocked);
        for name in [DB_KEY, MASTER_KEY, DEVICE_TOKEN] {
            assert!(is_wrapped(&raw(&ks, name)), "{name} should be wrapped");
        }
        assert_eq!(ks_get(&ks, DB_KEY).unwrap().unwrap(), vec![1u8; 32]);
        assert_eq!(ks_get(&ks, MASTER_KEY).unwrap().unwrap(), vec![2u8; 32]);

        // A fresh process view: no registered session -> locked, reads fail.
        unlocked().clear();
        assert_eq!(state(&ks).unwrap(), LockState::Locked);
        assert!(ks_get(&ks, DB_KEY).is_err());
        assert!(ks_set(&ks, DB_KEY, &[7u8; 32]).is_err());

        // Wrong passphrase fails; right one unlocks.
        assert!(unlock(&ks, "wrong").is_err());
        unlock(&ks, "correct horse").unwrap();
        assert_eq!(state(&ks).unwrap(), LockState::Unlocked);
        assert_eq!(ks_get(&ks, DEVICE_TOKEN).unwrap().unwrap(), vec![3u8; 32]);
        // New secrets are wrapped automatically.
        ks_set(&ks, "new-key", &[5u8; 32]).unwrap();
        assert!(is_wrapped(&raw(&ks, "new-key")));
        assert_eq!(ks_get(&ks, "new-key").unwrap().unwrap(), vec![5u8; 32]);
    }

    #[test]
    fn profiles_select_their_own_keys() {
        let _g = SERIAL.lock().unwrap();
        let a = seeded();
        let b = seeded();
        enable(&a, "first").unwrap();
        enable(&b, "second").unwrap();
        ks_set(&a, DB_KEY, &[8; 32]).unwrap();
        unlocked().clear();
        unlock(&a, "first").unwrap();
        assert_eq!(ks_get(&a, DB_KEY).unwrap().unwrap(), [8; 32]);
        assert!(ks_set(&b, DB_KEY, &[7; 32]).is_err());
    }

    #[test]
    fn unlock_finishes_partial_key_migration() {
        let _g = SERIAL.lock().unwrap();
        let ks = seeded();
        enable(&ks, "pass").unwrap();
        unlocked().clear();
        ks.set(DB_KEY, &[1; 32]).unwrap();
        assert!(ks_get(&ks, DB_KEY).is_err());
        unlock(&ks, "pass").unwrap();
        assert!(is_wrapped(&raw(&ks, DB_KEY)));
        assert_eq!(ks_get(&ks, DB_KEY).unwrap().unwrap(), [1; 32]);
    }

    #[test]
    fn change_and_disable() {
        let _g = SERIAL.lock().unwrap();
        let ks = seeded();
        enable(&ks, "old pass").unwrap();
        unlocked().clear();
        change(&ks, "old pass", "new pass").unwrap();
        // Secrets stay wrapped under the same store key; old passphrase
        // no longer opens the lock entry.
        assert!(is_wrapped(&raw(&ks, MASTER_KEY)));
        unlocked().clear();
        assert!(unlock(&ks, "old pass").is_err());
        unlock(&ks, "new pass").unwrap();
        assert_eq!(ks_get(&ks, MASTER_KEY).unwrap().unwrap(), vec![2u8; 32]);

        disable(&ks, "new pass").unwrap();
        assert_eq!(state(&ks).unwrap(), LockState::Off);
        assert_eq!(raw(&ks, MASTER_KEY), vec![2u8; 32]);
        assert_eq!(ks_get(&ks, DB_KEY).unwrap().unwrap(), vec![1u8; 32]);
        ks_set(&ks, DB_KEY, &[4u8; 32]).unwrap();
        assert_eq!(raw(&ks, DB_KEY), vec![4u8; 32]);
    }

    #[test]
    fn wrapped_secret_cannot_move_between_names() {
        let _g = SERIAL.lock().unwrap();
        let ks = seeded();
        enable(&ks, "pw").unwrap();
        let blob = raw(&ks, DB_KEY);
        // Swapping the wrapped db-key into master-key must not open.
        ks.set(MASTER_KEY, &blob).unwrap();
        assert!(ks_get(&ks, MASTER_KEY).is_err());
    }

    #[test]
    fn enable_twice_and_empty_pass_rejected() {
        let _g = SERIAL.lock().unwrap();
        let ks = seeded();
        enable(&ks, "pw").unwrap();
        assert!(enable(&ks, "pw2").is_err());
        assert!(enable(&ks, "").is_err());
        let empty = MemoryKeyStore::default();
        assert!(enable(&empty, "").is_err());
    }
}
