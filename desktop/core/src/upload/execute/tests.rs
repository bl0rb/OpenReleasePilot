//! Planning and running against a server in memory.

use super::*;
use crate::upload::plan::{compare, Action};
use crate::upload::remote::memory::MemoryRemote;
use crate::upload::rules::Exclusions;
use crate::upload::scan::scan;
use crate::upload::testing::TempDir;
use std::sync::Arc;

/// A source folder, a server with the folder `www`, and the manifest between them.
struct Fixture {
    dir: TempDir,
    remote: MemoryRemote,
    manifest: Manifest,
    profile: Profile,
    server: Server,
    saved: Vec<Manifest>,
    /// Unique per run in the app; fixed here so the log is predictable.
    run_id: &'static str,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: TempDir::new(),
            remote: MemoryRemote::new("www"),
            manifest: Manifest::default(),
            profile: Profile { id: "profile-1".into(), server_id: "s".into(), remote_dir: "www".into(), exclude: vec!["*.tmp".into()], delete_removed: true, ..Profile::default() },
            server: Server { id: "s".into(), host: "h".into(), user: "u".into(), ..Server::default() },
            saved: Vec::new(),
            run_id: "run-1",
        }
    }

    fn scan(&self) -> Scan {
        scan(self.dir.path(), &Exclusions::new(&self.profile.exclude).unwrap(), &Runner::default(), &mut |_| {}).unwrap()
    }

    fn try_plan(&mut self) -> Result<Plan> {
        let scan = self.scan();
        compare(&self.profile, &self.server, self.dir.path(), &scan, &mut self.manifest, &self.remote, &Runner::default(), &mut |_| {})
    }

    fn plan(&mut self) -> Plan {
        self.try_plan().unwrap()
    }

    fn run(&mut self, plan: &Plan, selected: &[&str], cancel: &Runner) -> Result<Outcome> {
        let scan = self.scan();
        let selected: BTreeSet<String> = selected.iter().map(|s| s.to_string()).collect();
        let x = Execution { plan, selected: &selected, profile: &self.profile, server: &self.server, source: self.dir.path(), scan: &scan, run_id: self.run_id };
        let saved = &mut self.saved;
        let mut save = |m: &Manifest| {
            saved.push(m.clone());
            Ok(())
        };
        execute(&x, &self.remote, &mut self.manifest, &mut save, cancel, &mut |_| {})
    }

    /// Runs everything that is preselected.
    fn sync(&mut self) -> Outcome {
        let plan = self.plan();
        let selected: Vec<String> = plan.entries.iter().filter(|e| e.preselected).map(|e| e.path.clone()).collect();
        let selected: Vec<&str> = selected.iter().map(String::as_str).collect();
        let outcome = self.run(&plan, &selected, &Runner::default()).unwrap();
        assert_eq!(outcome.error, None);
        outcome
    }

    fn log(&self) -> Vec<String> {
        self.remote.log.borrow().clone()
    }

    fn clear_log(&self) {
        self.remote.log.borrow_mut().clear();
    }
}

fn get<'a>(plan: &'a Plan, path: &str) -> &'a PlanEntry {
    plan.entries.iter().find(|e| e.path == path).unwrap_or_else(|| panic!("{path} fehlt im Plan"))
}

fn in_plan(plan: &Plan, path: &str) -> bool {
    plan.entries.iter().any(|e| e.path == path)
}

#[test]
fn first_comparison_adopts_identical_files_without_writing() {
    let mut f = Fixture::new();
    for (path, content) in [("same.txt", "same"), ("other.txt", "aaaa"), ("size.txt", "long text"), ("new.txt", "n"), ("sub/new.txt", "n")] {
        f.dir.write(path, content);
    }
    f.remote.file("www/same.txt", "same");
    f.remote.file("www/other.txt", "bbbb");
    f.remote.file("www/size.txt", "x");
    f.remote.file("www/foreign.txt", "f");
    f.remote.dir("www/uploads");
    f.remote.file("www/uploads/deep.jpg", "f");
    let plan = f.plan();
    assert_eq!(get(&plan, "same.txt").category, Category::Unchanged);
    assert!(f.manifest.files["same.txt"].adopted);
    assert_eq!(f.manifest.files.len(), 1);
    for path in ["other.txt", "size.txt"] {
        let e = get(&plan, path);
        assert!(e.category == Category::Changed && e.foreign && e.selectable && e.preselected, "{path}");
    }
    assert_eq!(get(&plan, "new.txt").category, Category::New);
    assert_eq!(get(&plan, "sub/new.txt").category, Category::New);
    for path in ["foreign.txt", "uploads/"] {
        let e = get(&plan, path);
        assert!(e.category == Category::RemoteOnly && !e.selectable, "{path}");
    }
    assert!(!in_plan(&plan, "uploads/deep.jpg"), "foreign folders are not entered");
    assert_eq!((plan.counts.new, plan.counts.changed, plan.counts.unchanged, plan.counts.remote_only), (2, 2, 1, 2));
    assert_eq!(plan.upload_bytes, 4 + 9 + 1 + 1);
    assert!(f.log().is_empty(), "comparing never writes: {:?}", f.log());
    assert!(serde_json::to_string(&plan).unwrap().contains("\"remoteOnly\""));

    f.sync();
    assert_eq!(f.remote.content("www/foreign.txt").as_deref(), Some("f"));
    assert_eq!(f.remote.content("www/uploads/deep.jpg").as_deref(), Some("f"));

    // An adopted file is never deleted.
    f.dir.remove("same.txt");
    let plan = f.plan();
    let e = get(&plan, "same.txt");
    assert!(e.category == Category::RemoteOnly && !e.selectable);
}

