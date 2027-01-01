//! Runs exactly the selected part of a plan: first uploads (temporary name, then rename), then the
//! deletions, and checks the sizes on the server afterwards. Nothing outside the plan is touched
//! and folders are never removed; that only happens in `replace`.

use crate::shell::Runner;
use crate::upload::history::RunOutcome;
use crate::upload::manifest::{FileEntry, Manifest};
use crate::upload::model::{target, Profile, Server};
use crate::upload::plan::{fingerprint, Category, Plan, PlanEntry};
use crate::upload::remote::{RemoteFs, RemoteKind};
use crate::upload::rules::{join_remote, validate_relative, Protection};
use crate::upload::scan::{Progress, Scan};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::Path;
use std::time::{Duration, Instant};

const TEMP_SUFFIX: &str = ".ofu-upload";

pub struct Execution<'a> {
    pub plan: &'a Plan,
    pub selected: &'a BTreeSet<String>,
    pub profile: &'a Profile,
    pub server: &'a Server,
    pub source: &'a Path,
    /// Scanned again just before running.
    pub scan: &'a Scan,
    pub run_id: &'a str,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    /// Path and size.
    pub uploaded: Vec<(String, u64)>,
    pub deleted: usize,
    pub unchanged: usize,
    pub bytes: u64,
    pub outcome: RunOutcome,
    pub error: Option<String>,
}

fn entries<'a>(x: &Execution<'a>) -> HashMap<&'a str, &'a PlanEntry> {
    x.plan.entries.iter().map(|e| (e.path.as_str(), e)).collect()
}

/// Whether the selection may run: the plan is still current and every selected path is one the
/// plan allows, with the protect list applied again.
pub fn check_request(x: &Execution, manifest: &Manifest) -> Result<()> {
    if x.plan.profile_id != x.profile.id
        || x.plan.target != target(x.server, x.profile)
        || x.plan.fingerprint != fingerprint(x.profile, x.server, x.scan, manifest)
    {
        bail!("Lokale Dateien oder Profil haben sich geändert. Bitte neu vergleichen.");
    }
    if x.selected.is_empty() {
        bail!("Nichts ausgewählt");
    }
    let protection = Protection::new(&x.profile.protect)?;
    let entries = entries(x);
    for path in x.selected {
        validate_relative(path)?;
        let Some(entry) = entries.get(path.as_str()) else { bail!("{path} gehört nicht zum Plan") };
        let allowed = entry.selectable
            && match entry.category {
                Category::New | Category::Changed => x.scan.files.contains_key(path),
                Category::Remove => x.profile.delete_removed && manifest.files.get(path).is_some_and(|f| !f.adopted),
                _ => false,
            };
        if !allowed || protection.matches(path) {
            bail!("{path} ist gesperrt");
        }
    }
    Ok(())
}

/// Reads the local file for the upload, hashing what is sent and stopping on cancel.
struct Sending<'a> {
    file: fs::File,
    hasher: Sha256,
    size: u64,
    cancel: &'a Runner,
}

impl Read for Sending<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("Abgebrochen"));
        }
        let n = self.file.read(buffer)?;
        self.hasher.update(&buffer[..n]);
        self.size += n as u64;
        Ok(n)
    }
}

/// Why an upload stopped.
struct Failure {
    error: anyhow::Error,
    /// The temporary file holds the only copy on the server.
    keep_temp: bool,
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self { error, keep_temp: false }
    }
}

