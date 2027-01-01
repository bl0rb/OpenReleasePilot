//! The comparison of the source folder with the server. It only reads on the server and yields a
//! plan: what would be uploaded or deleted, and what is blocked and why.

use crate::shell::Runner;
use crate::upload::manifest::{FileEntry, Manifest};
use crate::upload::model::{target, Profile, Server, Target};
use crate::upload::replace::Replace;
use crate::upload::remote::{RemoteEntry, RemoteFs, RemoteKind};
use crate::upload::rules::{join_remote, normalize_remote_dir, validate_relative, Exclusions, Protection};
use crate::upload::scan::{Progress, Scan, Skipped};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::ErrorKind;
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    New,
    Changed,
    Unchanged,
    Remove,
    Blocked,
    RemoteOnly,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Upload,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    /// Relative, with `/`; folders that only exist on the server end with `/`.
    pub path: String,
    pub category: Category,
    pub size: u64,
    pub selectable: bool,
    pub preselected: bool,
    /// Overwrites a file that this app did not put there.
    pub foreign: bool,
    pub blocked_action: Option<Action>,
    pub reason: Option<String>,
    #[serde(skip_serializing)]
    pub local_sha256: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub new: usize,
    pub changed: usize,
    pub unchanged: usize,
    pub remove: usize,
    pub blocked: usize,
    pub remote_only: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub profile_id: String,
    pub target: Target,
    pub created_at: u64,
    pub entries: Vec<PlanEntry>,
    pub counts: Counts,
    /// Of all new and changed files.
    pub upload_bytes: u64,
    pub skipped_local: Vec<Skipped>,
    /// Set when everything else in the target folder gets deleted.
    pub replace: Option<Replace>,
    /// The local state and settings the plan was made from.
    #[serde(default, skip_serializing)]
    pub fingerprint: String,
}

/// Changes whenever the profile, the server, the local files or the manifest change.
pub fn fingerprint(profile: &Profile, server: &Server, scan: &Scan, manifest: &Manifest) -> String {
    let state = (profile, &server.host, server.port, &server.user, &server.auth, &server.key_path, &server.host_key, &scan.files, &manifest.files);
    let json = serde_json::to_vec(&state).expect("plain data with string keys serializes");
    hex::encode(Sha256::digest(&json))
}

/// What the listings say about one path.
enum Found {
    Missing,
    There(RemoteEntry),
    /// An ancestor is a symlink.
    ThroughSymlink,
    /// An ancestor is a file.
    UnderFile,
}

/// Folder listings of the target, each fetched once. Keys are paths below the target folder.
struct Listings<'a> {
    remote: &'a dyn RemoteFs,
    root: &'a str,
    dirs: HashMap<String, Option<BTreeMap<String, RemoteEntry>>>,
}

impl Listings<'_> {
    fn dir(&mut self, relative: &str) -> Result<Option<&BTreeMap<String, RemoteEntry>>> {
        if !self.dirs.contains_key(relative) {
            let path = join_remote(self.root, relative);
            let listing = self.remote.list_dir(&path).with_context(|| format!("{path} auf dem Server nicht lesbar"))?;
            let listing = listing.map(|entries| entries.into_iter().map(|e| (e.name.clone(), e)).collect());
            self.dirs.insert(relative.to_owned(), listing);
        }
        Ok(self.dirs[relative].as_ref())
    }

    fn find(&mut self, path: &str) -> Result<Found> {
        let parts: Vec<&str> = path.split('/').collect();
        let mut parent = String::new();
        for (i, part) in parts.iter().enumerate() {
            let Some(entry) = self.dir(&parent)?.and_then(|d| d.get(*part)).cloned() else { return Ok(Found::Missing) };
            if i + 1 == parts.len() {
                return Ok(Found::There(entry));
            }
            match entry.kind {
                RemoteKind::Dir => {}
                RemoteKind::Symlink => return Ok(Found::ThroughSymlink),
                _ => return Ok(Found::UnderFile),
            }
            parent = parts[..=i].join("/");
        }
        Ok(Found::Missing)
    }
}

pub(super) fn entry(path: &str, category: Category, size: u64) -> PlanEntry {
    let chosen = matches!(category, Category::New | Category::Changed | Category::Remove);
    PlanEntry {
        path: path.to_owned(),
        category,
        size,
        selectable: chosen,
        preselected: chosen,
        foreign: false,
        blocked_action: None,
        reason: None,
        local_sha256: None,
    }
}

