//! Pure rules about paths: what is a safe relative path, how the target folder is written, which
//! local files are left out and which server paths are protected.

use anyhow::{bail, Result};
use unicode_normalization::UnicodeNormalization;

/// A path inside the source or target folder: relative, `/` as separator, no `..`.
pub fn validate_relative(path: &str) -> Result<()> {
    let valid = !path.is_empty()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        // Also rejects a leading, trailing or doubled slash.
        && path.split('/').all(|s| !matches!(s, "" | "." | ".."));
    if !valid {
        bail!("Ungültiger Pfad: {path:?}");
    }
    Ok(())
}

/// The target folder as typed, in one spelling: `/`, `.` (the login folder), or a path without
/// empty or `.` segments and without a slash at the end.
pub fn normalize_remote_dir(raw: &str) -> Result<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        bail!("Zielordner fehlt");
    }
    if raw.chars().any(char::is_control) {
        bail!("Zielordner enthält Steuerzeichen");
    }
    if raw == "~" {
        return Ok(".".into());
    }
    let segments: Vec<&str> = raw.split('/').filter(|s| !matches!(*s, "" | ".")).collect();
    if segments.contains(&"..") {
        bail!("Zielordner darf kein „..“ enthalten");
    }
    let joined = segments.join("/");
    Ok(match (raw.starts_with('/'), joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".into(),
        (false, false) => joined,
    })
}

/// `relative` inside the normalized target folder `root`; the folder itself for an empty path.
pub fn join_remote(root: &str, relative: &str) -> String {
    match (root, relative) {
        (_, "") => root.to_owned(),
        (".", _) => relative.to_owned(),
        ("/", _) => format!("/{relative}"),
        _ => format!("{root}/{relative}"),
    }
}

