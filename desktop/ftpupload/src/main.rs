// No console window next to the app on Windows (release builds).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! OpenFTPUpload: finished local folders to web servers by SFTP. Servers and profiles, a
//! comparison that writes nothing, then exactly the shown plan. It never builds, commits or
//! changes local files.

mod jobs;

use openreleasepilot_core::config::{self, AuthKind};
use openreleasepilot_core::paths;
use openreleasepilot_core::secrets;
use openreleasepilot_core::sftp::{self, ConnectError};
use openreleasepilot_core::shell::Runner;
use openreleasepilot_core::tokens;
use openreleasepilot_core::update::{self, ReleaseInfo};
use openreleasepilot_core::upload::history::HistoryEntry;
use openreleasepilot_core::upload::model::{new_id, target, validate_profile, validate_server, AppConfig, Profile, Server, DEFAULT_EXCLUDE};
use openreleasepilot_core::upload::plan::Plan;
use openreleasepilot_core::upload::remote::RemoteFs;
use openreleasepilot_core::upload::rules::normalize_remote_dir;
use openreleasepilot_core::upload::scan::Progress;
use openreleasepilot_core::upload::store::{migrate, Store};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_opener::OpenerExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Comparing,
    Executing,
    Verifying,
}

/// The newest run since the app started.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    pub profile_id: String,
    pub entry: HistoryEntry,
}

/// A server key the user has to confirm before the first connection.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingHostKey {
    pub server_id: String,
    pub fingerprint: String,
}

pub struct Model {
    pub store: Arc<Store>,
    pub config: AppConfig,
    /// The settings could not be read or taken over; nothing gets saved then.
    pub config_error: Option<String>,
    pub phase: Phase,
    pub active_profile_id: Option<String>,
    /// Cancels the running operation.
    pub runner: Option<Arc<Runner>>,
    pub progress: Option<Progress>,
    /// Result of the last comparison, until it is run or outdated.
    pub plan: Option<Plan>,
    pub last_run: Option<LastRun>,
    pub pending_host_key: Option<PendingHostKey>,
    /// Newer version of the app itself, found by the update check.
    pub available_update: Option<ReleaseInfo>,
    pub checking_update: bool,
    pub installing_update: bool,
    pub notice: Option<String>,
    pub error: Option<String>,
}

impl Model {
    /// Reads the settings; on the first start takes them over from the folders in `old_dirs`.
    fn load(store: Store, old_dirs: &[std::path::PathBuf]) -> Self {
        let loaded = store.load_config().and_then(|config| match config {
            Some(config) => Ok((config, None)),
            None => Ok(migrate(&store, old_dirs)?.map(|m| (m.config, m.warning)).unwrap_or_default()),
        });
        let (config, config_error, error) = match loaded {
            Ok((config, warning)) => (config, None, warning),
            Err(e) => (AppConfig::default(), Some(format!("Einstellungen nicht lesbar, Speichern ist gesperrt: {e:#}")), None),
        };
        Self {
            store: Arc::new(store),
            config,
            config_error,
            phase: Phase::Idle,
            active_profile_id: None,
            runner: None,
            progress: None,
            plan: None,
            last_run: None,
            pending_host_key: None,
            available_update: None,
            checking_update: false,
            installing_update: false,
            notice: None,
            error,
        }
    }
}

pub struct Shared {
    model: Mutex<Model>,
    /// Held while settings change and while an operation starts, so neither happens during the
    /// other. Never taken while `model` is locked.
    pub edit: Mutex<()>,
}

pub fn with_model<T>(app: &AppHandle, f: impl FnOnce(&mut Model) -> T) -> T {
    let shared = app.state::<Shared>();
    let mut model = shared.model.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut model)
}

/// Tells the window to fetch a new view.
pub fn changed(app: &AppHandle) {
    emit_to_visible(app, "changed", ());
}

/// Sends an event to the open windows only. A window waiting hidden in the tray is left alone:
/// after an event, WebKit keeps a hidden window on the display link for good, which costs CPU
/// with nothing to see. The window catches up when it becomes visible again.
///
/// Posted to the main thread without waiting for it: while quitting, the main thread waits for the
/// upload to end, which must not in turn wait for the main thread.
pub fn emit_to_visible(app: &AppHandle, event: &'static str, payload: impl Serialize + Clone + Send + 'static) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        for (label, window) in handle.webview_windows() {
            if window.is_visible().unwrap_or(false) {
                let _ = handle.emit_to(label.as_str(), event, payload.clone());
            }
        }
    });
}

