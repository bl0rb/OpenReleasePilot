//! "Delete everything and upload again": the target folder ends up with exactly the local files
//! plus what is protected. The only way this app deletes files it did not upload, so it has its
//! own plan, which lists every deletion, and its own confirmation.
//!
//! The uploads run first and the rest is deleted afterwards: the site stays reachable, and a
//! failed upload deletes nothing. Only what is in the way of an upload goes before it.

use crate::shell::Runner;
use crate::upload::execute::{check_request, execute, parents, Execution, Outcome};
use crate::upload::history::RunOutcome;
use crate::upload::manifest::Manifest;
use crate::upload::model::{target, AppConfig, Profile, Server};
use crate::upload::plan::{blocked, entry, make_plan, Action, Category, Plan, PlanEntry};
use crate::upload::remote::{RemoteFs, RemoteKind};
use crate::upload::rules::{fold, join_remote, normalize_remote_dir, validate_relative, Protection};
use crate::upload::scan::{Progress, Scan};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// What a plan of this kind deletes. Exactly these paths, nothing that appears later.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replace {
    /// The name of the target folder; typed by the user to confirm.
    pub confirm: String,
    /// How many folders go.
    pub folder_count: usize,
    #[serde(skip)]
    first: Removal,
    #[serde(skip)]
    rest: Removal,
}

#[derive(Debug, Clone, Default)]
struct Removal {
    /// Files and symlinks.
    files: Vec<String>,
    /// Deepest first.
    folders: Vec<String>,
}

/// Targets of other profiles inside the target of `profile`, relative to it, with their names:
/// they are kept like protected paths.
pub fn nested_targets(config: &AppConfig, profile: &Profile) -> Vec<(String, String)> {
    let of = |p: &Profile| config.server(&p.server_id).map(|s| target(s, p));
    let Some(own) = of(profile) else { return Vec::new() };
    config
        .profiles
        .iter()
        .filter(|p| p.id != profile.id)
        .filter_map(|p| {
            let other = of(p).filter(|t| t.host.eq_ignore_ascii_case(&own.host) && t.port == own.port && t.user == own.user)?;
            let below = other.remote_dir.strip_prefix(&own.remote_dir)?.strip_prefix('/')?;
            Some((below.to_owned(), p.name.clone()))
        })
        .collect()
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(i, _)| &path[..i])
}