#[test]
fn compares_against_the_manifest() {
    let mut f = Fixture::new();
    for path in ["keep.txt", "edit.txt", "gone.txt", "touched.txt", "excluded.txt", "lost.txt", "vanished.txt"] {
        f.dir.write(path, "one");
    }
    f.sync();
    f.dir.write("edit.txt", "two");
    f.dir.remove("gone.txt");
    f.dir.remove("touched.txt");
    f.remote.file("www/touched.txt", "changed on the server");
    f.profile.exclude.push("excluded.txt".into());
    f.remote.nodes.borrow_mut().remove("www/lost.txt");
    f.dir.remove("vanished.txt");
    f.remote.nodes.borrow_mut().remove("www/vanished.txt");
    f.clear_log();

    let plan = f.plan();
    assert_eq!(get(&plan, "keep.txt").category, Category::Unchanged);
    let edit = get(&plan, "edit.txt");
    assert!(edit.category == Category::Changed && !edit.foreign);
    let gone = get(&plan, "gone.txt");
    assert!(gone.category == Category::Remove && gone.preselected);
    let touched = get(&plan, "touched.txt");
    assert!(touched.category == Category::Remove && touched.selectable && !touched.preselected);
    f.remote.file("www/keep.txt", "edited on the server");
    let again = f.plan();
    let keep = get(&again, "keep.txt");
    assert!(keep.category == Category::Changed && keep.selectable && !keep.preselected);
    assert_eq!(keep.reason.as_deref(), Some("auf dem Server seit dem Upload geändert"));
    f.remote.file("www/keep.txt", "one");
    f.clear_log();
    let excluded = get(&plan, "excluded.txt");
    assert!(excluded.category == Category::RemoteOnly && !excluded.selectable);
    assert_eq!(excluded.reason.as_deref(), Some("lokal ausgeschlossen"));
    assert_eq!(get(&plan, "lost.txt").category, Category::New, "gone on the server only");
    assert!(!in_plan(&plan, "vanished.txt") && !f.manifest.files.contains_key("vanished.txt"), "gone on both sides");
    assert!(f.log().is_empty());

    f.profile.delete_removed = false;
    let plan = f.plan();
    assert_eq!(get(&plan, "gone.txt").category, Category::RemoteOnly);
    assert_eq!(plan.counts.remove, 0);
}

#[test]
fn protected_paths_are_blocked() {
    let mut f = Fixture::new();
    f.dir.write("admin/x.txt", "one");
    f.dir.write("administration/x.txt", "one");
    f.dir.write("old/y.txt", "one");
    f.sync();
    f.dir.write("admin/x.txt", "two");
    f.dir.write("Admin2/new.txt", "n");
    f.dir.remove("old/y.txt");
    f.profile.protect = vec!["admin".into(), "admin2".into(), "old".into()];
    let plan = f.plan();
    for (path, action) in [("admin/x.txt", Action::Upload), ("Admin2/new.txt", Action::Upload), ("old/y.txt", Action::Delete)] {
        let e = get(&plan, path);
        assert!(e.category == Category::Blocked && !e.selectable && !e.preselected, "{path}");
        assert_eq!(e.blocked_action, Some(action), "{path}");
    }
    assert_eq!(get(&plan, "administration/x.txt").category, Category::Unchanged);

    f.clear_log();
    for path in ["admin/x.txt", "old/y.txt", "administration/x.txt", "unknown.txt", "../x", "/etc/passwd"] {
        assert!(f.run(&plan, &[path], &Runner::default()).is_err(), "{path}");
    }
    assert!(f.run(&plan, &[], &Runner::default()).is_err());

    // Even a plan that claims a protected entry is selectable gets rejected.
    let mut forged = plan.clone();
    let entry = forged.entries.iter_mut().find(|e| e.path == "admin/x.txt").unwrap();
    entry.category = Category::Changed;
    entry.selectable = true;
    assert!(f.run(&forged, &["admin/x.txt"], &Runner::default()).unwrap_err().to_string().contains("gesperrt"));
    assert!(f.log().is_empty(), "{:?}", f.log());
}