fn uploading(app: &AppHandle) -> Option<Arc<Runner>> {
    with_model(app, |m| m.runner.clone().filter(|_| m.phase == Phase::Executing))
}

/// Cancels a running upload and waits until it has saved its record and history. Quitting in the
/// middle would lose them, or even leave a file removed that was about to be replaced.
fn stop_upload(app: &AppHandle) {
    let Some(runner) = uploading(app) else { return };
    runner.cancel();
    let since = Instant::now();
    while uploading(app).is_some() && since.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Closing the window during an upload asks first.
fn confirm_close(window: &tauri::Window, api: &tauri::CloseRequestApi) {
    let app = window.app_handle().clone();
    if uploading(&app).is_none() {
        return;
    }
    api.prevent_close();
    app.dialog()
        .message("Ein Upload läuft. Soll er abgebrochen und die App beendet werden?")
        .title("Upload abbrechen?")
        .parent(window)
        .buttons(MessageDialogButtons::OkCancelCustom("Abbrechen und beenden".into(), "Weiter hochladen".into()))
        .show(move |quit| {
            if quit {
                std::thread::spawn(move || {
                    stop_upload(&app);
                    app.exit(0);
                });
            }
        });
}

static VIBRANCY: AtomicBool = AtomicBool::new(false);

/// Puts the system's translucent material behind the window: vibrancy on macOS, Mica on Windows 11.
/// False where it is not available (Windows 10, Linux); the page then paints its own background.
fn apply_window_material(window: &tauri::WebviewWindow) -> bool {
    use window_vibrancy::{NSVisualEffectMaterial, NSVisualEffectState};
    if cfg!(windows) {
        window_vibrancy::apply_mica(window, None).is_ok()
    } else {
        window_vibrancy::apply_vibrancy(window, NSVisualEffectMaterial::Sidebar, Some(NSVisualEffectState::FollowsWindowActiveState), None).is_ok()
    }
}

/// Runs blocking work (files, network, dialogs) off the main thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tauri::async_runtime::spawn_blocking(f).await.expect("background task panicked")
}

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// MARK: View

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanSummary {
    id: String,
    profile_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    version: String,
    /// Debug build: no update check.
    dev_build: bool,
    /// `macos`, `windows` or `linux`.
    platform: &'static str,
    /// The system material shows behind the window; the page leaves its sidebar transparent.
    vibrancy: bool,
    config: AppConfig,
    config_error: Option<String>,
    default_exclude: &'static [&'static str],
    phase: Phase,
    running: bool,
    active_profile_id: Option<String>,
    progress: Option<Progress>,
    plan: Option<PlanSummary>,
    last_run: Option<LastRun>,
    pending_host_key: Option<PendingHostKey>,
    available_update: Option<ReleaseInfo>,
    checking_update: bool,
    installing_update: bool,
    notice: Option<String>,
    error: Option<String>,
}

#[tauri::command]
fn get_view(app: AppHandle) -> View {
    let version = app.package_info().version.to_string();
    with_model(&app, |m| View {
        version,
        dev_build: cfg!(debug_assertions),
        platform: std::env::consts::OS,
        vibrancy: VIBRANCY.load(Ordering::Relaxed),
        config: m.config.clone(),
        config_error: m.config_error.clone(),
        default_exclude: DEFAULT_EXCLUDE,
        phase: m.phase,
        running: m.phase != Phase::Idle,
        active_profile_id: m.active_profile_id.clone(),
        progress: m.progress.clone(),
        plan: m.plan.as_ref().map(|p| PlanSummary { id: p.id.clone(), profile_id: p.profile_id.clone() }),
        last_run: m.last_run.clone(),
        pending_host_key: m.pending_host_key.clone(),
        available_update: m.available_update.clone(),
        checking_update: m.checking_update,
        installing_update: m.installing_update,
        notice: m.notice.clone(),
        error: m.error.clone(),
    })
}