pub(super) fn blocked(path: &str, size: u64, action: Action, reason: &str) -> PlanEntry {
    PlanEntry { blocked_action: Some(action), reason: Some(reason.into()), ..entry(path, Category::Blocked, size) }
}

fn remote_only(path: &str, size: u64, reason: &str) -> PlanEntry {
    PlanEntry { reason: Some(reason.into()), ..entry(path, Category::RemoteOnly, size) }
}

const SYMLINK: &str = "Symlink auf dem Server";
const EDITED: &str = "auf dem Server seit dem Upload geändert";

fn not_a_file(kind: RemoteKind) -> &'static str {
    match kind {
        RemoteKind::Dir => "Ordner statt Datei auf dem Server; dort von Hand entfernen",
        RemoteKind::Symlink => SYMLINK,
        _ => "keine reguläre Datei auf dem Server",
    }
}

fn remote_hash(remote: &dyn RemoteFs, path: &str, cancel: &Runner) -> Result<String> {
    let mut hasher = Sha256::new();
    remote
        .read(path, &mut |chunk| {
            cancel.check()?;
            hasher.update(chunk);
            Ok(())
        })
        .with_context(|| format!("{path} auf dem Server nicht lesbar"))?;
    Ok(hex::encode(hasher.finalize()))
}

