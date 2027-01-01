use super::*;
use crate::upload::manifest::FileEntry;
use crate::upload::remote::memory::{MemoryRemote, Node};
use crate::upload::rules::Exclusions;
use crate::upload::scan::scan;
use crate::upload::testing::TempDir;

struct Case {
    source: TempDir,
    remote: MemoryRemote,
    profile: Profile,
    server: Server,
    manifest: Manifest,
    nested: Vec<(String, String)>,
    cancel: Runner,
}

impl Case {
    /// Local `index.html`, `a/b.css`; on the server an old page, an unknown folder and `index.html`.
    fn new() -> Self {
        let source = TempDir::new();
        source.write("index.html", "neu");
        source.write("a/b.css", "css");
        let remote = MemoryRemote::new("/www");
        remote.file("/www/index.html", "alt");
        remote.file("/www/alt.html", "alt");
        remote.dir("/www/fremd");
        remote.dir("/www/fremd/tief");
        remote.file("/www/fremd/tief/.htaccess", "x");
        remote.file("/daneben.txt", "nicht im Ziel");
        let server = Server { id: "s".into(), host: "h".into(), user: "u".into(), ..Server::default() };
        let profile = Profile { id: "p".into(), server_id: "s".into(), remote_dir: "/www".into(), ..Profile::default() };
        Self { source, remote, profile, server, manifest: Manifest::default(), nested: Vec::new(), cancel: Runner::default() }
    }

    fn scan(&self) -> Scan {
        scan(self.source.path(), &Exclusions::new(&self.profile.exclude).unwrap(), &Runner::default(), &mut |_| {}).unwrap()
    }

    fn plan(&self) -> Result<Plan> {
        plan_replace(&self.profile, &self.server, &self.nested, &self.scan(), &self.manifest, &self.remote, &Runner::default(), &mut |_| {})
    }

    fn run(&mut self, plan: &Plan, confirmation: &str) -> Result<Outcome> {
        let scan = self.scan();
        let none = BTreeSet::new();
        let x = Execution { plan, selected: &none, profile: &self.profile, server: &self.server, source: self.source.path(), scan: &scan, run_id: "r" };
        execute_replace(&x, confirmation, &self.remote, &mut self.manifest, &mut |_| Ok(()), &self.cancel, &mut |_| {})
    }

    fn paths(&self) -> Vec<String> {
        self.remote.nodes.borrow().keys().cloned().collect()
    }
}

fn of(plan: &Plan, category: Category) -> Vec<&str> {
    plan.entries.iter().filter(|e| e.category == category).map(|e| e.path.as_str()).collect()
}

#[test]
fn leaves_exactly_the_local_files() {
    let mut case = Case::new();
    let plan = case.plan().unwrap();
    assert!(case.remote.log.borrow().is_empty(), "planning only reads");
    assert_eq!(of(&plan, Category::New), ["a/b.css"]);
    assert_eq!(of(&plan, Category::Changed), ["index.html"]);
    assert_eq!(of(&plan, Category::Remove), ["alt.html", "fremd/tief/.htaccess"]);
    assert!(plan.entries.iter().filter(|e| e.category == Category::Remove).all(|e| e.foreign));
    assert_eq!(plan.replace.as_ref().map(|r| (r.confirm.as_str(), r.folder_count)), Some(("www", 2)));

    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!((outcome.outcome, outcome.error, outcome.uploaded.len(), outcome.deleted), (RunOutcome::Ok, None, 2, 2));
    assert_eq!(case.paths(), ["/daneben.txt", "/www", "/www/a", "/www/a/b.css", "/www/index.html"]);
    assert_eq!(case.remote.content("/www/index.html").as_deref(), Some("neu"));
    assert_eq!(case.manifest.files.keys().collect::<Vec<_>>(), ["a/b.css", "index.html"]);
    let log = case.remote.log.borrow();
    let at = |text: &str| log.iter().position(|l| l.contains(text)).unwrap();
    assert!(at("index.html true") < at("remove /www/alt.html"), "uploads come first: {log:?}");
}

