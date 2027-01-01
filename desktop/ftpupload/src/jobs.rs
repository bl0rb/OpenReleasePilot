//! The running operations: comparing a profile with its server, uploading the shown plan and
//! checking the upload. One at a time, each on its own thread; `phase` says which.

use crate::{changed, emit_to_visible, with_model, LastRun, PendingHostKey, Phase, Shared};
use openreleasepilot_core::config::AuthKind;
use openreleasepilot_core::paths::expand_home;
use openreleasepilot_core::secrets;
use openreleasepilot_core::sftp::{self, ConnectError, Connection};
use openreleasepilot_core::shell::Runner;
use openreleasepilot_core::upload::execute::{check_request, execute, verify_sizes, Execution};
use openreleasepilot_core::upload::history::{CheckResult, HistoryEntry, RunOutcome};
use openreleasepilot_core::upload::model::{new_id, target, validate_profile, validate_server, AppConfig, Profile, Server};
use openreleasepilot_core::upload::plan::{compare, Plan};
use openreleasepilot_core::upload::replace::{execute_replace, nested_targets, plan_replace};
use openreleasepilot_core::upload::rules::Exclusions;
use openreleasepilot_core::upload::scan::{scan, Progress, Scan};
use openreleasepilot_core::upload::store::Store;
use openreleasepilot_core::upload::now;
use openreleasepilot_core::verify;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const BUSY: &str = "Es läuft bereits ein Vorgang.";
const OUTDATED: &str = "Der Plan ist nicht mehr aktuell. Bitte neu vergleichen.";

/// What an operation works with, copied when it starts: the settings cannot change while it runs.
struct Job {
    app: AppHandle,
    store: Arc<Store>,
    profile: Profile,
    server: Server,
    runner: Arc<Runner>,
    reporter: Reporter,
}

/// Keeps the progress in the model and tells the window at most every 100 ms.
struct Reporter {
    app: AppHandle,
    sent: Mutex<Option<(Instant, &'static str)>>,
}

impl Reporter {
    fn new(app: AppHandle) -> Self {
        Self { app, sent: Mutex::new(None) }
    }

    fn report(&self, progress: Progress) {
        with_model(&self.app, |m| m.progress = Some(progress.clone()));
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        // The first and the last event of a phase always go out.
        let due = match *sent {
            Some((at, phase)) => phase != progress.phase || progress.done >= progress.total || at.elapsed() >= Duration::from_millis(100),
            None => true,
        };
        if due {
            *sent = Some((Instant::now(), progress.phase));
            emit_to_visible(&self.app, "progress", progress);
        }
    }
}

/// Returns to `idle` when an operation ends, also when it panics.
struct PhaseGuard(AppHandle);

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        with_model(&self.0, |m| {
            m.phase = Phase::Idle;
            m.runner = None;
            m.progress = None;
            m.active_profile_id = None;
            if std::thread::panicking() {
                m.error = Some("Interner Fehler; der Vorgang wurde abgebrochen.".into());
            }
        });
        changed(&self.0);
    }
}

fn set_phase(job: &Job, phase: Phase) {
    with_model(&job.app, |m| {
        m.phase = phase;
        m.progress = None;
    });
    changed(&job.app);
}

/// Checks that nothing runs and marks the app busy, both under the same lock. `take` picks up
/// what the operation needs; if it fails, nothing starts.
fn begin<T>(
    app: &AppHandle,
    phase: Phase,
    take: impl FnOnce(&mut crate::Model) -> Result<(String, T), String>,
) -> Result<(Job, T), String> {
    let shared = app.state::<Shared>();
    let _edit = shared.edit.lock().unwrap_or_else(|e| e.into_inner());
    let started = with_model(app, |m| {
        if m.phase != Phase::Idle || m.installing_update {
            return Err(BUSY.to_owned());
        }
        if let Some(error) = &m.config_error {
            return Err(error.clone());
        }
        let (profile_id, taken) = take(m)?;
        let profile = m.config.profile(&profile_id).cloned().ok_or("Dieses Profil gibt es nicht mehr.")?;
        let server = m.config.server(&profile.server_id).cloned().ok_or("Der Server des Profils fehlt.")?;
        let runner = Arc::new(Runner::default());
        m.phase = phase;
        m.runner = Some(runner.clone());
        m.progress = None;
        m.active_profile_id = Some(profile_id);
        m.pending_host_key = None;
        m.notice = None;
        m.error = None;
        let job = Job { app: app.clone(), store: m.store.clone(), profile, server, runner, reporter: Reporter::new(app.clone()) };
        Ok((job, taken))
    })?;
    changed(app);
    Ok(started)
}