#[tauri::command]
fn get_plan(app: AppHandle) -> Option<Plan> {
    with_model(&app, |m| m.plan.clone())
}

#[tauri::command]
async fn get_history(app: AppHandle, profile_id: String) -> Result<Vec<HistoryEntry>, String> {
    blocking(move || with_model(&app, |m| m.store.clone()).load_history(&profile_id).map_err(text)).await
}

// MARK: Settings

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ServerInput {
    /// Empty for a new server.
    id: String,
    name: String,
    host: String,
    port: u16,
    user: String,
    auth: AuthKind,
    key_path: String,
    /// New password or passphrase; empty keeps the stored one.
    secret: String,
    /// A server key the user confirmed in the dialog; saved with the rest.
    host_key: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum SaveResult {
    Saved { id: String },
    ConfirmTargetChange { message: String },
}

/// The server `input` makes of `current`, without saving anything or touching the keychain.
fn server_from_input(current: Option<&Server>, input: &ServerInput) -> Server {
    let mut next = current.cloned().unwrap_or_else(|| Server { id: new_id("server"), ..Server::default() });
    let previous_account = next.secret_account();
    let host_changed = next.host.trim() != input.host.trim() || next.port != input.port;
    next.name = input.name.trim().to_owned();
    next.host = input.host.trim().to_owned();
    next.port = if input.port == 0 { 22 } else { input.port };
    next.user = input.user.trim().to_owned();
    next.auth = input.auth.clone();
    next.key_path = input.key_path.trim().to_owned();
    // A key passphrase must never be sent to the server as a password, nor the other way round.
    if current.is_some_and(|c| c.auth != next.auth) && input.secret.is_empty() {
        next.secret_saved = false;
    }
    if host_changed {
        // Another server needs its own confirmed host key.
        next.host_key.clear();
    }
    if !input.host_key.trim().is_empty() {
        next.host_key = input.host_key.trim().to_owned();
    }
    if next.secret_account() != previous_account && input.secret.is_empty() {
        // The keychain entry belongs to the old user/host; ask for the password again.
        next.secret_saved = false;
    }
    next
}

fn confirm_message(from: &str, to: &str) -> String {
    format!(
        "Das Ziel ändert sich von {from} nach {to}. Der bisherige Upload-Stand bleibt gespeichert, gilt aber nicht für das \
         neue Ziel: Dort wird neu verglichen und nichts gelöscht, was nicht dort hochgeladen wurde."
    )
}

fn account_text(server: &Server) -> String {
    format!("{}@{}:{}", server.user, server.host, server.port)
}

fn target_text(server: &Server, profile: &Profile) -> String {
    let t = target(server, profile);
    format!("{}@{}:{} {}", t.user, t.host, t.port, t.remote_dir)
}

struct ServerChange {
    next: AppConfig,
    server: Server,
    /// Keychain account the server no longer uses.
    old_account: Option<String>,
    /// Set when a profile would upload somewhere else: the user has to agree first.
    target_message: Option<String>,
}

fn server_change(config: &AppConfig, input: &ServerInput) -> Result<ServerChange, String> {
    let current = match input.id.as_str() {
        "" => None,
        id => Some(config.server(id).ok_or("Diesen Server gibt es nicht mehr.")?),
    };
    let server = server_from_input(current, input);
    validate_server(&server, &config.servers).map_err(text)?;
    let used = config.profiles.iter().any(|p| p.server_id == server.id);
    let moved = current.filter(|old| used && (old.host.trim() != server.host || old.port != server.port || old.user.trim() != server.user));
    let target_message = moved.map(|old| confirm_message(&account_text(old), &account_text(&server)));
    // The stored secret goes when nothing may use it any more.
    let old_account = current
        .filter(|old| old.secret_account() != server.secret_account() || (old.auth != server.auth && input.secret.is_empty()))
        .map(Server::secret_account);
    let mut next = config.clone();
    match next.servers.iter_mut().find(|s| s.id == server.id) {
        Some(existing) => *existing = server.clone(),
        None => next.servers.push(server.clone()),
    }
    Ok(ServerChange { next, server, old_account, target_message })
}

struct ProfileChange {
    next: AppConfig,
    id: String,
    target_message: Option<String>,
}

fn lines(values: &[String]) -> Vec<String> {
    values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()).map(str::to_owned).collect()
}