/// Lists the whole target folder and plans the replacement. Only reads on the server.
#[allow(clippy::too_many_arguments)]
pub fn plan_replace(
    profile: &Profile,
    server: &Server,
    nested: &[(String, String)],
    scan: &Scan,
    manifest: &Manifest,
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
    let root = goal.remote_dir.as_str();
    if matches!(root, "/" | ".") {
        bail!("Im Haupt- oder Anmeldeordner des Servers löscht die App nicht alles; dort liegen oft noch andere Dinge. Bitte im Profil einen Unterordner als Ziel wählen.");
    }
    if manifest.target.as_ref().is_some_and(|t| *t != goal) {
        bail!("Der gespeicherte Upload-Stand gehört zu einem anderen Ziel");
    }
    let protection = Protection::new(&profile.protect)?;
    let others: Vec<(Protection, &str)> =
        nested.iter().map(|(path, name)| Ok((Protection::new(std::slice::from_ref(path))?, name.as_str()))).collect::<Result<_>>()?;
    let keep_reason = |path: &str| -> Option<String> {
        if protection.matches(path) {
            return Some("steht auf der Schutzliste".into());
        }
        others.iter().find(|(p, _)| p.matches(path)).map(|(_, name)| format!("Ziel des Profils „{name}“"))
    };

    let mut entries: BTreeMap<String, PlanEntry> = BTreeMap::new();
    let mut uploads: BTreeSet<&str> = BTreeSet::new();
    for (path, file) in &scan.files {
        validate_relative(path)?;
        let mut item = match keep_reason(path) {
            Some(reason) => blocked(path, file.size, Action::Upload, &reason),
            None => {
                uploads.insert(path);
                entry(path, Category::New, file.size)
            }
        };
        item.local_sha256 = Some(file.sha256.clone());
        entries.insert(path.clone(), item);
    }
    if uploads.is_empty() {
        bail!("Alle lokalen Dateien stehen auf der Schutzliste; es gäbe nichts hochzuladen");
    }
    let upload_dirs: BTreeSet<&str> = uploads.iter().flat_map(|p| ancestors(p)).collect();
    // On a server that ignores case these are the same file: deleted after the upload, the new one would go.
    let folded: HashSet<String> = uploads.iter().map(|p| fold(p)).collect();
    let foreign = |path: &str| manifest.files.get(path).is_none_or(|f| f.adopted);

    let mut first = Removal::default();
    let mut rest = Removal::default();
    // Folders that have to make way for a file.
    let mut in_way: Vec<String> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    let mut pending = vec![String::new()];
    let mut seen = 0;
    while let Some(dir) = pending.pop() {
        cancel.check()?;
        progress(Progress { phase: "listServer", done: seen, total: 0, path: dir.clone() });
        let full = join_remote(root, &dir);
        let Some(listing) = remote.list_dir(&full).with_context(|| format!("{full} auf dem Server nicht lesbar"))? else {
            if dir.is_empty() {
                bail!("Zielordner {root} existiert nicht auf dem Server");
            }
            continue;
        };
        for there in listing {
            seen += 1;
            if there.name.is_empty() || there.name.contains('/') || matches!(there.name.as_str(), "." | "..") {
                bail!("Der Server nennt in {full} einen ungültigen Namen: {:?}", there.name);
            }
            let path = if dir.is_empty() { there.name.clone() } else { format!("{dir}/{}", there.name) };
            let is_dir = there.kind == RemoteKind::Dir;
            let reason = keep_reason(&path)
                .or_else(|| validate_relative(&path).is_err().then(|| "ungültiger Name".into()))
                .or_else(|| (there.kind == RemoteKind::Other).then(|| "keine reguläre Datei".into()));
            let below_way = in_way.iter().any(|d| path.strip_prefix(d.as_str()).is_some_and(|r| r.starts_with('/')));
            if let Some(reason) = reason {
                if below_way || uploads.contains(path.as_str()) || (!is_dir && upload_dirs.contains(path.as_str())) {
                    bail!("{path} bleibt auf dem Server ({reason}), ist dort aber einer hochzuladenden Datei im Weg");
                }
                let shown = if is_dir { format!("{path}/") } else { path.clone() };
                entries.entry(shown.clone()).or_insert_with(|| blocked(&shown, there.size, Action::Delete, &reason));
                kept.push(path);
                continue;
            }
            if is_dir {
                if uploads.contains(path.as_str()) {
                    in_way.push(path.clone());
                    first.folders.push(path.clone());
                } else if below_way {
                    first.folders.push(path.clone());
                } else if !upload_dirs.contains(path.as_str()) {
                    rest.folders.push(path.clone());
                }
                pending.push(path);
                continue;
            }
            if uploads.contains(path.as_str()) && there.kind == RemoteKind::File {
                let item = entries.get_mut(&path).expect("every upload has an entry");
                item.category = Category::Changed;
                item.foreign = foreign(&path);
                continue;
            }
            let before = below_way || uploads.contains(path.as_str()) || upload_dirs.contains(path.as_str()) || folded.contains(&fold(&path));
            entries.entry(path.clone()).or_insert_with(|| PlanEntry {
                foreign: foreign(&path),
                reason: (there.kind == RemoteKind::Symlink).then(|| "Symlink; sein Ziel bleibt".into()),
                ..entry(&path, Category::Remove, there.size)
            });
            if before { &mut first } else { &mut rest }.files.push(path);
        }
    }
    progress(Progress { phase: "listServer", done: seen, total: seen, path: String::new() });

    let holding: BTreeSet<&str> = kept.iter().flat_map(|p| ancestors(p)).collect();
    for removal in [&mut first, &mut rest] {
        removal.folders.retain(|d| !holding.contains(d.as_str()));
        removal.files.sort();
        // A folder sorts before what it contains.
        removal.folders.sort_by(|a, b| b.cmp(a));
    }
    let replace = Replace {
        confirm: root.rsplit('/').next().unwrap_or(root).to_owned(),
        folder_count: first.folders.len() + rest.folders.len(),
        first,
        rest,
    };
    let mut plan = make_plan(profile, server, scan, manifest, entries.into_values().collect())?;
    plan.replace = Some(replace);
    Ok(plan)
}

struct Deleting<'a> {
    remote: &'a dyn RemoteFs,
    root: &'a str,
    cancel: &'a Runner,
    deleted: usize,
    failed: Vec<String>,
    notes: Vec<String>,
}