#[test]
fn uploads_again_what_is_unchanged() {
    let mut case = Case::new();
    let plan = case.plan().unwrap();
    case.run(&plan, "www").unwrap();
    let plan = case.plan().unwrap();
    assert_eq!(plan.counts.changed, 2);
    assert!(plan.entries.iter().all(|e| !e.foreign));
    assert_eq!(case.run(&plan, "www").unwrap().uploaded.len(), 2);
}

#[test]
fn needs_the_typed_folder_name_and_the_current_plan() {
    let mut case = Case::new();
    let plan = case.plan().unwrap();
    let before = case.paths();
    for wrong in ["", "WWW", "/www"] {
        assert!(case.run(&plan, wrong).is_err());
    }
    case.source.write("index.html", "anders");
    assert!(case.run(&plan, "www").unwrap_err().to_string().contains("neu vergleichen"));
    case.source.write("index.html", "neu");
    case.profile.protect = vec!["alt.html".into()];
    assert!(case.run(&plan, "www").is_err(), "the protect list changed");
    assert_eq!(case.paths(), before);
}

#[test]
fn refuses_the_main_folder_an_empty_source_and_a_missing_target() {
    let mut case = Case::new();
    case.remote.dir("/");
    case.remote.dir(".");
    for root in ["/", ".", "~", "./", "/nicht-da"] {
        case.profile.remote_dir = root.into();
        assert!(case.plan().is_err(), "{root}");
    }
    let mut case = Case::new();
    case.source = TempDir::new();
    assert!(case.plan().is_err());
}

#[test]
fn keeps_protected_paths_and_targets_of_other_profiles() {
    let mut case = Case::new();
    case.profile.protect = vec!["fremd/tief".into()];
    case.nested = vec![("shop".into(), "Shop".into())];
    case.source.write("fremd/tief/lokal.txt", "darf nicht hoch");
    case.remote.dir("/www/shop");
    case.remote.file("/www/shop/config.php", "geheim");
    case.remote.file("/www/fremd/weg.txt", "x");
    let plan = case.plan().unwrap();
    assert_eq!(of(&plan, Category::Blocked), ["fremd/tief/", "fremd/tief/lokal.txt", "shop/"]);
    assert_eq!(of(&plan, Category::Remove), ["alt.html", "fremd/weg.txt"]);
    assert_eq!(case.run(&plan, "www").unwrap().outcome, RunOutcome::Ok);
    assert_eq!(case.remote.content("/www/shop/config.php").as_deref(), Some("geheim"));
    assert_eq!(case.remote.content("/www/fremd/tief/.htaccess").as_deref(), Some("x"));
    assert!(case.remote.content("/www/fremd/tief/lokal.txt").is_none() && case.remote.content("/www/fremd/weg.txt").is_none());
}

#[test]
fn finds_the_targets_of_other_profiles() {
    let server = |id: &str, user: &str| Server { id: id.into(), host: "h".into(), user: user.into(), ..Server::default() };
    let profile = |id: &str, server: &str, dir: &str| Profile { id: id.into(), name: id.into(), server_id: server.into(), remote_dir: dir.into(), ..Profile::default() };
    let config = AppConfig {
        servers: vec![server("a", "u"), server("b", "u"), server("c", "anders")],
        profiles: vec![profile("p", "a", "/www"), profile("in", "b", "/www/shop/"), profile("neben", "a", "/www2"), profile("fremd", "c", "/www/x")],
        ..AppConfig::default()
    };
    assert_eq!(nested_targets(&config, &config.profiles[0]), [("shop".to_owned(), "in".to_owned())]);
}

#[test]
fn a_failed_upload_deletes_nothing() {
    let mut case = Case::new();
    case.remote.fail_write.set(Some(2));
    let plan = case.plan().unwrap();
    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!((outcome.outcome, outcome.deleted), (RunOutcome::Error, 0));
    for path in ["/www/alt.html", "/www/fremd/tief/.htaccess", "/www/index.html"] {
        assert!(case.remote.content(path).is_some(), "{path}");
    }
}

