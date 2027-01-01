//! Reads the source folder: size and SHA-256 of every file that is not excluded. Hidden files and
//! folders (`.htaccess`, `.well-known/`) are files like any other. Symlinks are never followed, so
//! nothing outside the folder gets uploaded.

use crate::shell::Runner;
use crate::upload::rules::{validate_relative, Exclusions};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalFile {
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub files: BTreeMap<String, LocalFile>,
    pub skipped: Vec<Skipped>,
}

/// How far a running comparison, upload or check is.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
    pub path: String,
}

fn hash(path: &Path, cancel: &Runner) -> Result<LocalFile> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        cancel.check()?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    Ok(LocalFile { sha256: hex::encode(hasher.finalize()), size })
}

/// The path below `source` with `/`; `None` when a name is not UTF-8.
fn relative(source: &Path, path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path.strip_prefix(source).ok()?.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

fn is_system_litter(name: &str) -> bool {
    name == ".DS_Store" || name.starts_with("._") || name.eq_ignore_ascii_case("Thumbs.db")
}

pub fn scan(source: &Path, ex: &Exclusions, cancel: &Runner, progress: &mut dyn FnMut(Progress)) -> Result<Scan> {
    if !source.is_dir() {
        bail!("Quellordner {} gibt es nicht", source.display());
    }
    let canonical = source.canonicalize().with_context(|| format!("{} nicht lesbar", source.display()))?;
    let mut found = Vec::new();
    let mut skipped = Vec::new();
    let mut excluded = Vec::new();
    let walk = WalkDir::new(source).follow_links(false).sort_by_file_name().into_iter().filter_entry(|entry| {
        // A name that is not UTF-8 is kept here and reported below.
        let Some(path) = relative(source, entry.path()).filter(|_| entry.depth() > 0) else { return true };
        let is_dir = entry.file_type().is_dir();
        if !ex.matches(&path, is_dir) {
            return true;
        }
        // Reported, so that a missing `.env` is no surprise; the litter of the file managers is not.
        if !is_system_litter(&entry.file_name().to_string_lossy()) {
            excluded.push(Skipped { path: if is_dir { format!("{path}/") } else { path }, reason: "steht in der Ausschlussliste".into() });
        }
        false
    });
    for entry in walk {
        cancel.check()?;
        let entry = entry.with_context(|| format!("{} nicht lesbar", source.display()))?;
        if entry.depth() == 0 || entry.file_type().is_dir() {
            continue;
        }
        let path = relative(source, entry.path()).ok_or_else(|| anyhow!("Dateiname ist kein gültiges UTF-8: {}", entry.path().display()))?;
        if entry.file_type().is_symlink() {
            let outside = entry.path().canonicalize().is_ok_and(|to| !to.starts_with(&canonical));
            let reason = if outside { "zeigt aus dem Quellordner heraus" } else { "Symlink" };
            skipped.push(Skipped { path, reason: reason.into() });
        } else if entry.file_type().is_file() {
            // E.g. the `Icon\r` of a folder with its own symbol. The manifest never holds such a
            // name, so leaving it out cannot lead to a deletion.
            if validate_relative(&path).is_ok() {
                found.push((path, entry.into_path()));
            } else {
                skipped.push(Skipped { path, reason: "ungültiger Name (Steuerzeichen oder \\)".into() });
            }
        } else {
            skipped.push(Skipped { path, reason: "keine reguläre Datei".into() });
        }
    }
    skipped.append(&mut excluded);
    let total = found.len();
    let mut files = BTreeMap::new();
    for (done, (path, full)) in found.into_iter().enumerate() {
        progress(Progress { phase: "scan", done, total, path: path.clone() });
        let file = hash(&full, cancel).with_context(|| format!("{path} nicht lesbar"))?;
        files.insert(path, file);
    }
    progress(Progress { phase: "scan", done: total, total, path: String::new() });
    Ok(Scan { files, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upload::testing::TempDir;

    fn run(dir: &Path, patterns: &[&str]) -> Result<Scan> {
        let ex = Exclusions::new(&patterns.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        scan(dir, &ex, &Runner::default(), &mut |_| {})
    }

    #[test]
    fn hashes_files_and_leaves_out_excluded_folders() {
        let dir = TempDir::new();
        dir.write("index.html", "abc");
        dir.write("a/b.txt", "");
        dir.write("node_modules/x.js", "x");
        let scan = run(dir.path(), &["node_modules/"]).unwrap();
        assert_eq!(scan.files.keys().collect::<Vec<_>>(), ["a/b.txt", "index.html"]);
        assert_eq!(scan.files["index.html"], LocalFile { sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(), size: 3 });
        assert_eq!(scan.skipped, [Skipped { path: "node_modules/".into(), reason: "steht in der Ausschlussliste".into() }]);
        assert!(run(&dir.path().join("index.html"), &[]).is_err(), "not a folder");
    }

    #[test]
    fn takes_hidden_files_and_reports_excluded_ones() {
        let dir = TempDir::new();
        for path in [".htaccess", ".well-known/security.txt", "portal/.app/.keep", ".env", ".git/config", ".DS_Store", "a/._b"] {
            dir.write(path, "x");
        }
        let scan = run(dir.path(), crate::upload::model::DEFAULT_EXCLUDE).unwrap();
        assert_eq!(scan.files.keys().collect::<Vec<_>>(), [".htaccess", ".well-known/security.txt", "portal/.app/.keep"]);
        assert_eq!(scan.skipped.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(), [".env", ".git/"]);
        assert_eq!(run(dir.path(), &[]).unwrap().files.len(), 7, "without patterns everything goes up");
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks() {
        use std::os::unix::fs::symlink;
        let outside = TempDir::new();
        outside.write("secret.txt", "s");
        let dir = TempDir::new();
        dir.write("real/a.txt", "a");
        symlink(outside.path(), dir.path().join("out")).unwrap();
        symlink(outside.path().join("secret.txt"), dir.path().join("out-file")).unwrap();
        symlink(dir.path().join("real"), dir.path().join("inside")).unwrap();
        let scan = run(dir.path(), &[]).unwrap();
        assert_eq!(scan.files.keys().collect::<Vec<_>>(), ["real/a.txt"]);
        let skipped: Vec<(&str, &str)> = scan.skipped.iter().map(|s| (s.path.as_str(), s.reason.as_str())).collect();
        assert_eq!(skipped, [("inside", "Symlink"), ("out", "zeigt aus dem Quellordner heraus"), ("out-file", "zeigt aus dem Quellordner heraus")]);
    }

    #[cfg(unix)]
    #[test]
    fn leaves_out_names_that_cannot_be_uploaded() {
        let dir = TempDir::new();
        dir.write("a", "a");
        dir.write("Icon\r", "");
        dir.write("b\\c", "");
        let scan = run(dir.path(), &[]).unwrap();
        assert_eq!(scan.files.keys().collect::<Vec<_>>(), ["a"]);
        assert_eq!(scan.skipped.len(), 2);
    }

    #[test]
    fn can_be_cancelled() {
        let dir = TempDir::new();
        dir.write("a", "a");
        let cancel = Runner::default();
        cancel.cancel();
        assert!(scan(dir.path(), &Exclusions::new(&[]).unwrap(), &cancel, &mut |_| {}).is_err());
    }
}