/// `*` stands for any characters; both sides are single path segments.
fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < t.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && p[i] == t[j] {
            i += 1;
            j += 1;
        } else if let Some((at, matched)) = star {
            i = at + 1;
            j = matched + 1;
            star = Some((at, matched + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// One spelling for comparing names: composed (macOS may hand out decomposed names, typed text is
/// composed) and lower case.
pub(super) fn fold(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// The folded segments of a pattern or protected path.
fn pattern_segments(body: &str, original: &str) -> Result<Vec<String>> {
    if body.contains('\\') || body.chars().any(char::is_control) || body.split('/').any(|s| matches!(s, "" | "." | "..")) {
        bail!("Ungültiges Muster: {original:?}");
    }
    Ok(body.split('/').map(fold).collect())
}

struct Pattern {
    segments: Vec<String>,
    /// Matches from the source folder on, not at any depth.
    anchored: bool,
    dir_only: bool,
}

/// Local files that are never looked at. Case does not matter.
///
/// `name` matches any segment, `name/` only folders of that name (with their content), a pattern
/// with a `/` inside is a prefix from the source folder; `*` works within one segment.
pub struct Exclusions(Vec<Pattern>);

impl Exclusions {
    pub fn new(patterns: &[String]) -> Result<Self> {
        let mut list = Vec::new();
        for original in patterns {
            let text = original.trim();
            if text.is_empty() {
                continue;
            }
            let dir_only = text.ends_with('/');
            let body = text.trim_end_matches('/');
            let (leading, body) = match body.strip_prefix("./").or_else(|| body.strip_prefix('/')) {
                Some(rest) => (true, rest),
                None => (false, body),
            };
            let segments = pattern_segments(body, original)?;
            let anchored = leading || segments.len() > 1;
            list.push(Pattern { segments, anchored, dir_only });
        }
        Ok(Self(list))
    }

    pub fn matches(&self, relative: &str, is_dir: bool) -> bool {
        let path: Vec<String> = relative.split('/').map(fold).collect();
        // Whether the segment at `i` is a folder.
        let folder = |i: usize| i + 1 < path.len() || is_dir;
        self.0.iter().any(|pattern| {
            if pattern.anchored {
                let n = pattern.segments.len();
                path.len() >= n && pattern.segments.iter().zip(&path).all(|(p, s)| glob(p, s)) && (!pattern.dir_only || folder(n - 1))
            } else {
                path.iter().enumerate().any(|(i, s)| glob(&pattern.segments[0], s) && (!pattern.dir_only || folder(i)))
            }
        })
    }
}

/// Paths below the target folder that are never overwritten or deleted. Compared segment by
/// segment, literally, ignoring case (in doubt it protects more). There are no wildcards.
pub struct Protection(Vec<Vec<String>>);

impl Protection {
    pub fn new(paths: &[String]) -> Result<Self> {
        let mut list = Vec::new();
        for original in paths {
            let mut text = original.trim();
            if text.is_empty() {
                continue;
            }
            // Taken literally it would protect nothing, which nobody would notice.
            if text.contains(['*', '?']) {
                bail!("Die Schutzliste kennt keine Platzhalter: {original:?}. Bitte den Ordner oder die Datei ausschreiben.");
            }
            while let Some(rest) = text.strip_prefix("./").or_else(|| text.strip_prefix('/')) {
                text = rest;
            }
            list.push(pattern_segments(text.trim_end_matches('/'), original)?);
        }
        Ok(Self(list))
    }

    /// Rejects entries that repeat the (normalized) target folder, e.g. full server paths: the
    /// list is relative to it, so they would protect nothing.
    pub fn check_relative_to(&self, remote_dir: &str) -> Result<()> {
        let root: Vec<String> = remote_dir.split('/').filter(|s| !matches!(*s, "" | ".")).map(fold).collect();
        if let Some(entry) = self.0.iter().find(|entry| !root.is_empty() && entry.starts_with(&root)) {
            bail!("Die Schutzliste gilt relativ zum Zielordner; „{}“ enthält den Zielordner selbst", entry.join("/"));
        }
        Ok(())
    }

    pub fn matches(&self, relative: &str) -> bool {
        let path: Vec<String> = relative.split('/').map(fold).collect();
        self.0.iter().any(|protected| path.starts_with(protected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_plain_relative_paths_are_valid() {
        for good in ["a", "a/b.html", ".htaccess", "a b/ü.svg", "..a"] {
            assert!(validate_relative(good).is_ok(), "{good}");
        }
        for bad in ["", "..", "a/../b", "/etc/passwd", "a//b", "a/", "./a", "a\\b", "a\nb", "a\0"] {
            assert!(validate_relative(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn target_folders_have_one_spelling() {
        for (raw, expected) in [("/", "/"), ("//", "/"), ("www/", "www"), ("./www", "www"), ("~", "."), (".", "."), ("./", "."), (" /var//www/./x/ ", "/var/www/x")] {
            assert_eq!(normalize_remote_dir(raw).unwrap(), expected, "{raw}");
        }
        for bad in ["", "  ", "a/../b", "..", "a\nb"] {
            assert!(normalize_remote_dir(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn joins_below_the_target_folder() {
        assert_eq!(join_remote(".", "a/b"), "a/b");
        assert_eq!(join_remote("/", "a"), "/a");
        assert_eq!(join_remote("www", "a"), "www/a");
        assert_eq!(join_remote("/", ""), "/");
        assert_eq!(join_remote(".", ""), ".");
    }

    #[test]
    fn exclusions() {
        let ex = Exclusions::new(&list(&[".git/", "*.log", ".env.*", "build/tmp", ".DS_Store", "", "/root-only"])).unwrap();
        for (path, is_dir) in [(".git", true), (".git/config", false), ("a/.git/x", false), ("x.LOG", false), ("a/b.log", false), (".env.local", false), ("build/tmp", false), ("build/tmp/x", false), ("a/.ds_store", false), ("root-only", false)] {
            assert!(ex.matches(path, is_dir), "{path}");
        }
        for (path, is_dir) in [(".git", false), ("a/.git", false), (".env", false), ("x.logs", false), ("a/build/tmp", false), ("build/tmpx", false), ("a/root-only", false)] {
            assert!(!ex.matches(path, is_dir), "{path}");
        }
        assert!(Exclusions::new(&list(&["a/../b"])).is_err());
        assert!(Exclusions::new(&list(&["/"])).is_err());
        assert!(glob("a*b*c", "axxbyybzc") && !glob("a*b", "ac") && glob("*", ""));
    }

    #[test]
    fn protection_rejects_entries_that_could_never_match() {
        for bad in ["uploads/*", "*.php", "config?.php"] {
            assert!(Protection::new(&list(&[bad])).is_err(), "{bad}");
        }
        for bad in ["/var/www/site/admin", "var/www/Site/uploads", "/var/www/site"] {
            assert!(Protection::new(&list(&[bad])).unwrap().check_relative_to("/var/www/site").is_err(), "{bad}");
        }
        let fine = Protection::new(&list(&["admin", "var/x"])).unwrap();
        for dir in ["/var/www/site", ".", "/"] {
            assert!(fine.check_relative_to(dir).is_ok(), "{dir}");
        }
    }

    #[test]
    fn composed_and_decomposed_names_are_the_same() {
        let (composed, decomposed) = ("Entw\u{fc}rfe", "Entwu\u{308}rfe");
        let exclusions = Exclusions::new(&list(&[&format!("{composed}/")])).unwrap();
        assert!(exclusions.matches(&format!("{decomposed}/a"), false));
        let protection = Protection::new(&list(&[decomposed])).unwrap();
        assert!(protection.matches(&format!("{composed}/a")));
    }

    #[test]
    fn protection_compares_whole_segments() {
        let protect = Protection::new(&list(&["/admin/", "./data/keep.txt", ""])).unwrap();
        for path in ["admin", "admin/x", "ADMIN/x", "Admin", "data/keep.txt"] {
            assert!(protect.matches(path), "{path}");
        }
        for path in ["administration/x", "a/admin", "data", "data/keep.txt.bak"] {
            assert!(!protect.matches(path), "{path}");
        }
        for bad in ["a/../b", "a//b", "..", "/"] {
            assert!(Protection::new(&list(&[bad])).is_err(), "{bad}");
        }
    }
}