/// Whether every folder above `path` is a real folder; `false` when one is missing and not created.
pub(super) fn parents(remote: &dyn RemoteFs, root: &str, path: &str, create: bool) -> Result<bool> {
    for (end, _) in path.match_indices('/') {
        let folder = join_remote(root, &path[..end]);
        match remote.lstat(&folder)?.map(|e| e.kind) {
            Some(RemoteKind::Dir) => {}
            None if create => remote.mkdir(&folder).with_context(|| format!("Ordner {folder} anlegen"))?,
            None => return Ok(false),
            Some(RemoteKind::Symlink) => bail!("{folder} ist ein Symlink auf dem Server"),
            Some(_) if create => bail!("{folder} ist auf dem Server kein Ordner"),
            Some(_) => return Ok(false),
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn upload(
    x: &Execution,
    remote: &dyn RemoteFs,
    root: &str,
    path: &str,
    temp: &str,
    manifest: &mut Manifest,
    saver: &mut Saver,
    cancel: &Runner,
) -> Result<(), Failure> {
    let expected = &x.scan.files[path];
    let local = x.source.join(path);
    let regular = fs::symlink_metadata(&local).with_context(|| format!("{path} nicht lesbar"))?.is_file();
    let canonical = |p: &Path| p.canonicalize().with_context(|| format!("{} nicht lesbar", p.display()));
    if !regular || !canonical(&local)?.starts_with(canonical(x.source)?) {
        return Err(anyhow::anyhow!("{path} ist keine Datei im Quellordner").into());
    }
    parents(remote, root, path, true)?;
    let goal = join_remote(root, path);
    if remote.lstat(&goal)?.is_some_and(|e| e.kind != RemoteKind::File) {
        return Err(anyhow::anyhow!("{path} ist auf dem Server keine Datei").into());
    }

    let file = fs::File::open(&local).with_context(|| format!("{path} nicht lesbar"))?;
    let mut sending = Sending { file, hasher: Sha256::new(), size: 0, cancel };
    let temp_path = join_remote(root, temp);
    remote.write(&temp_path, &mut sending).with_context(|| format!("{path} hochladen"))?;
    let size = sending.size;
    let sha256 = hex::encode(sending.hasher.finalize());
    if sha256 != expected.sha256 {
        return Err(anyhow::anyhow!("{path} wurde während des Uploads geändert").into());
    }
    if remote.lstat(&temp_path)?.is_none_or(|e| e.size != size) {
        return Err(anyhow::anyhow!("{path} ist unvollständig auf dem Server angekommen").into());
    }

    if remote.rename(&temp_path, &goal, true).is_err() {
        // The rename may have happened although it reported an error. The old file only goes
        // while the new content is demonstrably still there.
        if remote.lstat(&temp_path)?.is_none_or(|e| e.size != size) {
            return Err(anyhow::anyhow!("{path}: Umbenennen fehlgeschlagen und die Temp-Datei ist nicht mehr da; bitte neu vergleichen").into());
        }
        // SFTP v3 servers refuse to rename onto an existing file.
        let replacing = remote.lstat(&goal)?.is_some();
        if replacing {
            remove_replaced(remote, path, &goal, temp, manifest, saver)?;
        }
        if let Err(e) = remote.rename(&temp_path, &goal, false) {
            if !replacing {
                return Err(e.context(format!("{path} umbenennen")).into());
            }
            manifest.files.remove(path);
            let error = e.context(format!("{path} fehlt jetzt auf dem Server; Inhalt liegt in {temp_path}"));
            return Err(Failure { error, keep_temp: true });
        }
        manifest.kept_temp.remove(temp);
    }
    manifest.files.insert(path.to_owned(), FileEntry { sha256, size, adopted: false });
    Ok(())
}

/// Removes the file an upload replaces. Before that, the temporary file is recorded as the copy to
/// keep, so that not even a crash in the gap lets a later run delete it.
fn remove_replaced(remote: &dyn RemoteFs, path: &str, goal: &str, temp: &str, manifest: &mut Manifest, saver: &mut Saver) -> Result<(), Failure> {
    let discard = |manifest: &mut Manifest| {
        manifest.kept_temp.remove(temp);
        manifest.pending_temp.push(temp.to_owned());
    };
    manifest.pending_temp.retain(|t| t != temp);
    manifest.kept_temp.insert(temp.to_owned(), path.to_owned());
    if let Err(e) = saver.now(manifest) {
        discard(manifest);
        return Err(e.context("Upload-Stand nicht gespeichert").into());
    }
    if let Err(e) = remote.remove_file(goal) {
        let error = e.context(format!("{path} ersetzen"));
        // Removed after all, or unknown: the temporary file stays.
        if !matches!(remote.lstat(goal), Ok(Some(_))) {
            return Err(Failure { error, keep_temp: true });
        }
        discard(manifest);
        return Err(error.into());
    }
    Ok(())
}

/// Removes the copies an earlier failure kept of `path`, now that it is on the server again.
fn drop_kept(remote: &dyn RemoteFs, root: &str, path: &str, protection: &Protection, manifest: &mut Manifest, notes: &mut Vec<String>) {
    let kept: Vec<String> = manifest.kept_temp.iter().filter(|(_, of)| *of == path).map(|(temp, _)| temp.clone()).collect();
    for temp in kept {
        if protection.matches(&temp) {
            continue;
        }
        manifest.kept_temp.remove(&temp);
        if validate_relative(&temp).is_err() || !temp.ends_with(TEMP_SUFFIX) {
            continue;
        }
        if let Err(e) = remote.remove_file(&join_remote(root, &temp)) {
            notes.push(format!("Alte Temp-Datei {temp} entfernen: {e:#}"));
            manifest.pending_temp.push(temp);
        }
    }
}

/// Removes one file of an earlier upload; `true` when it was there.
fn delete(x: &Execution, remote: &dyn RemoteFs, root: &str, path: &str) -> Result<bool> {
    if !matches!(fs::symlink_metadata(x.source.join(path)), Err(e) if e.kind() == ErrorKind::NotFound) {
        bail!("{path} gibt es lokal noch");
    }
    if !parents(remote, root, path, false)? {
        return Ok(false);
    }
    let goal = join_remote(root, path);
    match remote.lstat(&goal)?.map(|e| e.kind) {
        None => Ok(false),
        Some(RemoteKind::File) => remote.remove_file(&goal).with_context(|| format!("{path} entfernen")),
        Some(_) => bail!("{path} ist auf dem Server keine Datei"),
    }
}

/// Saves the manifest at most once per second while running.
struct Saver<'a> {
    save: &'a mut dyn FnMut(&Manifest) -> Result<()>,
    last: Instant,
}

impl Saver<'_> {
    fn now(&mut self, manifest: &Manifest) -> Result<()> {
        self.last = Instant::now();
        (self.save)(manifest)
    }

    fn sometimes(&mut self, manifest: &Manifest) -> Result<()> {
        if self.last.elapsed() < Duration::from_secs(1) {
            return Ok(());
        }
        self.now(manifest)
    }
}

/// `Err` means the request was rejected and nothing happened; everything after that, including a
/// manifest that cannot be saved, is reported in the `Outcome`.
pub fn execute(
    x: &Execution,
    remote: &dyn RemoteFs,
    manifest: &mut Manifest,
    save: &mut dyn FnMut(&Manifest) -> Result<()>,
    cancel: &Runner,
    progress: &mut dyn FnMut(Progress),
) -> Result<Outcome> {
    check_request(x, manifest)?;
    let goal = target(x.server, x.profile);
    if manifest.target.as_ref().is_some_and(|t| *t != goal) {
        bail!("Der gespeicherte Upload-Stand gehört zu einem anderen Ziel");
    }
    if x.run_id.is_empty() || !x.run_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("Ungültige Laufkennung");
    }
    let root = goal.remote_dir.clone();
    let protection = Protection::new(&x.profile.protect)?;
    let entries = entries(x);
    let (mut uploads, deletes): (Vec<&String>, Vec<&String>) = x.selected.iter().partition(|p| entries[p.as_str()].category != Category::Remove);
    // Pages last, so a page never links to a file that is not there yet.
    uploads.sort_by_key(|p| {
        let lower = p.to_lowercase();
        ([".html", ".htm", ".php"].iter().any(|end| lower.ends_with(end)), p.as_str())
    });
    let mut outcome = Outcome {
        uploaded: Vec::new(),
        deleted: 0,
        unchanged: x.plan.entries.iter().filter(|e| e.category == Category::Unchanged).count(),
        bytes: 0,
        outcome: RunOutcome::Ok,
        error: None,
    };
    let mut saver = Saver { save, last: Instant::now() };
    let mut failure: Option<String> = None;
    let mut cancelled = false;
    let mut save_failed = false;
    // Problems that do not stop the run.
    let mut notes: Vec<String> = Vec::new();
    let not_saved = |e: anyhow::Error| format!("Upload-Stand nicht gespeichert: {e:#}");

    // Temporary files an earlier run left behind.
    for temp in std::mem::take(&mut manifest.pending_temp) {
        // Anything else in this list was not written by the app.
        if validate_relative(&temp).is_err() || !temp.ends_with(TEMP_SUFFIX) {
            continue;
        }
        if cancel.is_cancelled() || protection.matches(&temp) {
            manifest.pending_temp.push(temp);
        } else if let Err(e) = remote.remove_file(&join_remote(&root, &temp)) {
            notes.push(format!("Alte Temp-Datei {temp} entfernen: {e:#}"));
            manifest.pending_temp.push(temp);
        }
    }
    cancelled |= cancel.is_cancelled();

    if !cancelled {
        let temps: Vec<String> = uploads
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let folder = path.rfind('/').map_or("", |end| &path[..=end]);
                format!("{folder}.{}-{i}{TEMP_SUFFIX}", x.run_id)
            })
            .collect();
        manifest.pending_temp.extend(temps.iter().cloned());
        manifest.target = Some(goal.clone());
        if let Err(e) = saver.now(manifest) {
            failure = Some(not_saved(e));
            save_failed = true;
        }

        let total = uploads.len();
        let mut begun = 0;
        for (i, (path, temp)) in uploads.iter().zip(&temps).enumerate() {
            if failure.is_some() {
                break;
            }
            if cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            progress(Progress { phase: "upload", done: i, total, path: (*path).clone() });
            begun = i + 1;
            match upload(x, remote, &root, path, temp, manifest, &mut saver, cancel) {
                Ok(()) => {
                    manifest.pending_temp.retain(|t| t != temp);
                    let size = x.scan.files[path.as_str()].size;
                    outcome.uploaded.push(((*path).clone(), size));
                    outcome.bytes += size;
                    drop_kept(remote, &root, path, &protection, manifest, &mut notes);
                    if let Err(e) = saver.sometimes(manifest) {
                        failure = Some(not_saved(e));
                        save_failed = true;
                    }
                }
                Err(Failure { error, keep_temp }) => {
                    cancelled = cancel.is_cancelled() && !keep_temp;
                    let mut message = (!cancelled).then(|| format!("{error:#}"));
                    if !keep_temp {
                        match remote.remove_file(&join_remote(&root, temp)) {
                            Ok(_) => manifest.pending_temp.retain(|t| t != temp),
                            Err(e) => {
                                let note = format!("Temp-Datei {temp} konnte nicht entfernt werden: {e:#}");
                                message = Some(message.map_or_else(|| note.clone(), |m| format!("{m}; {note}")));
                            }
                        }
                    }
                    failure = message;
                    break;
                }
            }
        }
        // Never written, so nothing to clean up later.
        manifest.pending_temp.retain(|t| !temps[begun..].contains(t));
        progress(Progress { phase: "upload", done: outcome.uploaded.len(), total, path: String::new() });

        if failure.is_none() && !cancelled {
            let total = deletes.len();
            for (i, path) in deletes.iter().enumerate() {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                progress(Progress { phase: "delete", done: i, total, path: (*path).clone() });
                match delete(x, remote, &root, path) {
                    Ok(removed) => {
                        manifest.files.remove(path.as_str());
                        outcome.deleted += usize::from(removed);
                        if let Err(e) = saver.sometimes(manifest) {
                            failure = Some(not_saved(e));
                            save_failed = true;
                            break;
                        }
                    }
                    Err(e) => {
                        failure = Some(format!("{e:#}"));
                        break;
                    }
                }
            }
        }
    }

    manifest.uploaded_at = Some(super::now());
    if let Err(e) = saver.now(manifest) {
        let message = not_saved(e);
        save_failed = true;
        failure = Some(match failure {
            Some(first) if first != message => format!("{first}; {message}"),
            _ => message,
        });
    }
    // A record that could not be saved is an error even when the user cancelled.
    outcome.outcome = if cancelled && !save_failed {
        RunOutcome::Cancelled
    } else if failure.is_some() {
        RunOutcome::Error
    } else {
        RunOutcome::Ok
    };
    let messages: Vec<String> = failure.into_iter().chain(notes).collect();
    outcome.error = (!messages.is_empty()).then(|| messages.join("; "));
    Ok(outcome)
}

