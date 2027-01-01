//! A website project: a repository with `.openreleasepilot/site.json`. OpenReleasePilot marks
//! such clones; no app reads the file's content.

use std::path::Path;

pub const SITE_FILE: &str = ".openreleasepilot/site.json";
/// The name before the rename from OpenFTPUpdater-AI.
pub const LEGACY_SITE_FILE: &str = ".openftpupdater/site.json";

/// Whether the folder is a website project: it has a project file, new or old.
pub fn is_project(dir: &Path) -> bool {
    dir.join(SITE_FILE).is_file() || dir.join(LEGACY_SITE_FILE).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_project_file_old_or_new_marks_a_website() {
        let project = std::env::temp_dir().join(format!("openreleasepilot-site-{}", std::process::id()));
        let _ = fs::remove_dir_all(&project);
        for name in [LEGACY_SITE_FILE, SITE_FILE] {
            assert!(!is_project(&project), "{name}");
            let file = project.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "{}").unwrap();
            assert!(is_project(&project), "{name}");
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir_all(&project).unwrap();
    }
}
