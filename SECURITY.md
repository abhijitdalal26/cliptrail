# Security Model

A clipboard manager sits in the most sensitive data path on your machine. This is what ClipTrail promises, in plain terms.

## What the relay can see

The sync relay stores and forwards **ciphertext only**. It can observe metadata — timestamps, device IDs, approximate payload sizes — but never clip contents. Paired devices share the space key. The relay does not receive it.

## What the client does with sensitive clips

- Honors OS "concealed/transient" clipboard flags.
- Auto-detects OTPs, API keys, tokens, private-key headers, and card numbers by shape → skipped or auto-expiring by default.
- Ships a preset exclusion list for password managers (1Password, Bitwarden, KeePassXC, …) plus a per-app blocklist you control.
- Sync events are encrypted end to end. A hub that is also a paired client can decrypt its own synchronized history.
- The clients encrypt the history database, search index and sync database with a per-device key. Image files and thumbnails use a key derived from it. Migration of older plaintext databases retries on a later open if the file is busy. Older images migrate in the background. Full-disk encryption also protects old disk blocks and backups need their own protection.

## Scope

Known platform limits (Android 10+ background reads, iOS sandboxing) shape what capture paths exist; see the [Android setup guide](site/docs/android.html). Bugs that break the trust model above — plaintext reaching the relay, secrets written to logs, key material leaving the device — are treated as **critical**.

## Reporting a vulnerability

Please **do not** open a public issue for security reports. Email the maintainer or use GitHub's private vulnerability reporting. We aim to acknowledge within 72 hours.

- Paste-type disclosure (someone else's history) → critical
- Relay reading clip contents → critical
- Local DB plaintext exposure → high