/// Runs `work` on its own thread and shows how it ended.
fn spawn(job: Job, work: impl FnOnce(&Job) -> Result<(), String> + Send + 'static) {
    std::thread::spawn(move || {
        let guard = PhaseGuard(job.app.clone());
        if let Err(message) = work(&job) {
            with_model(&job.app, |m| {
                // Only what the cancel itself caused is a mere notice.
                if job.runner.is_cancelled() && message.contains("Abgebrochen") {
                    m.notice = Some("Abgebrochen".into());
                } else {
                    m.error = Some(message);
                }
            });
        }
        drop(guard);
    });
}

pub fn start_compare(app: &AppHandle, profile_id: String) -> Result<(), String> {
    let (job, ()) = begin(app, Phase::Comparing, |m| {
        m.plan = None;
        Ok((profile_id, ()))
    })?;
    spawn(job, |job| run_compare(job, false));
    Ok(())
}

/// Plans "delete everything and upload again"; like comparing it only reads on the server.
pub fn start_plan_replace(app: &AppHandle, profile_id: String) -> Result<(), String> {
    let (job, ()) = begin(app, Phase::Comparing, |m| {
        m.plan = None;
        Ok((profile_id, ()))
    })?;
    spawn(job, |job| run_compare(job, true));
    Ok(())
}

pub fn start_execute(app: &AppHandle, plan_id: &str, selected: Vec<String>) -> Result<(), String> {
    let (job, plan) = begin(app, Phase::Executing, |m| {
        // The plan is used up by starting it.
        let plan = m.plan.take_if(|p| p.id == plan_id && p.replace.is_none()).ok_or(OUTDATED)?;
        Ok((plan.profile_id.clone(), plan))
    })?;
    let selected: BTreeSet<String> = selected.into_iter().collect();
    spawn(job, move |job| run_execute(job, &plan, &selected, None));
    Ok(())
}

/// Runs a plan of `start_plan_replace`; `confirmation` is the folder name the user typed.
pub fn start_replace(app: &AppHandle, plan_id: &str, confirmation: String) -> Result<(), String> {
    let (job, plan) = begin(app, Phase::Executing, |m| {
        let plan = m.plan.take_if(|p| p.id == plan_id && p.replace.is_some()).ok_or(OUTDATED)?;
        Ok((plan.profile_id.clone(), plan))
    })?;
    spawn(job, move |job| run_execute(job, &plan, &BTreeSet::new(), Some(&confirmation)));
    Ok(())
}

/// Opens the connection of `server`; a password login needs the stored password.
fn connect(server: &Server) -> Result<Result<Connection, ConnectError>, String> {
    let secret = if server.secret_saved { secrets::load(&server.secret_account()) } else { None };
    if server.auth == AuthKind::Password && secret.is_none() {
        return Err(format!("Für den Server „{}“ ist kein Passwort gespeichert. Bitte beim Server eingeben.", server.name));
    }
    Ok(sftp::open(server, secret.as_deref()))
}

/// `connect`, asking the user to confirm the key of a server not trusted yet.
fn connect_trusted(job: &Job) -> Result<Connection, String> {
    connect(&job.server)?.map_err(|e| match e {
        ConnectError::UnknownHostKey(fingerprint) => {
            with_model(&job.app, |m| m.pending_host_key = Some(PendingHostKey { server_id: job.server.id.clone(), fingerprint }));
            "Server-Schlüssel bestätigen, dann erneut vergleichen".to_owned()
        }
        other => other.to_string(),
    })
}

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn scan_source(job: &Job, source: &Path) -> Result<Scan, String> {
    let exclusions = Exclusions::new(&job.profile.exclude).map_err(text)?;
    scan(source, &exclusions, &job.runner, &mut |p| job.reporter.report(p)).map_err(text)
}

fn source_of(profile: &Profile) -> Result<PathBuf, String> {
    match profile.source_dir.trim() {
        "" => Err("Wähle zuerst den Quellordner.".into()),
        dir => Ok(expand_home(dir)),
    }
}

