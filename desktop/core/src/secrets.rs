//! SFTP passwords (or key passphrases) in the system keychain, never in a file.

use crate::paths::{app_name, APP_NAME, LEGACY_APP_NAME, LEGACY_SITE_APP_NAME};
use anyhow::{Context, Result};

fn entry(account: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(app_name(), account).context("Schlüsselbund nicht verfügbar")
}

/// Where the password was kept before: by OpenSitePilot, by OpenReleasePilot (before that took the
/// website over) and by the app under its old name.
fn earlier(account: &str) -> impl Iterator<Item = keyring::Entry> + '_ {
    // Newest first: an older entry may hold a password that was replaced since.
    [LEGACY_SITE_APP_NAME, APP_NAME, LEGACY_APP_NAME]
        .into_iter()
        .filter(|name| *name != app_name())
        .filter_map(|name| keyring::Entry::new(name, account).ok())
}

pub fn load(account: &str) -> Option<String> {
    if let Ok(secret) = entry(account).ok()?.get_password() {
        return Some(secret);
    }
    // Saved under another app name: move it over once.
    let (old, secret) = earlier(account).find_map(|old| old.get_password().ok().map(|secret| (old, secret)))?;
    if store(account, &secret).is_ok() {
        let _ = old.delete_credential();
    }
    Some(secret)
}

pub fn store(account: &str, secret: &str) -> Result<()> {
    entry(account)?.set_password(secret).context("Passwort konnte nicht im Schlüsselbund gespeichert werden")
}

pub fn remove(account: &str) -> Result<()> {
    // Otherwise `load` would bring a not yet moved entry back.
    for old in earlier(account) {
        let _ = old.delete_credential();
    }
    match entry(account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e).context("Passwort konnte nicht entfernt werden"),
    }
}