fn profile_change(config: &AppConfig, mut profile: Profile) -> Result<ProfileChange, String> {
    let current = match profile.id.as_str() {
        "" => None,
        id => Some(config.profile(id).ok_or("Dieses Profil gibt es nicht mehr.")?),
    };
    if current.is_none() {
        profile.id = new_id("profile");
    }
    profile.name = profile.name.trim().to_owned();
    profile.source_dir = profile.source_dir.trim().to_owned();
    profile.remote_dir = normalize_remote_dir(&profile.remote_dir).map_err(text)?;
    profile.public_url = profile.public_url.trim().to_owned();
    profile.exclude = lines(&profile.exclude);
    profile.protect = lines(&profile.protect);
    validate_profile(&profile, config).map_err(text)?;
    if !profile.source_dir.starts_with("~/") && !Path::new(&profile.source_dir).is_absolute() {
        return Err("Der Quellordner muss ein vollständiger Pfad sein.".into());
    }
    let target_message = current.and_then(|old| {
        let old_server = config.server(&old.server_id)?;
        let server = config.server(&profile.server_id)?;
        (target(old_server, old) != target(server, &profile))
            .then(|| confirm_message(&target_text(old_server, old), &target_text(server, &profile)))
    });
    let id = profile.id.clone();
    let mut next = config.clone();
    match next.profiles.iter_mut().find(|p| p.id == id) {
        Some(existing) => *existing = profile,
        None => next.profiles.push(profile),
    }
    Ok(ProfileChange { next, id, target_message })
}

/// Runs one change of the settings: only while nothing runs and the settings were readable.
/// `f` gets the current ones, saves what it changes and returns them. A changed server or
/// profile makes the shown plan worthless.
fn edit<T>(app: &AppHandle, f: impl FnOnce(&AppConfig, &Store) -> Result<(Option<AppConfig>, T), String>) -> Result<T, String> {
    let shared = app.state::<Shared>();
    let _edit = shared.edit.lock().unwrap_or_else(|e| e.into_inner());
    let (config, store) = with_model(app, |m| {
        if m.phase != Phase::Idle {
            return Err("Es läuft bereits ein Vorgang.".to_owned());
        }
        match &m.config_error {
            Some(error) => Err(error.clone()),
            None => Ok((m.config.clone(), m.store.clone())),
        }
    })?;
    let (next, result) = f(&config, &store)?;
    if let Some(next) = next {
        let uploads = |c: &AppConfig| serde_json::to_value((&c.servers, &c.profiles)).ok();
        let outdated = uploads(&config) != uploads(&next);
        with_model(app, |m| {
            m.config = next;
            if outdated {
                m.plan = None;
                m.pending_host_key = None;
            }
        });
        changed(app);
    }
    Ok(result)
}

fn save(store: &Store, next: AppConfig) -> Result<Option<AppConfig>, String> {
    store.save_config(&next).map_err(text)?;
    Ok(Some(next))
}

/// Removes a keychain entry nothing refers to any more; the settings are saved already, so a
/// failure is only reported.
fn remove_secret(app: &AppHandle, account: &str) {
    if let Err(e) = secrets::remove(account) {
        with_model(app, |m| m.error = Some(text(e)));
        changed(app);
    }
}

