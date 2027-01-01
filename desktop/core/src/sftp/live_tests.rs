//! The upload against a real SFTP server. Ignored by default:
//!
//! `OFU_SFTP_HOST=… OFU_SFTP_PORT=… OFU_SFTP_USER=… OFU_SFTP_KEY=… OFU_SFTP_DIR=… \
//!  cargo test -p openreleasepilot-core -- --ignored against_a_real_server --nocapture`
//!
//! `OFU_SFTP_KEY` is a private key without passphrase, `OFU_SFTP_DIR` an existing writable folder
//! on the server. Every run works in a new folder below it and leaves that folder behind.

use super::{open, ConnectError, Connection};
use crate::config::AuthKind;
use crate::shell::Runner;
use crate::upload::execute::{execute, verify_sizes, Execution, Outcome};
use crate::upload::history::RunOutcome;
use crate::upload::manifest::Manifest;
use crate::upload::model::{new_id, target, Profile, Server, DEFAULT_EXCLUDE};
use crate::upload::plan::{compare, Category, Counts, Plan};
use crate::upload::remote::{RemoteFs, RemoteKind};
use crate::upload::replace::{execute_replace, plan_replace};
use crate::upload::rules::{join_remote, Exclusions};
use crate::upload::scan::{scan, Scan};
use crate::upload::store::Store;
use crate::upload::testing::TempDir;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;

