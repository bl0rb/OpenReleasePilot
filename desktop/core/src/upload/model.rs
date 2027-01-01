//! The stored settings of OpenFTPUpload: servers and the profiles that upload to them. Never holds
//! secrets; passwords and passphrases live in the keychain.

use crate::config::AuthKind;
use crate::upload::rules::{normalize_remote_dir, Exclusions, Protection};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub version: u32,
    pub servers: Vec<Server>,
    pub profiles: Vec<Profile>,
    pub no_update_check: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self { version: 1, servers: Vec::new(), profiles: Vec::new(), no_update_check: false }
    }
}

impl AppConfig {
    pub fn server(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: AuthKind,
    pub key_path: String,
    /// Trusted host key as `SHA256:<base64>`; empty until the user trusted the server once.
    pub host_key: String,
    /// Whether a password/passphrase is in the keychain, so showing the window never reads it.
    pub secret_saved: bool,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            auth: AuthKind::Password,
            key_path: String::new(),
            host_key: String::new(),
            secret_saved: false,
        }
    }
}

impl Server {
    /// Keychain account for the password or key passphrase.
    pub fn secret_account(&self) -> String {
        format!("sftp:{}@{}:{}", self.user.trim(), self.host.trim(), self.port)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Absolute or `~/…`; empty only right after taking over old settings.
    pub source_dir: String,
    pub server_id: String,
    /// Normalized, see `rules::normalize_remote_dir`.
    pub remote_dir: String,
    pub exclude: Vec<String>,
    /// Paths below the target folder that are never overwritten or deleted.
    pub protect: Vec<String>,
    pub delete_removed: bool,
    /// Empty, or the `http(s)://` address the target folder is served at.
    pub public_url: String,
}

/// Where a profile uploads to; the upload manifest belongs to exactly one target.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub remote_dir: String,
}

pub fn target(server: &Server, profile: &Profile) -> Target {
    Target {
        host: server.host.trim().to_owned(),
        port: server.port,
        user: server.user.trim().to_owned(),
        remote_dir: normalize_remote_dir(&profile.remote_dir).unwrap_or_else(|_| profile.remote_dir.trim().to_owned()),
    }
}

/// `{prefix}-{time}-{counter}`, lower case, usable as a file name.
pub fn new_id(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("{prefix}-{:x}-{}", super::nanos(), NEXT.fetch_add(1, Ordering::SeqCst))
}

pub const DEFAULT_EXCLUDE: &[&str] = &[".DS_Store", "._*", "Thumbs.db", ".git/", ".svn/", "node_modules/", ".env", ".env.*"];

/// Checks a server against the other ones (`all` may contain the server itself).
pub fn validate_server(s: &Server, all: &[Server]) -> Result<()> {
    if s.name.trim().is_empty() {
        bail!("Name des Servers fehlt");
    }
    let host = s.host.trim();
    if host.is_empty() {
        bail!("Serveradresse fehlt");
    }
    if host.contains('/') || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("Serveradresse ohne Leerzeichen und ohne „/“ eingeben, z. B. example.com");
    }
    if s.port == 0 {
        bail!("Port muss größer als 0 sein");
    }
    if s.user.trim().is_empty() {
        bail!("Benutzer fehlt");
    }
    if s.auth == AuthKind::Key && s.key_path.trim().is_empty() {
        bail!("Schlüsseldatei fehlt");
    }
    // Two servers with the same account would share one keychain entry.
    let same = |o: &Server| o.host.trim().eq_ignore_ascii_case(host) && o.port == s.port && o.user.trim() == s.user.trim();
    if let Some(other) = all.iter().find(|o| o.id != s.id && same(o)) {
        bail!("Diesen Server gibt es schon als „{}“", other.name);
    }
    Ok(())
}

pub fn validate_profile(p: &Profile, c: &AppConfig) -> Result<()> {
    let name = p.name.trim();
    if name.is_empty() {
        bail!("Name des Profils fehlt");
    }
    let others = || c.profiles.iter().filter(|o| o.id != p.id);
    if others().any(|o| o.name.trim().to_lowercase() == name.to_lowercase()) {
        bail!("Ein Profil „{name}“ gibt es schon");
    }
    let Some(server) = c.server(&p.server_id) else { bail!("Bitte einen Server wählen") };
    normalize_remote_dir(&p.remote_dir)?;
    if p.source_dir.trim().is_empty() {
        bail!("Quellordner fehlt");
    }
    Exclusions::new(&p.exclude)?;
    Protection::new(&p.protect)?.check_relative_to(&normalize_remote_dir(&p.remote_dir)?)?;
    let url = p.public_url.trim();
    if !(url.is_empty() || url.starts_with("http://") || url.starts_with("https://")) {
        bail!("Die öffentliche URL muss mit http:// oder https:// beginnen");
    }
    let own = target(server, p);
    if let Some(other) = others().find(|o| c.server(&o.server_id).is_some_and(|s| target(s, o) == own)) {
        bail!("Das Profil „{}“ lädt schon in diesen Ordner", other.name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str, host: &str, user: &str) -> Server {
        Server { id: id.into(), name: id.into(), host: host.into(), user: user.into(), ..Server::default() }
    }

    #[test]
    fn two_servers_never_share_an_account() {
        let all = [server("a", "Example.com", "web")];
        assert!(validate_server(&server("b", "example.com ", "web"), &all).is_err());
        assert!(validate_server(&server("b", "example.com", "other"), &all).is_ok());
        assert!(validate_server(&all[0], &all).is_ok(), "itself");
        assert!(validate_server(&server("b", "a b", "web"), &all).is_err());
        assert!(validate_server(&server("b", "sftp://x", "web"), &all).is_err());
        assert!(validate_server(&Server { port: 0, ..server("b", "x", "web") }, &all).is_err());
        assert!(validate_server(&Server { auth: AuthKind::Key, ..server("b", "x", "web") }, &all).is_err());
        assert_eq!(server("b", " h ", " u ").secret_account(), "sftp:u@h:22");
    }

    #[test]
    fn profiles_are_unique_by_name_and_target() {
        let first = Profile { id: "p1".into(), name: "Site".into(), source_dir: "~/site".into(), server_id: "s".into(), remote_dir: "www".into(), ..Profile::default() };
        let config = AppConfig { servers: vec![server("s", "h", "u")], profiles: vec![first.clone()], ..AppConfig::default() };
        let second = Profile { id: "p2".into(), name: "Other".into(), remote_dir: "blog".into(), ..first.clone() };
        assert!(validate_profile(&second, &config).is_ok());
        assert!(validate_profile(&first, &config).is_ok(), "itself");
        assert!(validate_profile(&Profile { remote_dir: "./www/".into(), ..second.clone() }, &config).unwrap_err().to_string().contains("Site"));
        assert!(validate_profile(&Profile { name: "site".into(), ..second.clone() }, &config).is_err());
        assert!(validate_profile(&Profile { server_id: "x".into(), ..second.clone() }, &config).is_err());
        assert!(validate_profile(&Profile { source_dir: " ".into(), ..second.clone() }, &config).is_err());
        assert!(validate_profile(&Profile { public_url: "ftp://x".into(), ..second.clone() }, &config).is_err());
        assert!(validate_profile(&Profile { protect: vec!["../x".into()], ..second }, &config).is_err());
    }

    #[test]
    fn ids_are_unique_file_names() {
        let (a, b) = (new_id("profile"), new_id("profile"));
        assert_ne!(a, b);
        assert!(a.len() <= 64 && a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{a}");
    }
}