#[test]
fn server_structure_blocks_instead_of_following() {
    let mut f = Fixture::new();
    f.dir.write("linked/a.txt", "a");
    f.dir.write("file/a.txt", "a");
    f.dir.write("folder", "a");
    f.dir.write("link.txt", "a");
    f.remote.link("www/linked");
    f.remote.file("www/file", "x");
    f.remote.dir("www/folder");
    f.remote.link("www/link.txt");
    let plan = f.plan();
    for path in ["linked/a.txt", "file/a.txt", "folder", "link.txt"] {
        let e = get(&plan, path);
        assert!(e.category == Category::Blocked && !e.selectable, "{path}");
    }
    assert_eq!(plan.entries.len(), 4);
}

#[test]
fn comparing_fails_without_files_target_or_listing() {
    let mut f = Fixture::new();
    assert!(f.try_plan().unwrap_err().to_string().contains("keine Dateien"));
    f.dir.write("a", "a");
    f.profile.remote_dir = "missing".into();
    assert!(f.try_plan().unwrap_err().to_string().contains("existiert nicht"));
    f.profile.remote_dir = "www".into();
    f.remote.fail_list.set(true);
    assert!(f.try_plan().is_err());
    f.remote.fail_list.set(false);
    f.manifest.files.insert("../evil".into(), FileEntry { sha256: "x".into(), size: 1, adopted: false });
    assert!(f.try_plan().is_err());
    assert!(f.log().is_empty());
}

#[test]
fn uploads_pages_last_deletes_afterwards_and_only_the_selection() {
    let mut f = Fixture::new();
    f.dir.write("old.css", "o");
    f.sync();
    f.dir.remove("old.css");
    f.dir.write("a.html", "page");
    f.dir.write("z/app.js", "js");
    f.dir.write("unselected.txt", "no");
    let plan = f.plan();
    f.clear_log();
    let outcome = f.run(&plan, &["a.html", "z/app.js", "old.css"], &Runner::default()).unwrap();
    assert_eq!((outcome.outcome, outcome.deleted, outcome.bytes), (RunOutcome::Ok, 1, 6));
    assert_eq!(outcome.uploaded, [("z/app.js".to_owned(), 2), ("a.html".to_owned(), 4)]);
    assert_eq!(
        f.log(),
        [
            "mkdir www/z",
            "write www/z/.run-1-0.ofu-upload",
            "rename www/z/.run-1-0.ofu-upload www/z/app.js true",
            "write www/.run-1-1.ofu-upload",
            "rename www/.run-1-1.ofu-upload www/a.html true",
            "remove www/old.css",
        ]
    );
    assert_eq!(f.remote.content("www/unselected.txt"), None);
    let saved = f.saved.last().unwrap();
    assert!(saved.pending_temp.is_empty() && saved.uploaded_at.is_some() && saved.target == Some(plan.target.clone()));
    assert!(!saved.files.contains_key("old.css") && !saved.files["a.html"].adopted);
    assert!(f.remote.temps().is_empty());
}

#[test]
fn a_stale_plan_is_rejected() {
    let mut f = Fixture::new();
    f.dir.write("a", "one");
    let plan = f.plan();
    f.clear_log();
    f.dir.write("a", "two");
    assert!(f.run(&plan, &["a"], &Runner::default()).unwrap_err().to_string().contains("neu vergleichen"));
    f.dir.write("a", "one");
    f.profile.remote_dir = "other".into();
    assert!(f.run(&plan, &["a"], &Runner::default()).is_err());
    f.profile.remote_dir = "www".into();
    f.profile.delete_removed = false;
    assert!(f.run(&plan, &["a"], &Runner::default()).is_err());
    f.profile.delete_removed = true;
    f.manifest.files.insert("a".into(), FileEntry { sha256: "x".into(), size: 1, adopted: false });
    assert!(f.run(&plan, &["a"], &Runner::default()).is_err());
    assert!(f.log().is_empty());
}