/// Compares the sizes on the server with what was sent; returns how many were looked at and the
/// problems found. Stops early on cancel.
pub fn verify_sizes(remote: &dyn RemoteFs, root: &str, uploaded: &[(String, u64)], cancel: &Runner, progress: &mut dyn FnMut(Progress)) -> (usize, Vec<String>) {
    let mut checked = 0;
    let mut problems = Vec::new();
    for (path, size) in uploaded {
        if cancel.is_cancelled() {
            break;
        }
        progress(Progress { phase: "checkSizes", done: checked, total: uploaded.len(), path: path.clone() });
        match remote.lstat(&join_remote(root, path)) {
            Ok(Some(e)) if e.kind == RemoteKind::File && e.size == *size => {}
            Ok(Some(e)) if e.kind == RemoteKind::File => problems.push(format!("{path}: {} statt {size} Bytes", e.size)),
            Ok(Some(_)) => problems.push(format!("{path}: keine Datei")),
            Ok(None) => problems.push(format!("{path}: fehlt")),
            Err(e) => problems.push(format!("{path}: {e:#}")),
        }
        checked += 1;
    }
    progress(Progress { phase: "checkSizes", done: checked, total: uploaded.len(), path: String::new() });
    (checked, problems)
}

#[cfg(test)]
mod tests;