impl Deleting<'_> {
    /// Deletes what is listed; a failure does not stop the others. `false` when cancelled.
    fn run(&mut self, removal: &Removal, manifest: &mut Manifest, progress: &mut dyn FnMut(Progress)) -> bool {
        let total = removal.files.len();
        for (done, path) in removal.files.iter().enumerate() {
            if self.cancel.is_cancelled() {
                return false;
            }
            progress(Progress { phase: "delete", done, total, path: path.clone() });
            match self.file(path) {
                Ok(removed) => {
                    self.deleted += usize::from(removed);
                    manifest.files.remove(path);
                    manifest.kept_temp.remove(path);
                }
                Err(e) => self.failed.push(format!("{path}: {e:#}")),
            }
        }
        for path in &removal.folders {
            if self.cancel.is_cancelled() {
                return false;
            }
            if let Err(e) = self.folder(path) {
                self.failed.push(format!("{path}/: {e:#}"));
            }
        }
        progress(Progress { phase: "delete", done: total, total, path: String::new() });
        true
    }

    fn file(&mut self, path: &str) -> Result<bool> {
        if !parents(self.remote, self.root, path, false)? {
            return Ok(false);
        }
        let goal = join_remote(self.root, path);
        match self.remote.lstat(&goal)?.map(|e| e.kind) {
            None => Ok(false),
            // Of a symlink only the link goes.
            Some(RemoteKind::File | RemoteKind::Symlink) => self.remote.remove_file(&goal),
            Some(_) => bail!("ist inzwischen keine Datei mehr"),
        }
    }

    fn folder(&mut self, path: &str) -> Result<()> {
        if !parents(self.remote, self.root, path, false)? {
            return Ok(());
        }
        let goal = join_remote(self.root, path);
        if self.remote.lstat(&goal)?.is_none_or(|e| e.kind != RemoteKind::Dir) {
            return Ok(());
        }
        // Something new in it, or something that could not be deleted.
        if self.remote.list_dir(&goal)?.is_some_and(|l| !l.is_empty()) {
            self.notes.push(format!("Ordner {path} bleibt, er ist nicht leer"));
            return Ok(());
        }
        self.remote.remove_dir(&goal)?;
        Ok(())
    }

    fn message(&self, error: Option<String>) -> Option<String> {
        let mut parts: Vec<String> = error.into_iter().collect();
        if !self.failed.is_empty() {
            let more = if self.failed.len() > 5 { format!(" und {} weitere", self.failed.len() - 5) } else { String::new() };
            parts.push(format!("Nicht gelöscht: {}{more}", self.failed[..self.failed.len().min(5)].join("; ")));
        }
        parts.extend(self.notes.iter().take(5).cloned());
        (!parts.is_empty()).then(|| parts.join("; "))
    }
}

/// Runs a plan of `plan_replace` completely; `x.selected` does not matter. `Err` means the request
/// was rejected and nothing happened.
pub fn execute_replace(
    x: &Execution,
    confirmation: &str,
    remote: &dyn RemoteFs,
    manifest: &mut Manifest,
    save: &mut dyn FnMut(&Manifest) -> Result<()>,
    cancel: &Runner,
    progress: &mut dyn FnMut(Progress),
) -> Result<Outcome> {
    let Some(replace) = &x.plan.replace else { bail!("Dieser Plan ersetzt den Zielordner nicht") };
    if confirmation.trim() != replace.confirm {
        bail!("Zur Bestätigung den Namen des Zielordners eingeben: {}", replace.confirm);
    }
    let uploads: BTreeSet<String> =
        x.plan.entries.iter().filter(|e| matches!(e.category, Category::New | Category::Changed)).map(|e| e.path.clone()).collect();
    let x = Execution { selected: &uploads, ..*x };
    check_request(&x, manifest)?;
    let protection = Protection::new(&x.profile.protect)?;
    for path in [&replace.first, &replace.rest].into_iter().flat_map(|r| r.files.iter().chain(&r.folders)) {
        validate_relative(path)?;
        if protection.matches(path) {
            bail!("{path} ist gesperrt");
        }
    }
    let root = target(x.server, x.profile).remote_dir;
    let mut deleting = Deleting { remote, root: &root, cancel, deleted: 0, failed: Vec::new(), notes: Vec::new() };

    // The upload below checks the manifest against the plan, so it changes only afterwards; a
    // file the manifest still names but the server lost is simply new to the next comparison.
    let going = deleting.run(&replace.first, &mut manifest.clone(), progress);
    if !going || !deleting.failed.is_empty() {
        let outcome = if going { RunOutcome::Error } else { RunOutcome::Cancelled };
        return Ok(Outcome { uploaded: Vec::new(), deleted: deleting.deleted, unchanged: 0, bytes: 0, outcome, error: deleting.message(None) });
    }

    let mut outcome = execute(&x, remote, manifest, save, cancel, progress)?;
    if outcome.outcome == RunOutcome::Ok {
        if !deleting.run(&replace.rest, manifest, progress) {
            outcome.outcome = RunOutcome::Cancelled;
        }
        if !deleting.failed.is_empty() {
            outcome.outcome = RunOutcome::Error;
        }
        if let Err(e) = save(manifest) {
            outcome.outcome = RunOutcome::Error;
            deleting.notes.insert(0, format!("Upload-Stand nicht gespeichert: {e:#}"));
        }
    }
    outcome.deleted += deleting.deleted;
    outcome.error = deleting.message(outcome.error.take());
    Ok(outcome)
}

#[cfg(test)]
mod tests;