#[test]
fn cancelling_keeps_what_is_done_and_cleans_up() {
    let mut f = Fixture::new();
    for path in ["a", "b", "c"] {
        f.dir.write(path, "data");
    }
    let plan = f.plan();
    let cancel = Arc::new(Runner::default());
    *f.remote.cancel_in_write.borrow_mut() = Some((2, cancel.clone()));
    let outcome = f.run(&plan, &["a", "b", "c"], &cancel).unwrap();
    assert_eq!((outcome.outcome, outcome.uploaded.len(), outcome.error), (RunOutcome::Cancelled, 1, None));
    let saved = f.saved.last().unwrap();
    assert_eq!(saved.files.keys().collect::<Vec<_>>(), ["a"]);
    assert!(saved.pending_temp.is_empty());
    assert!(f.remote.temps().is_empty());
    assert_eq!(f.remote.content("www/b"), None);
}

#[test]
fn leftover_temps_are_removed_and_unlink_errors_show() {
    let mut f = Fixture::new();
    f.dir.write("a", "data");
    f.remote.file("www/.old-0.ofu-upload", "half");
    f.remote.file("www/keep.txt", "k");
    f.manifest.pending_temp = vec![".old-0.ofu-upload".into(), "keep.txt".into(), "../x.ofu-upload".into()];
    *f.remote.fail_remove.borrow_mut() = Some(".old-0.ofu-upload".into());
    let plan = f.plan();
    // Reported, but the upload still runs.
    let outcome = f.run(&plan, &["a"], &Runner::default()).unwrap();
    assert_eq!((outcome.outcome, outcome.uploaded.len()), (RunOutcome::Ok, 1));
    assert!(outcome.error.unwrap().contains("keine Berechtigung"));
    assert_eq!(f.manifest.pending_temp, [".old-0.ofu-upload"]);

    *f.remote.fail_remove.borrow_mut() = None;
    f.dir.write("a", "more data");
    f.sync();
    assert!(f.manifest.pending_temp.is_empty());
    assert!(f.remote.temps().is_empty());
    assert_eq!(f.remote.content("www/keep.txt").as_deref(), Some("k"), "only temporary files");
}

#[test]
fn a_temp_that_cannot_be_removed_is_remembered() {
    let mut f = Fixture::new();
    f.dir.write("a", "data");
    let plan = f.plan();
    f.remote.fail_write.set(Some(1));
    *f.remote.fail_remove.borrow_mut() = Some(".ofu-upload".into());
    let outcome = f.run(&plan, &["a"], &Runner::default()).unwrap();
    let error = outcome.error.unwrap();
    assert!(error.contains("Schreiben fehlgeschlagen") && error.contains("konnte nicht entfernt werden"), "{error}");
    assert_eq!(f.manifest.pending_temp, [".run-1-0.ofu-upload"]);
}

#[test]
fn replaces_on_servers_without_overwriting_rename() {
    let mut f = Fixture::new();
    f.dir.write("a", "one");
    f.sync();
    f.remote.no_overwrite.set(true);
    f.dir.write("a", "two");
    f.sync();
    assert_eq!(f.remote.content("www/a").as_deref(), Some("two"));

    // The old file cannot be removed: reported, the new content is discarded.
    f.dir.write("a", "three");
    let plan = f.plan();
    *f.remote.fail_remove.borrow_mut() = Some("www/a".into());
    let outcome = f.run(&plan, &["a"], &Runner::default()).unwrap();
    assert!(outcome.error.unwrap().contains("keine Berechtigung"));
    assert_eq!(f.remote.content("www/a").as_deref(), Some("two"));
    assert!(f.remote.temps().is_empty() && f.manifest.pending_temp.is_empty());
}