#[test]
fn a_cancelled_run_deletes_nothing() {
    let mut case = Case::new();
    let plan = case.plan().unwrap();
    case.cancel.cancel();
    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!((outcome.outcome, outcome.deleted, outcome.uploaded.len()), (RunOutcome::Cancelled, 0, 0));
}

#[test]
fn clears_what_is_in_the_way_first() {
    let mut case = Case::new();
    // A folder where a file belongs, a file where a folder belongs, a symlink where a file belongs.
    case.source.write("seite", "Datei");
    case.source.write("link.txt", "echt");
    case.remote.dir("/www/seite");
    case.remote.dir("/www/seite/alt");
    case.remote.file("/www/seite/alt/x", "x");
    case.remote.file("/www/a", "Datei statt Ordner");
    case.remote.link("/www/link.txt");
    let plan = case.plan().unwrap();
    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!((outcome.outcome, outcome.error), (RunOutcome::Ok, None));
    assert_eq!(case.paths(), ["/daneben.txt", "/www", "/www/a", "/www/a/b.css", "/www/index.html", "/www/link.txt", "/www/seite"]);
    assert_eq!(case.remote.content("/www/seite").as_deref(), Some("Datei"));
    assert_eq!(case.remote.content("/www/link.txt").as_deref(), Some("echt"));

    let mut case = Case::new();
    case.source.write("seite", "Datei");
    case.remote.dir("/www/seite");
    case.remote.file("/www/seite/wichtig", "x");
    case.profile.protect = vec!["seite/wichtig".into()];
    assert!(case.plan().is_err(), "something protected is in the way");
}

#[test]
fn another_spelling_goes_before_the_upload() {
    let mut case = Case::new();
    case.remote.file("/www/INDEX.html", "alt");
    let plan = case.plan().unwrap();
    case.run(&plan, "www").unwrap();
    let log = case.remote.log.borrow();
    let at = |text: &str| log.iter().position(|l| l.contains(text)).unwrap();
    assert!(at("remove /www/INDEX.html") < at("write"), "{log:?}");
}

#[test]
fn never_follows_symlinks_and_leaves_new_files_alone() {
    let mut case = Case::new();
    case.remote.link("/www/verweis");
    let plan = case.plan().unwrap();
    assert!(of(&plan, Category::Remove).contains(&"verweis"));
    // Appears after the plan was shown.
    case.remote.file("/www/fremd/neu.txt", "x");
    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!(outcome.outcome, RunOutcome::Ok);
    assert!(outcome.error.unwrap().contains("Ordner fremd bleibt"));
    assert_eq!(case.remote.nodes.borrow().get("/www/verweis"), None);
    assert!(case.remote.content("/www/fremd/neu.txt").is_some());

    // A folder swapped for a symlink meanwhile: nothing behind it is deleted.
    let mut case = Case::new();
    let plan = case.plan().unwrap();
    case.remote.nodes.borrow_mut().insert("/www/fremd".into(), Node::Symlink);
    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!(outcome.outcome, RunOutcome::Error);
    assert!(case.remote.content("/www/fremd/tief/.htaccess").is_some());
}

#[test]
fn reports_what_could_not_be_deleted_and_goes_on() {
    let mut case = Case::new();
    *case.remote.fail_remove.borrow_mut() = Some("alt.html".into());
    case.manifest.files.insert("alt.html".into(), FileEntry { sha256: "x".into(), size: 3, adopted: false });
    let plan = case.plan().unwrap();
    let outcome = case.run(&plan, "www").unwrap();
    assert_eq!((outcome.outcome, outcome.deleted), (RunOutcome::Error, 1));
    assert!(outcome.error.unwrap().contains("Nicht gelöscht: alt.html"));
    assert!(case.manifest.files.contains_key("alt.html"));
}