fn run_compare(job: &Job, replace: bool) -> Result<(), String> {
    let source = source_of(&job.profile)?;
    let config: AppConfig = with_model(&job.app, |m| m.config.clone());
    validate_server(&job.server, &config.servers).map_err(text)?;
    validate_profile(&job.profile, &config).map_err(text)?;
    let connection = connect_trusted(job)?;
    let scanned = scan_source(job, &source)?;
    let goal = target(&job.server, &job.profile);
    let mut manifest = job.store.load_manifest(&goal).map_err(text)?;
    if replace {
        let nested = nested_targets(&config, &job.profile);
        let plan = plan_replace(&job.profile, &job.server, &nested, &scanned, &manifest, &connection, &job.runner, &mut |p| job.reporter.report(p))
            .map_err(text)?;
        with_model(&job.app, |m| m.plan = Some(plan));
        return Ok(());
    }
    let before = manifest.clone();
    let plan = compare(&job.profile, &job.server, &source, &scanned, &mut manifest, &connection, &job.runner, &mut |p| job.reporter.report(p))
        .map_err(text)?;
    if manifest != before {
        job.store.save_manifest(&goal, &manifest).map_err(text)?;
    }
    with_model(&job.app, |m| m.plan = Some(plan));
    Ok(())
}

/// Stores the run and shows it; a history that cannot be written is reported.
fn record(job: &Job, entry: &HistoryEntry) {
    let saved = job.store.record_history(&job.profile.id, entry.clone());
    with_model(&job.app, |m| {
        m.last_run = Some(LastRun { profile_id: job.profile.id.clone(), entry: entry.clone() });
        if let Err(e) = saved {
            m.error = Some(format!("Verlauf nicht gespeichert: {e:#}"));
        }
    });
    changed(&job.app);
}

/// With `replace`, the typed confirmation, everything else in the target folder gets deleted.
fn run_execute(job: &Job, plan: &Plan, selected: &BTreeSet<String>, replace: Option<&str>) -> Result<(), String> {
    let started_at = now();
    let source = source_of(&job.profile)?;
    let goal = target(&job.server, &job.profile);
    let mut manifest = job.store.load_manifest(&goal).map_err(text)?;
    let scanned = scan_source(job, &source)?;
    let run_id = new_id("run");
    let execution =
        Execution { plan, selected, profile: &job.profile, server: &job.server, source: &source, scan: &scanned, run_id: &run_id };
    // Before connecting: an outdated plan needs no server.
    if replace.is_none() {
        check_request(&execution, &manifest).map_err(text)?;
    }
    let connection = connect_trusted(job)?;
    let save = &mut |m: &_| job.store.save_manifest(&goal, m);
    let report = &mut |p| job.reporter.report(p);
    let outcome = match replace {
        Some(confirmation) => execute_replace(&execution, confirmation, &connection, &mut manifest, save, &job.runner, report),
        None => execute(&execution, &connection, &mut manifest, save, &job.runner, report),
    }
    .map_err(text)?;
    drop(connection);

    let mut entry = HistoryEntry {
        run_id: run_id.clone(),
        started_at,
        finished_at: now(),
        target: goal.clone(),
        outcome: outcome.outcome,
        uploaded: outcome.uploaded.len(),
        deleted: outcome.deleted,
        unchanged: outcome.unchanged,
        bytes: outcome.bytes,
        error: outcome.error,
        check: None,
        replaced: replace.is_some(),
    };
    record(job, &entry);
    if entry.outcome == RunOutcome::Ok && !outcome.uploaded.is_empty() {
        set_phase(job, Phase::Verifying);
        entry.check = Some(check(job, &goal.remote_dir, &outcome.uploaded, &scanned));
        entry.finished_at = now();
        record(job, &entry);
    }
    Ok(())
}

/// Sizes over SFTP and, with a public URL, the bytes the web server delivers; only of the files
/// uploaded in this run.
fn check(job: &Job, root: &str, uploaded: &[(String, u64)], scanned: &Scan) -> CheckResult {
    let mut result = CheckResult::default();
    match connect(&job.server).and_then(|c| c.map_err(|e| e.to_string())) {
        Ok(connection) => {
            let (checked, problems) = verify_sizes(&connection, root, uploaded, &job.runner, &mut |p| job.reporter.report(p));
            result.sftp_checked = checked;
            result.sftp_problems = problems;
        }
        Err(e) => result.error = Some(e),
    }
    let url = job.profile.public_url.trim();
    if !url.is_empty() && !job.runner.is_cancelled() {
        let files: Vec<verify::Expected> = uploaded
            .iter()
            .filter_map(|(path, _)| scanned.files.get(path).map(|f| verify::Expected { path: path.clone(), sha256: f.sha256.clone(), size: f.size }))
            .collect();
        result.http = Some(verify::compare_files(url, &files, &job.runner, |done, total| {
            job.reporter.report(Progress { phase: "checkHttp", done, total, path: String::new() })
        }));
    }
    result.cancelled = job.runner.is_cancelled();
    result
}