#[test]
fn a_failed_second_rename_keeps_the_content_and_deletes_nothing() {
    let mut f = Fixture::new();
    f.dir.write("a", "one");
    f.dir.write("gone", "g");
    f.sync();
    f.dir.write("a", "two");
    f.dir.remove("gone");
    let plan = f.plan();
    f.remote.no_overwrite.set(true);
    f.remote.fail_plain_rename.set(true);
    let outcome = f.run(&plan, &["a", "gone"], &Runner::default()).unwrap();
    assert_eq!((outcome.outcome, outcome.deleted), (RunOutcome::Error, 0));
    let error = outcome.error.unwrap();
    assert!(error.contains("a fehlt jetzt auf dem Server; Inhalt liegt in www/.run-1-0.ofu-upload"), "{error}");
    assert_eq!(f.remote.content("www/.run-1-0.ofu-upload").as_deref(), Some("two"));
    assert!(f.manifest.pending_temp.is_empty());
    assert_eq!(f.manifest.kept_temp.get(".run-1-0.ofu-upload").map(String::as_str), Some("a"));
    assert!(!f.manifest.files.contains_key("a") && f.manifest.files.contains_key("gone"));
    assert_eq!(f.remote.content("www/gone").as_deref(), Some("g"));

    // A later run without that file leaves the copy alone.
    f.remote.no_overwrite.set(false);
    f.remote.fail_plain_rename.set(false);
    f.dir.write("b", "b");
    f.run_id = "run-2";
    let plan = f.plan();
    f.run(&plan, &["b"], &Runner::default()).unwrap();
    assert_eq!(f.remote.content("www/.run-1-0.ofu-upload").as_deref(), Some("two"));

    // Once the file is there again, the copy goes.
    f.sync();
    assert_eq!(f.remote.content("www/a").as_deref(), Some("two"));
    assert!(f.remote.temps().is_empty() && f.manifest.kept_temp.is_empty());
}

#[test]
fn a_rename_that_happened_despite_an_error_removes_nothing() {
    let mut f = Fixture::new();
    f.dir.write("a", "one");
    f.sync();
    f.dir.write("a", "two");
    let plan = f.plan();
    f.remote.lose_rename_reply.set(true);
    f.clear_log();
    let outcome = f.run(&plan, &["a"], &Runner::default()).unwrap();
    assert_eq!(outcome.outcome, RunOutcome::Error);
    assert_eq!(f.remote.content("www/a").as_deref(), Some("two"));
    assert!(!f.log().contains(&"remove www/a".to_owned()), "{:?}", f.log());
}

#[test]
fn the_copy_is_recorded_before_the_old_file_goes() {
    let mut f = Fixture::new();
    f.dir.write("a", "one");
    f.sync();
    f.remote.no_overwrite.set(true);
    f.dir.write("a", "two");
    f.saved.clear();
    f.sync();
    assert!(f.saved.iter().any(|m| m.kept_temp.len() == 1 && m.pending_temp.is_empty()));
    assert!(f.saved.last().unwrap().kept_temp.is_empty());
}

#[test]
fn a_manifest_that_cannot_be_saved_is_still_an_outcome() {
    let mut f = Fixture::new();
    f.dir.write("a", "data");
    let plan = f.plan();
    let scan = f.scan();
    let selected: BTreeSet<String> = ["a".to_owned()].into();
    let x = Execution { plan: &plan, selected: &selected, profile: &f.profile, server: &f.server, source: f.dir.path(), scan: &scan, run_id: "run-1" };
    let mut saves = 0;
    let mut save = |_: &Manifest| {
        saves += 1;
        if saves > 1 {
            bail!("Platte voll");
        }
        Ok(())
    };
    let cancel = Runner::default();
    let outcome = execute(&x, &f.remote, &mut f.manifest, &mut save, &cancel, &mut |_| {}).unwrap();
    assert_eq!((outcome.outcome, outcome.uploaded.len()), (RunOutcome::Error, 1));
    assert!(outcome.error.unwrap().contains("Platte voll"));
}

#[test]
fn a_renamed_or_retyped_file_is_kept_and_says_why() {
    let mut f = Fixture::new();
    f.dir.write("about", "a");
    f.sync();
    f.dir.remove("about");
    f.dir.write("about/index.html", "a");
    let plan = f.plan();
    let old = get(&plan, "about");
    assert!(old.category == Category::RemoteOnly && !old.selectable);
    assert!(old.reason.as_deref().unwrap().starts_with("lokal noch vorhanden"));
    assert!(get(&plan, "about/index.html").reason.as_deref().unwrap().contains("von Hand"));
}

#[test]
fn checks_sizes_on_the_server() {
    let remote = MemoryRemote::new("www");
    remote.file("www/ok", "12");
    remote.file("www/short", "1");
    let uploaded = [("ok".to_owned(), 2), ("short".to_owned(), 2), ("missing".to_owned(), 2)];
    let (checked, problems) = verify_sizes(&remote, "www", &uploaded, &Runner::default(), &mut |_| {});
    assert_eq!(checked, 3);
    assert_eq!(problems, ["short: 1 statt 2 Bytes", "missing: fehlt"]);
    let cancel = Runner::default();
    cancel.cancel();
    assert_eq!(verify_sizes(&remote, "www", &uploaded, &cancel, &mut |_| {}).0, 0);
}