/// Compares without writing anything on the server. The manifest changes in two ways, which the
/// caller saves: identical files found on the server are adopted, and entries of files that are
/// gone both locally and on the server are dropped.
#[allow(clippy::too_many_arguments)]
pub fn compare(
    profile: &Profile,
    server: &Server,
    source: &Path,
    scan: &Scan,
    manifest: &mut Manifest,
    remote: &dyn RemoteFs,
    cancel: &Runner,
    progress: &mut dyn FnMut(Progress),
) -> Result<Plan> {
    // A wrong or empty folder must never plan deletions.
    if scan.files.is_empty() {
        bail!("Quellordner enthält keine Dateien");
    }
    normalize_remote_dir(&profile.remote_dir)?;
    let goal = target(server, profile);
    if manifest.target.as_ref().is_some_and(|t| *t != goal) {
        bail!("Der gespeicherte Upload-Stand gehört zu einem anderen Ziel");
    }
    let exclusions = Exclusions::new(&profile.exclude)?;
    let protection = Protection::new(&profile.protect)?;
    let candidates: BTreeSet<String> = scan.files.keys().chain(manifest.files.keys()).cloned().collect();
    for path in &candidates {
        validate_relative(path)?;
    }
    let root = goal.remote_dir.as_str();
    let mut listings = Listings { remote, root, dirs: HashMap::new() };
    if listings.dir("")?.is_none() {
        bail!("Zielordner {root} existiert nicht auf dem Server");
    }

    let mut entries = Vec::new();
    let total = candidates.len();
    for (done, path) in candidates.iter().enumerate() {
        cancel.check()?;
        progress(Progress { phase: "compare", done, total, path: path.clone() });
        let found = listings.find(path)?;
        let known = manifest.files.get(path);
        if let Some(local) = scan.files.get(path) {
            let mut item = match found {
                Found::Missing => entry(path, Category::New, local.size),
                Found::ThroughSymlink => blocked(path, local.size, Action::Upload, SYMLINK),
                Found::UnderFile => blocked(path, local.size, Action::Upload, "Datei statt Ordner auf dem Server; dort von Hand entfernen"),
                Found::There(there) if there.kind != RemoteKind::File => blocked(path, local.size, Action::Upload, not_a_file(there.kind)),
                Found::There(there) => match known {
                    Some(k) if k.sha256 == local.sha256 && there.size == local.size => entry(path, Category::Unchanged, local.size),
                    // Edited on the server: overwriting has to be ticked by hand.
                    Some(k) if there.size != k.size && there.size != local.size => PlanEntry {
                        foreign: k.adopted,
                        preselected: false,
                        reason: Some(EDITED.into()),
                        ..entry(path, Category::Changed, local.size)
                    },
                    Some(k) => PlanEntry { foreign: k.adopted, ..entry(path, Category::Changed, local.size) },
                    None if there.size == local.size && remote_hash(remote, &join_remote(root, path), cancel)? == local.sha256 => {
                        manifest.files.insert(path.clone(), FileEntry { sha256: local.sha256.clone(), size: local.size, adopted: true });
                        manifest.target = Some(goal.clone());
                        entry(path, Category::Unchanged, local.size)
                    }
                    None => PlanEntry { foreign: true, ..entry(path, Category::Changed, local.size) },
                },
            };
            item.local_sha256 = Some(local.sha256.clone());
            entries.push(item);
        } else if let Some(known) = known.cloned() {
            let there = match found {
                Found::Missing | Found::UnderFile => {
                    // Gone on both sides: a file that appears there later is not ours to delete.
                    if matches!(std::fs::symlink_metadata(source.join(path)), Err(e) if e.kind() == ErrorKind::NotFound) {
                        manifest.files.remove(path);
                    }
                    continue;
                }
                Found::ThroughSymlink => None,
                Found::There(there) => Some(there),
            };
            let size = there.as_ref().map_or(known.size, |t| t.size);
            let local_there = !matches!(std::fs::symlink_metadata(source.join(path)), Err(e) if e.kind() == ErrorKind::NotFound);
            entries.push(if exclusions.matches(path, false) {
                remote_only(path, size, "lokal ausgeschlossen")
            } else if local_there {
                remote_only(path, size, "lokal noch vorhanden (andere Schreibweise oder Ordner statt Datei)")
            } else if known.adopted {
                remote_only(path, size, "nie von dieser App hochgeladen")
            } else if !profile.delete_removed {
                remote_only(path, size, "Löschen ist ausgeschaltet")
            } else {
                match there {
                    None => blocked(path, size, Action::Delete, SYMLINK),
                    Some(t) if t.kind != RemoteKind::File => blocked(path, size, Action::Delete, not_a_file(t.kind)),
                    Some(t) if t.size != known.size => PlanEntry {
                        preselected: false,
                        reason: Some(EDITED.into()),
                        ..entry(path, Category::Remove, size)
                    },
                    Some(_) => entry(path, Category::Remove, size),
                }
            });
        }
    }
    progress(Progress { phase: "compare", done: total, total, path: String::new() });

    // Everything else in the listed folders belongs to someone else: shown, never touched.
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for path in &candidates {
        used.insert(path);
        used.extend(path.match_indices('/').map(|(i, _)| &path[..i]));
    }
    for (dir, listing) in &listings.dirs {
        for (name, there) in listing.iter().flatten() {
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            if !used.contains(path.as_str()) {
                let shown = if there.kind == RemoteKind::Dir { format!("{path}/") } else { path };
                entries.push(remote_only(&shown, there.size, "nicht von dieser App"));
            }
        }
    }

    for item in &mut entries {
        let action = match item.category {
            Category::New | Category::Changed => Action::Upload,
            Category::Remove => Action::Delete,
            _ => continue,
        };
        if protection.matches(&item.path) {
            let reason = "durch die Schutzliste gesperrt";
            *item = PlanEntry { foreign: item.foreign, local_sha256: item.local_sha256.take(), ..blocked(&item.path, item.size, action, reason) };
        }
    }
    make_plan(profile, server, scan, manifest, entries)
}

/// Sorts and counts the entries and stamps the plan with what it was made from.
pub(super) fn make_plan(profile: &Profile, server: &Server, scan: &Scan, manifest: &Manifest, mut entries: Vec<PlanEntry>) -> Result<Plan> {
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut counts = Counts::default();
    let mut upload_bytes = 0;
    for item in &entries {
        match item.category {
            Category::New => counts.new += 1,
            Category::Changed => counts.changed += 1,
            Category::Unchanged => counts.unchanged += 1,
            Category::Remove => counts.remove += 1,
            Category::Blocked => counts.blocked += 1,
            Category::RemoteOnly => counts.remote_only += 1,
        }
        if matches!(item.category, Category::New | Category::Changed) {
            upload_bytes += item.size;
        }
    }
    let print = fingerprint(profile, server, scan, manifest);
    let id = hex::encode(Sha256::digest(format!("{print}{}", super::nanos()).as_bytes()));
    Ok(Plan {
        id: id.get(..16).ok_or_else(|| anyhow!("Plan-Kennung"))?.to_owned(),
        profile_id: profile.id.clone(),
        target: target(server, profile),
        created_at: super::now(),
        entries,
        counts,
        upload_bytes,
        skipped_local: scan.skipped.clone(),
        replace: None,
        fingerprint: print,
    })
}