#[tauri::command]
async fn save_server(app: AppHandle, input: ServerInput, confirm_target_change: bool) -> Result<SaveResult, String> {
    blocking(move || {
        let (result, old_account) = edit(&app, |config, store| {
            let mut change = server_change(config, &input)?;
            if let Some(message) = change.target_message.take().filter(|_| !confirm_target_change) {
                return Ok((None, (SaveResult::ConfirmTargetChange { message }, None)));
            }
            if !input.secret.is_empty() {
                secrets::store(&change.server.secret_account(), &input.secret).map_err(text)?;
                if let Some(server) = change.next.servers.iter_mut().find(|s| s.id == change.server.id) {
                    server.secret_saved = true;
                }
            }
            Ok((save(store, change.next)?, (SaveResult::Saved { id: change.server.id }, change.old_account)))
        })?;
        if let Some(account) = old_account {
            remove_secret(&app, &account);
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
async fn delete_server(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || {
        let account = edit(&app, |config, store| {
            if let Some(profile) = config.profiles.iter().find(|p| p.server_id == id) {
                return Err(format!("Der Server wird noch vom Profil „{}“ benutzt.", profile.name));
            }
            let account = config.server(&id).ok_or("Diesen Server gibt es nicht mehr.")?.secret_account();
            let mut next = config.clone();
            next.servers.retain(|s| s.id != id);
            Ok((save(store, next)?, account))
        })?;
        remove_secret(&app, &account);
        Ok(())
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum ConnectionTest {
    Connected { message: String },
    /// The server is not trusted yet: the dialog shows its key; trusted, it goes along with the next test and save.
    UnknownHostKey { fingerprint: String },
}

/// The first names of the login folder, to recognise the server.
fn preview(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let shown: Vec<&str> = names.iter().take(8).map(String::as_str).collect();
    format!(": {}{}", shown.join(", "), if names.len() > shown.len() { " …" } else { "" })
}

/// Connects once with the dialog's entries and lists the login folder. Saves nothing:
/// only "Sichern" does.
#[tauri::command]
async fn test_server(app: AppHandle, input: ServerInput) -> Result<ConnectionTest, String> {
    blocking(move || {
        let config = with_model(&app, |m| m.config.clone());
        let server = server_from_input(config.server(&input.id), &input);
        // The name does not matter for a test.
        validate_server(&Server { name: "Test".into(), ..server.clone() }, &[]).map_err(text)?;
        let secret = if !input.secret.is_empty() {
            Some(input.secret.clone())
        } else if server.secret_saved {
            secrets::load(&server.secret_account())
        } else {
            None
        };
        match sftp::open(&server, secret.as_deref()) {
            Ok(connection) => {
                let entries = connection.list_dir(".").map_err(text)?.ok_or("Anmeldeordner nicht lesbar")?;
                let mut names: Vec<String> = entries
                    .into_iter()
                    .filter(|e| !matches!(e.name.as_str(), "." | ".."))
                    .map(|e| if e.kind == openreleasepilot_core::upload::remote::RemoteKind::Dir { format!("{}/", e.name) } else { e.name })
                    .collect();
                names.sort();
                Ok(ConnectionTest::Connected {
                    message: format!("Verbunden. Anmeldeordner enthält {} Einträge{}", names.len(), preview(&names)),
                })
            }
            Err(ConnectError::UnknownHostKey(fingerprint)) => Ok(ConnectionTest::UnknownHostKey { fingerprint }),
            Err(e) => Err(e.to_string()),
        }
    })
    .await
}

/// Trusts the key the last comparison was stopped for, and no other one.
#[tauri::command]
async fn trust_host_key(app: AppHandle, server_id: String, fingerprint: String) -> Result<(), String> {
    blocking(move || {
        let pending = with_model(&app, |m| m.pending_host_key.clone());
        if !pending.is_some_and(|p| p.server_id == server_id && p.fingerprint == fingerprint) {
            return Err("Dieser Server-Schlüssel steht nicht zur Bestätigung an.".into());
        }
        edit(&app, |config, store| {
            let mut next = config.clone();
            let server = next.servers.iter_mut().find(|s| s.id == server_id).ok_or("Diesen Server gibt es nicht mehr.")?;
            server.host_key = fingerprint;
            Ok((save(store, next)?, ()))
        })?;
        // The message that asked for this is done with.
        with_model(&app, |m| {
            m.error = None;
            m.notice = Some("Server-Schlüssel gespeichert. Jetzt erneut vergleichen.".into());
        });
        changed(&app);
        Ok(())
    })
    .await
}

#[tauri::command]
fn reject_host_key(app: AppHandle) {
    with_model(&app, |m| m.pending_host_key = None);
    changed(&app);
}

#[tauri::command]
async fn forget_secret(app: AppHandle, server_id: String) -> Result<(), String> {
    blocking(move || {
        edit(&app, |config, store| {
            let mut next = config.clone();
            let server = next.servers.iter_mut().find(|s| s.id == server_id).ok_or("Diesen Server gibt es nicht mehr.")?;
            secrets::remove(&server.secret_account()).map_err(text)?;
            server.secret_saved = false;
            Ok((save(store, next)?, ()))
        })
    })
    .await
}

#[tauri::command]
async fn save_profile(app: AppHandle, input: Profile, confirm_target_change: bool) -> Result<SaveResult, String> {
    blocking(move || {
        edit(&app, |config, store| {
            let change = profile_change(config, input)?;
            if let Some(message) = change.target_message.filter(|_| !confirm_target_change) {
                return Ok((None, SaveResult::ConfirmTargetChange { message }));
            }
            Ok((save(store, change.next)?, SaveResult::Saved { id: change.id }))
        })
    })
    .await
}

/// Removes a profile and its history. The upload manifest of its target stays.
#[tauri::command]
async fn delete_profile(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || {
        edit(&app, |config, store| {
            config.profile(&id).ok_or("Dieses Profil gibt es nicht mehr.")?;
            let mut next = config.clone();
            next.profiles.retain(|p| p.id != id);
            Ok((save(store, next)?, ()))
        })?;
        with_model(&app, |m| {
            if m.last_run.as_ref().is_some_and(|r| r.profile_id == id) {
                m.last_run = None;
            }
        });
        with_model(&app, |m| m.store.clone()).delete_history(&id).map_err(text)
    })
    .await
}

#[tauri::command]
async fn set_update_check(app: AppHandle, enabled: bool) -> Result<(), String> {
    blocking(move || {
        edit(&app, |config, store| {
            let mut next = config.clone();
            next.no_update_check = !enabled;
            Ok((save(store, next)?, ()))
        })
    })
    .await
}

// MARK: Operations

#[tauri::command]
async fn compare(app: AppHandle, profile_id: String) -> Result<(), String> {
    blocking(move || jobs::start_compare(&app, profile_id)).await
}

#[tauri::command]
async fn execute(app: AppHandle, plan_id: String, selected: Vec<String>) -> Result<(), String> {
    blocking(move || jobs::start_execute(&app, &plan_id, selected)).await
}

#[tauri::command]
async fn plan_replace(app: AppHandle, profile_id: String) -> Result<(), String> {
    blocking(move || jobs::start_plan_replace(&app, profile_id)).await
}

#[tauri::command]
async fn replace(app: AppHandle, plan_id: String, confirmation: String) -> Result<(), String> {
    blocking(move || jobs::start_replace(&app, &plan_id, confirmation)).await
}

#[tauri::command]
fn discard_plan(app: AppHandle) {
    with_model(&app, |m| m.plan = None);
    changed(&app);
}

#[tauri::command]
fn cancel(app: AppHandle) {
    if let Some(runner) = with_model(&app, |m| m.runner.clone()) {
        runner.cancel();
    }
}

// MARK: Dialogs and links

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    blocking(move || app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())).await
}

#[tauri::command]
async fn pick_file(app: AppHandle) -> Option<String> {
    blocking(move || app.dialog().file().blocking_pick_file().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())).await
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Nur http(s)-Adressen".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// MARK: App updates

/// Looks for a newer release of the app. Betas count when asked for or when a beta is installed.
/// A check at start stays silent unless it finds something.
fn check_updates(app: &AppHandle, beta: bool, user_initiated: bool) {
    let version = app.package_info().version.to_string();
    if cfg!(debug_assertions) {
        if user_initiated {
            with_model(app, |m| m.notice = Some("Entwicklungsversion – keine Update-Prüfung.".into()));
            changed(app);
        }
        return;
    }
    with_model(app, |m| m.checking_update = true);
    changed(app);
    let result = update::latest_release(beta || update::is_prerelease(&version));
    with_model(app, |m| {
        m.checking_update = false;
        match result {
            Ok(Some(release)) if update::is_newer(&release.version, &version) => m.available_update = Some(release),
            Ok(_) => {
                m.available_update = None;
                if user_initiated {
                    m.notice = Some(format!("OpenFTPUpload {version} ist aktuell."));
                }
            }
            Err(e) if user_initiated => m.error = Some(format!("Update-Prüfung fehlgeschlagen: {e:#}")),
            Err(_) => {}
        }
    });
    changed(app);
}

#[tauri::command]
async fn check_for_updates(app: AppHandle, beta: bool) {
    blocking(move || check_updates(&app, beta, true)).await
}

/// Downloads the package of the available update, checks it and installs it behind the
/// administrator prompt; the app then starts again as the new version. If installing in place
/// fails, the package is opened in the macOS installer instead. Not while an operation runs: the
/// restart would cut it off.
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let release = with_model(&app, |m| {
        if m.phase != Phase::Idle {
            return Err("Es läuft bereits ein Vorgang.".to_owned());
        }
        if m.installing_update {
            return Ok(None);
        }
        let release = m.available_update.clone();
        m.installing_update = release.is_some();
        Ok(release)
    })?;
    let Some(release) = release else { return Ok(()) };
    changed(&app);
    blocking(move || {
        let path = match update::download_package(&release) {
            Ok(path) => path,
            Err(e) => {
                with_model(&app, |m| {
                    m.installing_update = false;
                    m.error = Some(format!("Update konnte nicht geladen werden: {e:#}"));
                });
                changed(&app);
                return Ok(());
            }
        };
        match update::install(&path, &release.version) {
            Ok(update::Installed::Done) => app.restart(),
            Ok(update::Installed::Cancelled) => with_model(&app, |m| m.notice = Some("Installation abgebrochen.".into())),
            Err(e) => {
                let opened = app.opener().open_path(path.to_string_lossy(), None::<&str>);
                with_model(&app, |m| match opened {
                    Ok(()) => {
                        m.available_update = None;
                        m.notice = Some(format!(
                            "{e:#}. Installer für OpenFTPUpload {} geöffnet; nach der Installation die App neu starten.",
                            release.version
                        ));
                    }
                    Err(_) => m.error = Some(format!("{e:#}")),
                });
            }
        }
        with_model(&app, |m| m.installing_update = false);
        changed(&app);
        Ok(())
    })
    .await
}

/// Hides the update banner until the next check.
#[tauri::command]
fn dismiss_update(app: AppHandle) {
    with_model(&app, |m| m.available_update = None);
    changed(&app);
}

/// The toast with a notice closed (by itself or by the user); an error stays.
#[tauri::command]
fn dismiss_notice(app: AppHandle) {
    with_model(&app, |m| m.notice = None);
    changed(&app);
}

#[tauri::command]
fn dismiss(app: AppHandle) {
    with_model(&app, |m| {
        m.notice = None;
        m.error = None;
    });
    changed(&app);
}

fn main() {
    paths::set_app(paths::UPLOAD_APP_NAME);
    // Otherwise the update check would read the own settings as OpenReleasePilot's for tokens.
    tokens::load(&config::Config::default());
    let old_dirs = [paths::data_dir_of(paths::LEGACY_SITE_APP_NAME), paths::data_dir_of(paths::APP_NAME)];
    let model = Model::load(Store::new(paths::data_dir()), &old_dirs);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Shared { model: Mutex::new(model), edit: Mutex::new(()) })
        .setup(|app| {
            let material = app.get_webview_window("main").is_some_and(|w| apply_window_material(&w));
            VIBRANCY.store(material, Ordering::Relaxed);
            // Like ClaudeKeyZapper: look for a new version once at start, quietly.
            let handle = app.handle().clone();
            if !cfg!(debug_assertions) && !with_model(&handle, |m| m.config.no_update_check) {
                std::thread::spawn(move || check_updates(&handle, false, false));
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_view,
            get_plan,
            get_history,
            save_server,
            delete_server,
            test_server,
            trust_host_key,
            reject_host_key,
            forget_secret,
            save_profile,
            delete_profile,
            set_update_check,
            compare,
            execute,
            plan_replace,
            replace,
            discard_plan,
            cancel,
            pick_folder,
            pick_file,
            open_url,
            check_for_updates,
            install_update,
            dismiss_update,
            dismiss_notice,
            dismiss
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                confirm_close(window, api);
            }
        })
        .build(tauri::generate_context!())
        .expect("error while running OpenFTPUpload")
        .run(|app, event| {
            // Cmd+Q, "Beenden" and logging out end here without asking and cannot be stopped.
            if let tauri::RunEvent::Exit = event {
                stop_upload(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> AppConfig {
        let server = Server {
            id: "server-1".into(),
            name: "Web".into(),
            host: "h".into(),
            user: "u".into(),
            host_key: "SHA256:old".into(),
            secret_saved: true,
            ..Server::default()
        };
        let profile = Profile {
            id: "profile-1".into(),
            name: "Site".into(),
            source_dir: "/code/site/dist".into(),
            server_id: "server-1".into(),
            remote_dir: "www".into(),
            ..Profile::default()
        };
        AppConfig { servers: vec![server], profiles: vec![profile], ..AppConfig::default() }
    }

    fn input(changes: serde_json::Value) -> ServerInput {
        let mut base = serde_json::json!({
            "id": "server-1", "name": "Web", "host": "h", "port": 22, "user": "u",
            "auth": "password", "keyPath": "", "secret": "", "hostKey": "",
        });
        base.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn server_input_leaves_the_saved_settings_alone() {
        let current = saved();
        let change = server_change(&current, &input(serde_json::json!({ "name": "Neu" }))).unwrap();
        assert_eq!(change.server.name, "Neu");
        assert_eq!(current.servers[0].name, "Web", "the saved settings stay as they are");
        assert_eq!(change.server.host_key, "SHA256:old", "same server, same key");
        assert!(change.server.secret_saved && change.old_account.is_none() && change.target_message.is_none());
    }

    #[test]
    fn another_host_needs_its_own_key_and_password() {
        let change = server_change(&saved(), &input(serde_json::json!({ "host": "other" }))).unwrap();
        assert!(change.server.host_key.is_empty());
        assert!(!change.server.secret_saved, "the stored password belongs to the old server");
        assert_eq!(change.old_account.as_deref(), Some("sftp:u@h:22"));
        let trusted = server_change(&saved(), &input(serde_json::json!({ "host": "other", "hostKey": "SHA256:new" }))).unwrap();
        assert_eq!(trusted.server.host_key, "SHA256:new", "a key confirmed in the dialog is kept");
    }

    #[test]
    fn a_secret_never_moves_to_another_login_method() {
        let change = server_change(&saved(), &input(serde_json::json!({ "auth": "key", "keyPath": "~/k" }))).unwrap();
        assert!(!change.server.secret_saved);
        assert_eq!(change.old_account.as_deref(), Some("sftp:u@h:22"), "the password is removed");
        let with_new = server_change(&saved(), &input(serde_json::json!({ "auth": "key", "keyPath": "~/k", "secret": "test-value" }))).unwrap();
        assert!(with_new.old_account.is_none(), "the new passphrase replaces it in the same entry");
    }

    #[test]
    fn a_changed_target_needs_confirmation() {
        let config = saved();
        let moved = server_change(&config, &input(serde_json::json!({ "user": "other" }))).unwrap();
        assert!(moved.target_message.unwrap().contains("von u@h:22 nach other@h:22"));

        let same = profile_change(&config, Profile { remote_dir: "./www/".into(), ..config.profiles[0].clone() }).unwrap();
        assert!(same.target_message.is_none(), "another spelling of the same folder");
        let folder = profile_change(&config, Profile { remote_dir: "blog".into(), ..config.profiles[0].clone() }).unwrap();
        assert!(folder.target_message.unwrap().contains("von u@h:22 www nach u@h:22 blog"));
        assert_eq!(config.profiles[0].remote_dir, "www");

        let unused = AppConfig { profiles: Vec::new(), ..config };
        assert!(server_change(&unused, &input(serde_json::json!({ "host": "other" }))).unwrap().target_message.is_none());
    }

    #[test]
    fn a_source_folder_is_a_full_path() {
        let config = saved();
        for source in ["dist", "~"] {
            let profile = Profile { source_dir: source.into(), ..config.profiles[0].clone() };
            assert!(profile_change(&config, profile).is_err(), "{source}");
        }
        let profile = Profile { id: String::new(), name: "Blog".into(), remote_dir: "blog".into(), source_dir: "~/blog".into(), ..config.profiles[0].clone() };
        let change = profile_change(&config, profile).unwrap();
        assert_eq!(change.next.profiles.len(), 2);
        assert!(change.id.starts_with("profile-") && change.target_message.is_none());
    }
}