fn content(remote: &Connection, path: &str) -> Vec<u8> {
    let mut data = Vec::new();
    remote
        .read(path, &mut |chunk| {
            data.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{path}: {e:#}"));
    data
}

/// Every file below `root`, by relative path.
fn server_files(remote: &Connection, root: &str) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        let listing = remote.list_dir(&join_remote(root, &folder)).unwrap().unwrap();
        for item in listing {
            let path = if folder.is_empty() { item.name } else { format!("{folder}/{}", item.name) };
            match item.kind {
                RemoteKind::Dir => folders.push(path),
                RemoteKind::File => {
                    let data = content(remote, &join_remote(root, &path));
                    files.insert(path, data);
                }
                kind => panic!("{path}: {kind:?}"),
            }
        }
    }
    files
}

struct Job {
    profile: Profile,
    server: Server,
    source: TempDir,
    store: Store,
    remote: Connection,
}

impl Job {
    fn scan(&self) -> Scan {
        let exclusions = Exclusions::new(&self.profile.exclude).unwrap();
        scan(self.source.path(), &exclusions, &Runner::default(), &mut |_| {}).unwrap()
    }

    /// Compares and saves the manifest, as the app does.
    fn compare(&self) -> (Plan, Scan, Manifest) {
        let goal = target(&self.server, &self.profile);
        let mut manifest = self.store.load_manifest(&goal).unwrap();
        let scan = self.scan();
        let plan = compare(&self.profile, &self.server, self.source.path(), &scan, &mut manifest, &self.remote, &Runner::default(), &mut |_| {}).unwrap();
        self.store.save_manifest(&goal, &manifest).unwrap();
        println!("  compare: {:?}", plan.counts);
        (plan, scan, manifest)
    }

    fn execute(&self, plan: &Plan, scan: &Scan, manifest: &mut Manifest, selected: &BTreeSet<String>) -> anyhow::Result<Outcome> {
        let goal = target(&self.server, &self.profile);
        let run_id = new_id("run");
        let x = Execution { plan, selected, profile: &self.profile, server: &self.server, source: self.source.path(), scan, run_id: &run_id };
        execute(&x, &self.remote, manifest, &mut |m| self.store.save_manifest(&goal, m), &Runner::default(), &mut |_| {})
    }

    /// Runs what the plan preselects and checks the sizes.
    fn run(&self) -> Outcome {
        let (plan, scan, mut manifest) = self.compare();
        let selected = plan.entries.iter().filter(|e| e.preselected).map(|e| e.path.clone()).collect();
        let outcome = self.execute(&plan, &scan, &mut manifest, &selected).unwrap();
        println!("  execute: {:?}, {} uploaded, {} deleted, error {:?}", outcome.outcome, outcome.uploaded.len(), outcome.deleted, outcome.error);
        assert_eq!((outcome.outcome, outcome.error.as_deref()), (RunOutcome::Ok, None));
        assert!(manifest.pending_temp.is_empty() && manifest.kept_temp.is_empty(), "{manifest:?}");
        let root = &plan.target.remote_dir;
        let (checked, problems) = verify_sizes(&self.remote, root, &outcome.uploaded, &Runner::default(), &mut |_| {});
        assert_eq!((checked, problems), (outcome.uploaded.len(), Vec::<String>::new()));
        outcome
    }

    fn local_files(&self) -> BTreeMap<String, Vec<u8>> {
        self.scan().files.keys().map(|p| (p.clone(), fs::read(self.source.path().join(p)).unwrap())).collect()
    }
}

fn assert_same(server: &BTreeMap<String, Vec<u8>>, expected: &BTreeMap<String, Vec<u8>>) {
    assert_eq!(server.keys().collect::<Vec<_>>(), expected.keys().collect::<Vec<_>>());
    for (path, data) in expected {
        assert!(&server[path] == data, "{path} differs: {} instead of {} bytes", server[path].len(), data.len());
    }
}

#[test]
#[ignore = "needs an SFTP server, see the module comment"]
fn against_a_real_server() {
    let names = ["OFU_SFTP_HOST", "OFU_SFTP_PORT", "OFU_SFTP_USER", "OFU_SFTP_KEY", "OFU_SFTP_DIR"];
    let values: Vec<String> = names.iter().filter_map(|name| env::var(name).ok().filter(|v| !v.is_empty())).collect();
    let Ok([host, port, user, key_path, base]) = <[String; 5]>::try_from(values) else {
        println!("übersprungen: {} nicht vollständig gesetzt", names.join(", "));
        return;
    };
    let mut server = Server {
        id: "s".into(),
        name: "live".into(),
        host,
        port: port.parse().expect("OFU_SFTP_PORT"),
        user,
        auth: AuthKind::Key,
        key_path,
        ..Server::default()
    };

    println!("Host-Key");
    let presented = match open(&server, None) {
        Err(ConnectError::UnknownHostKey(fingerprint)) => fingerprint,
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("connected without a trusted host key"),
    };
    println!("  ermittelt: {presented}");
    server.host_key = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into();
    match open(&server, None) {
        Err(e @ ConnectError::HostKeyChanged { .. }) => println!("  falscher Pin abgelehnt: {e}"),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("connected with a wrong host key"),
    }
    server.host_key = presented;
    let remote = open(&server, None).unwrap_or_else(|e| panic!("{e}"));

    let root = join_remote(base.trim_end_matches('/'), &new_id("live"));
    remote.mkdir(&root).unwrap();
    let source = TempDir::new();
    source.write("index.html", "<h1>eins</h1>");
    source.write("assets/css/site.css", "body{}");
    source.write("assets/Über uns ü.txt", "Grüße");
    source.write("leer.txt", "");
    source.write("alt.txt", "wird lokal geloescht");
    let big: Vec<u8> = (0..2 * 1024 * 1024 + 123u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    fs::write(source.path().join("assets/big.bin"), &big).unwrap();
    let app = TempDir::new();
    let profile = Profile { id: "p".into(), name: "live".into(), server_id: "s".into(), remote_dir: root.clone(), protect: vec!["admin".into()], ..Profile::default() };
    let mut job = Job { profile, server, source, store: Store::new(app.path().join("a")), remote };

    println!("(a) Erstlauf in leeren Ordner");
    let (plan, ..) = job.compare();
    assert_eq!(plan.counts, Counts { new: 6, ..Counts::default() });
    assert_eq!(job.run().uploaded.len(), 6);
    assert_same(&server_files(&job.remote, &root), &job.local_files());

    println!("(b) erneuter Vergleich");
    let (plan, ..) = job.compare();
    assert_eq!(plan.counts, Counts { unchanged: 6, ..Counts::default() });

    println!("(c) Änderung und Löschung");
    job.profile.delete_removed = true;
    job.source.write("index.html", "<h1>zwei, deutlich länger</h1>");
    job.source.remove("alt.txt");
    let (plan, ..) = job.compare();
    assert_eq!(plan.counts, Counts { changed: 1, remove: 1, unchanged: 4, ..Counts::default() });
    let outcome = job.run();
    assert_eq!((outcome.uploaded.len(), outcome.deleted), (1, 1));
    assert_same(&server_files(&job.remote, &root), &job.local_files());

    println!("(d) fremde Datei und geschützter Ordner");
    let put = |remote: &Connection, path: &str, data: &str| remote.write(&join_remote(&root, path), &mut data.as_bytes()).unwrap();
    put(&job.remote, "fremd.txt", "nicht von der App");
    job.remote.mkdir(&join_remote(&root, "admin")).unwrap();
    put(&job.remote, "admin/config.php", "nur auf dem Server");
    put(&job.remote, "admin/x.txt", "Serverstand");
    job.source.write("admin/x.txt", "lokaler Stand, darf nicht hoch");
    job.source.write("neu.txt", "neu");
    let (plan, scan, mut manifest) = job.compare();
    assert_eq!(plan.counts, Counts { new: 1, unchanged: 5, blocked: 1, remote_only: 2, ..Counts::default() });
    let blocked = plan.entries.iter().find(|e| e.category == Category::Blocked).unwrap();
    assert!(blocked.path == "admin/x.txt" && !blocked.selectable && !blocked.preselected, "{blocked:?}");
    let forced = BTreeSet::from(["admin/x.txt".to_owned()]);
    let refused = job.execute(&plan, &scan, &mut manifest, &forced).unwrap_err();
    println!("  erzwungene Auswahl abgelehnt: {refused}");
    assert_eq!(job.run().uploaded, [("neu.txt".to_owned(), 3)]);
    let on_server = server_files(&job.remote, &root);
    assert_eq!(on_server["admin/x.txt"], b"Serverstand");
    assert_eq!(on_server["admin/config.php"], b"nur auf dem Server");
    assert_eq!(on_server["fremd.txt"], "nicht von der App".as_bytes());
    assert_eq!(on_server.len(), 9, "{:?}", on_server.keys());

    println!("(e) Übernahme ohne Upload-Stand");
    job.source.remove("admin/x.txt");
    job.store = Store::new(app.path().join("b"));
    let (plan, _, manifest) = job.compare();
    // fremd.txt and admin/.
    assert_eq!(plan.counts, Counts { unchanged: 6, remote_only: 2, ..Counts::default() });
    assert_eq!(plan.upload_bytes, 0);
    assert!(manifest.files.len() == 6 && manifest.files.values().all(|f| f.adopted), "{manifest:?}");

    println!("(f) versteckte Dateien und Ordner");
    job.profile.exclude = DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect();
    let hidden = [".htaccess", ".well-known/security.txt", "portal/.app/.config/.keep"];
    for path in hidden {
        job.source.write(path, path);
    }
    job.source.write(".env", "bleibt lokal");
    let (plan, ..) = job.compare();
    assert_eq!(plan.counts, Counts { new: 3, unchanged: 6, remote_only: 2, ..Counts::default() });
    assert_eq!(plan.skipped_local.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(), [".env"]);
    assert_eq!(job.run().uploaded.len(), 3);
    let on_server = server_files(&job.remote, &root);
    for path in hidden {
        assert_eq!(on_server[path], path.as_bytes());
    }
    assert!(!on_server.contains_key(".env"));
    let (plan, ..) = job.compare();
    assert_eq!(plan.counts, Counts { unchanged: 9, remote_only: 2, ..Counts::default() });

    println!("(g) alles löschen und neu hochladen");
    job.remote.mkdir(&join_remote(&root, "fremd-ordner")).unwrap();
    job.remote.mkdir(&join_remote(&root, "fremd-ordner/.tief")).unwrap();
    put(&job.remote, "fremd-ordner/.tief/.htaccess", "x");
    // A folder where a file belongs.
    job.source.write("platz", "Datei");
    job.remote.mkdir(&join_remote(&root, "platz")).unwrap();
    put(&job.remote, "platz/x", "x");
    let goal = target(&job.server, &job.profile);
    let mut manifest = job.store.load_manifest(&goal).unwrap();
    let scan = job.scan();
    let plan = plan_replace(&job.profile, &job.server, &[], &scan, &manifest, &job.remote, &Runner::default(), &mut |_| {}).unwrap();
    println!("  plan: {:?}", plan.counts);
    let none = BTreeSet::new();
    let x = Execution { plan: &plan, selected: &none, profile: &job.profile, server: &job.server, source: job.source.path(), scan: &scan, run_id: "ersetzen" };
    let name = root.rsplit('/').next().unwrap();
    let outcome = execute_replace(&x, name, &job.remote, &mut manifest, &mut |m| job.store.save_manifest(&goal, m), &Runner::default(), &mut |_| {}).unwrap();
    println!("  execute: {:?}, {} uploaded, {} deleted, error {:?}", outcome.outcome, outcome.uploaded.len(), outcome.deleted, outcome.error);
    assert_eq!((outcome.outcome, outcome.error.as_deref(), outcome.uploaded.len()), (RunOutcome::Ok, None, 10));
    let mut on_server = server_files(&job.remote, &root);
    for (path, data) in [("admin/config.php", "nur auf dem Server"), ("admin/x.txt", "Serverstand")] {
        assert_eq!(on_server.remove(path).as_deref(), Some(data.as_bytes()), "protected");
    }
    assert_same(&on_server, &job.local_files());
    let folders: Vec<String> = job.remote.list_dir(&root).unwrap().unwrap().into_iter().filter(|e| e.kind == RemoteKind::Dir).map(|e| e.name).collect();
    assert_eq!(folders.iter().map(String::as_str).collect::<BTreeSet<_>>(), BTreeSet::from([".well-known", "admin", "assets", "portal"]));
    let (plan, ..) = job.compare();
    assert_eq!(plan.counts, Counts { unchanged: 10, remote_only: 1, ..Counts::default() });

    // Informational: plain SFTP v3 servers (OpenSSH) refuse this, so replacing a file there goes
    // through the remove-then-rename fallback of `execute`.
    let (from, to) = (join_remote(&root, "probe-a"), join_remote(&root, "probe-b"));
    job.remote.write(&from, &mut "a".as_bytes()).unwrap();
    job.remote.write(&to, &mut "b".as_bytes()).unwrap();
    println!("Umbenennen auf vorhandene Datei: {:?}", job.remote.rename(&from, &to, true).map_err(|e| e.to_string()));
    job.remote.remove_file(&from).unwrap();
    job.remote.remove_file(&to).unwrap();
    println!("OK, Serverordner: {root}");
}
