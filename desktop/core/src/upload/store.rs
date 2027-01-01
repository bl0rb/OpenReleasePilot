//! The app's files: `config.json`, one upload manifest per target and one history per profile.
//! A missing file is the default; a broken one is an error, never silently replaced. Also takes
//! over the upload settings of OpenSitePilot on the first start.

use crate::config::SftpConfig;
use crate::upload::history::HistoryEntry;
use crate::upload::manifest::Manifest;
use crate::upload::model::{new_id, target, AppConfig, Profile, Server, Target, DEFAULT_EXCLUDE};
use crate::upload::rules::{normalize_remote_dir, validate_relative};
use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const MAX_HISTORY: usize = 100;

fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("{} nicht lesbar", file.display())),
    };
    serde_json::from_str(&text).map(Some).with_context(|| format!("{} ist beschädigt", file.display()))
}

/// Writes next to the file and renames, so a crash never leaves half a file.
fn write<T: Serialize>(file: &Path, value: &T) -> Result<()> {
    let context = || format!("{} speichern", file.display());
    fs::create_dir_all(file.parent().with_context(context)?).with_context(context)?;
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut out = fs::File::create(&tmp).with_context(context)?;
    out.write_all(&serde_json::to_vec_pretty(value)?).with_context(context)?;
    // Before the rename, so a power failure does not leave an empty file under the real name.
    out.sync_all().with_context(context)?;
    fs::rename(&tmp, file).with_context(context)
}

fn manifest_key(host: &str, port: u16, user: &str, remote_dir: &str) -> String {
    let hash = hex::encode(Sha256::digest(format!("{host}:{port}:{user}:{remote_dir}").as_bytes()));
    format!("{}.json", &hash[..16])
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn config_file(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    fn manifest_file(&self, t: &Target) -> PathBuf {
        self.dir.join("uploads").join(manifest_key(&t.host, t.port, &t.user, &t.remote_dir))
    }

    fn history_file(&self, profile_id: &str) -> Result<PathBuf> {
        let valid = (1..=64).contains(&profile_id.len()) && profile_id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid {
            bail!("Ungültige Profilkennung: {profile_id:?}");
        }
        Ok(self.dir.join("history").join(format!("{profile_id}.json")))
    }

    pub fn load_config(&self) -> Result<Option<AppConfig>> {
        read(&self.config_file())
    }

    pub fn save_config(&self, config: &AppConfig) -> Result<()> {
        write(&self.config_file(), config)
    }

    /// The manifest of this target; a file that belongs to another target is an error.
    pub fn load_manifest(&self, t: &Target) -> Result<Manifest> {
        let file = self.manifest_file(t);
        let manifest: Manifest = read(&file)?.unwrap_or_default();
        if manifest.target.as_ref().is_some_and(|stored| stored != t) {
            bail!("{} gehört zu einem anderen Ziel", file.display());
        }
        Ok(manifest)
    }

    pub fn save_manifest(&self, t: &Target, manifest: &Manifest) -> Result<()> {
        let mut manifest = manifest.clone();
        manifest.target = Some(t.clone());
        write(&self.manifest_file(t), &manifest)
    }

    /// Newest first.
    pub fn load_history(&self, profile_id: &str) -> Result<Vec<HistoryEntry>> {
        Ok(read(&self.history_file(profile_id)?)?.unwrap_or_default())
    }

    /// Adds a run, or replaces the entry with the same `run_id` (e.g. once it was checked).
    pub fn record_history(&self, profile_id: &str, entry: HistoryEntry) -> Result<()> {
        let mut history = self.load_history(profile_id)?;
        match history.iter_mut().find(|e| e.run_id == entry.run_id) {
            Some(existing) => *existing = entry,
            None => history.insert(0, entry),
        }
        history.truncate(MAX_HISTORY);
        write(&self.history_file(profile_id)?, &history)
    }

    pub fn delete_history(&self, profile_id: &str) -> Result<()> {
        match fs::remove_file(self.history_file(profile_id)?) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e).context("Verlauf löschen"),
            _ => Ok(()),
        }
    }
}

/// The part of the old settings that is taken over.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct OldConfig {
    sftp: SftpConfig,
    no_update_check: bool,
}

pub struct Migration {
    pub config: AppConfig,
    /// What could not be taken over.
    pub warning: Option<String>,
}

/// On the first start (no own `config.json`): makes a server and a profile from the SFTP settings
/// of the first folder in `old_dirs` that has them, and takes over that target's upload manifest.
/// The old files are only read.
pub fn migrate(store: &Store, old_dirs: &[PathBuf]) -> Result<Option<Migration>> {
    if store.load_config()?.is_some() {
        return Ok(None);
    }
    let mut found = None;
    for dir in old_dirs {
        if let Some(old) = read::<OldConfig>(&dir.join("config.json"))? {
            if !old.sftp.host.trim().is_empty() {
                found = Some((dir, old));
                break;
            }
        }
    }
    let Some((dir, old)) = found else { return Ok(None) };
    let sftp = old.sftp;
    let host = sftp.host.trim().to_owned();
    let server = Server {
        id: new_id("server"),
        name: host.clone(),
        host: host.clone(),
        port: sftp.port,
        user: sftp.user.clone(),
        auth: sftp.auth,
        key_path: sftp.key_path,
        host_key: sftp.host_key,
        secret_saved: sftp.secret_saved,
    };
    let mut warning = None;
    let mut config = AppConfig { no_update_check: old.no_update_check, ..AppConfig::default() };
    let raw = sftp.remote_dir.trim();
    if !raw.is_empty() {
        // The old upload turned "/" into the login folder (it stripped the slash).
        let remote_dir = if raw.trim_end_matches('/').is_empty() {
            ".".to_owned()
        } else {
            normalize_remote_dir(raw).unwrap_or_else(|_| raw.to_owned())
        };
        let last = remote_dir.rsplit('/').next().filter(|s| !matches!(*s, "" | "."));
        let profile = Profile {
            id: new_id("profile"),
            name: last.unwrap_or(&host).to_owned(),
            server_id: server.id.clone(),
            remote_dir,
            exclude: DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect(),
            ..Profile::default()
        };
        let old_file = dir.join("uploads").join(manifest_key(&host, sftp.port, sftp.user.trim(), raw));
        // The old app did not write it atomically. Without it nothing is ever deleted.
        let old_manifest = read::<Manifest>(&old_file).unwrap_or_else(|e| {
            warning = Some(format!("Der alte Upload-Stand wurde nicht übernommen: {e:#}"));
            None
        });
        if let Some(mut manifest) = old_manifest {
            manifest.files.retain(|path, _| validate_relative(path).is_ok());
            let new_target = target(&server, &profile);
            // A manifest of our own is newer than the old one.
            if !store.manifest_file(&new_target).exists() {
                store.save_manifest(&new_target, &manifest)?;
            }
        }
        config.profiles.push(profile);
    }
    config.servers.push(server);
    store.save_config(&config)?;
    Ok(Some(Migration { config, warning }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upload::history::RunOutcome;
    use crate::upload::testing::TempDir;

    fn a_target(dir: &str) -> Target {
        Target { host: "h".into(), port: 22, user: "u".into(), remote_dir: dir.into() }
    }

    fn entry(run_id: &str, uploaded: usize) -> HistoryEntry {
        HistoryEntry {
            run_id: run_id.into(),
            started_at: 1,
            finished_at: 2,
            target: a_target("www"),
            outcome: RunOutcome::Ok,
            uploaded,
            deleted: 0,
            unchanged: 0,
            bytes: 0,
            error: None,
            check: None,
            replaced: false,
        }
    }

    #[test]
    fn round_trip_and_broken_files() {
        let dir = TempDir::new();
        let store = Store::new(dir.path().join("app"));
        assert!(store.load_config().unwrap().is_none());
        store.save_config(&AppConfig { no_update_check: true, ..AppConfig::default() }).unwrap();
        let config = store.load_config().unwrap().unwrap();
        assert!(config.no_update_check && config.version == 1);
        dir.write("app/config.json", "{broken");
        assert!(store.load_config().is_err());
        assert!(migrate(&store, &[]).is_err(), "never replaced by a migration");

        let t = a_target("www");
        assert_eq!(store.load_manifest(&t).unwrap(), Manifest::default());
        let mut manifest = Manifest::default();
        manifest.files.insert("a".into(), crate::upload::manifest::FileEntry { sha256: "x".into(), size: 1, adopted: false });
        store.save_manifest(&t, &manifest).unwrap();
        assert_eq!(store.load_manifest(&t).unwrap().files, manifest.files);
        let file = store.manifest_file(&t);
        fs::copy(&file, store.manifest_file(&a_target("blog"))).unwrap();
        assert!(store.load_manifest(&a_target("blog")).is_err(), "belongs to another target");
        fs::write(&file, r#"{"files":{"a":{"sha256":"x","size":1}},"commit":"abc","uploadedAt":5}"#).unwrap();
        let old = store.load_manifest(&t).unwrap();
        assert!(old.target.is_none() && !old.files["a"].adopted && old.uploaded_at == Some(5));
        fs::write(&file, "nonsense").unwrap();
        assert!(store.load_manifest(&t).is_err());
    }

    #[test]
    fn history_is_limited_and_replaces_the_same_run() {
        let dir = TempDir::new();
        let store = Store::new(dir.path().into());
        for i in 0..105 {
            store.record_history("profile-1", entry(&format!("run-{i}"), 0)).unwrap();
        }
        store.record_history("profile-1", entry("run-100", 7)).unwrap();
        let history = store.load_history("profile-1").unwrap();
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history[0].run_id, "run-104");
        assert_eq!((history[4].run_id.as_str(), history[4].uploaded), ("run-100", 7));
        assert!(store.load_history("../x").is_err() && store.load_history("").is_err());
        store.delete_history("profile-1").unwrap();
        store.delete_history("profile-1").unwrap();
        assert!(store.load_history("profile-1").unwrap().is_empty());
        dir.write("history/profile-2.json", "x");
        assert!(store.record_history("profile-2", entry("r", 0)).is_err());
    }

    fn old_app(dir: &TempDir, name: &str, remote_dir: &str) -> PathBuf {
        dir.write(
            &format!("{name}/config.json"),
            &format!(r#"{{"projectDir":"/code","noUpdateCheck":true,"sftp":{{"host":"h","port":2222,"user":"u","remoteDir":"{remote_dir}","hostKey":"SHA256:k","secretSaved":true}}}}"#),
        );
        dir.path().join(name)
    }

    #[test]
    fn takes_over_server_profile_and_manifest() {
        for (raw, normalized, name) in [("/var/www/site/", "/var/www/site", "site"), ("/", ".", "h"), ("www", "www", "www")] {
            let dir = TempDir::new();
            let old = old_app(&dir, "old", raw);
            let old_manifest = format!("old/uploads/{}", manifest_key("h", 2222, "u", raw));
            dir.write(&old_manifest, r#"{"files":{"index.html":{"sha256":"x","size":1}}}"#);
            let store = Store::new(dir.path().join("new"));
            let config = migrate(&store, std::slice::from_ref(&old)).unwrap().unwrap().config;
            let server = &config.servers[0];
            assert_eq!((server.name.as_str(), server.port, server.host_key.as_str(), server.secret_saved), ("h", 2222, "SHA256:k", true));
            let profile = &config.profiles[0];
            assert_eq!((profile.remote_dir.as_str(), profile.name.as_str()), (normalized, name), "{raw}");
            assert!(profile.source_dir.is_empty() && !profile.delete_removed && profile.protect.is_empty());
            assert_eq!(profile.exclude.len(), DEFAULT_EXCLUDE.len());
            assert!(config.no_update_check);
            let manifest = store.load_manifest(&target(server, profile)).unwrap();
            assert!(manifest.files.contains_key("index.html") && manifest.target.is_some());
            assert!(dir.path().join(&old_manifest).exists());
            assert!(migrate(&store, &[old]).unwrap().is_none(), "only once");
        }
    }

    #[test]
    fn a_broken_old_manifest_does_not_stop_the_takeover() {
        let dir = TempDir::new();
        let old = old_app(&dir, "old", "www");
        dir.write(&format!("old/uploads/{}", manifest_key("h", 2222, "u", "www")), "{cut off");
        let store = Store::new(dir.path().join("new"));
        let migration = migrate(&store, &[old]).unwrap().unwrap();
        assert_eq!(migration.config.profiles.len(), 1);
        assert!(migration.warning.unwrap().contains("nicht übernommen"));
        assert!(store.load_config().unwrap().is_some());
    }

    #[test]
    fn falls_back_to_the_next_folder_and_finds_nothing() {
        let dir = TempDir::new();
        dir.write("site/config.json", r#"{"sftp":{"host":""}}"#);
        let release = old_app(&dir, "release", "");
        let store = Store::new(dir.path().join("new"));
        assert!(migrate(&store, &[dir.path().join("missing"), dir.path().join("site")]).unwrap().is_none());
        assert!(store.load_config().unwrap().is_none(), "nothing written");
        let config = migrate(&store, &[dir.path().join("site"), release]).unwrap().unwrap().config;
        assert_eq!((config.servers.len(), config.profiles.len()), (1, 0), "no profile without a target folder");
    }
}
