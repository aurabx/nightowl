//! NightOwl Tauri library entrypoint.
//!
//! Per the project's `CLAUDE.md`: business logic lives in `core`; the
//! `#[tauri::command]` functions in this file are thin wrappers that
//! resolve Tauri-specific values (paths, managed state) and call into
//! `core`.
//!
//! `core` is `pub` so the sibling `nightowl-cli` binary can call into
//! the same modules without going through Tauri's IPC layer.

pub mod cli;
pub mod core;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter, Manager, State};

use std::path::PathBuf as StdPathBuf;

use core::activity::{ActivityFilter, ActivityLog, ActivityPage};
use core::config::{load_or_default, save, AppConfig};
use core::dimse::{
    scu_echo, scu_find, scu_get, scu_move, scu_store, start_listener, ListenerHandle, QrRoot,
    ScpContext, ScpStatus, ScuEchoResult, ScuFindResult, ScuGetResult, ScuMoveResult, ScuQueryKeys,
    ScuStoreOutcome, TauriEmitter,
};
use core::error::AppError;
use core::inspect::{read_dicom_properties, DicomFileProperties};
use core::mcp::{self, McpRuntimeState, McpStatus};
use core::paths::{self, DataPaths};
use core::peers::{NewPeer, Peer, PeerStore, UpdatePeer};
use core::store::{FindLevel, Index, InstanceRow, ScanReport, SeriesRow, StudyRow};
use core::worklist::{NewWorklistEntry, WorklistEntry, WorklistStore};

/// Process-wide state shared across Tauri commands.
///
/// M15 wraps the SCP listener and the MCP runtime state in `Mutex` so
/// `save_config` can swap them in place when the user changes the port,
/// AE Title, store directory, or MCP toggle from Settings — no restart
/// required. The Mutexes are held only across the swap (microseconds),
/// never across an `.await`.
struct AppState {
    config: Mutex<AppConfig>,
    /// SOP Instance index. The SQLite database itself is at the fixed
    /// path `<app config dir>/store.sqlite` and is never swapped. Only
    /// the directory it scans (`AppConfig.store_dir`) is user-mutable,
    /// and that triggers an SCP rebind (so the new `ScpContext.store_dir`
    /// is in force) without touching the index database.
    index: Arc<Index>,
    /// DIMSE SCP listener handle. Replaced by `save_config` when the
    /// AE Title, port, or store directory changes. `None` after a
    /// failed rebind — the previous listener has already been shut
    /// down at that point, and the user has to fix the config and
    /// save again to bring it back.
    listener: Mutex<Option<ListenerHandle>>,
    /// Local MCP server runtime state (M24). Carries the live
    /// `ServerHandle` when running, the reason string when start failed,
    /// or `Disabled` when the user has not opted in. Replaced by
    /// `save_config` when `mcp.enabled` or `mcp.port` changes.
    mcp: Mutex<McpRuntimeState>,
}

/// Debug builds may move a busy DICOM or MCP port to the next free one, so
/// `tauri dev` runs beside an installed NightOwl. Release builds never move:
/// a busy configured port is a startup or save error. See `core::ports`.
const DEV_PORT_FALLBACK: bool = cfg!(debug_assertions);

// The activity log is managed as its own `Arc<ActivityLog>` (separate
// from `AppState`) so `dimse::emit` can fetch it from anywhere it has
// an `AppHandle`, without holding `AppState` for the persist call.

// ---------------------------------------------------------------------
// Tauri-aware path helpers
// ---------------------------------------------------------------------

/// Returns the four persistent file paths inside the platform-specific
/// app config directory. The filename joins live in `core::paths` so
/// the CLI binary resolves the same files.
fn data_paths(app: &AppHandle) -> Result<DataPaths, AppError> {
    Ok(paths::data_paths_from(&app_config_dir(app)?))
}

fn app_config_dir(app: &AppHandle) -> Result<PathBuf, AppError> {
    app.path()
        .app_config_dir()
        .map_err(|e| AppError::Tauri(e.to_string()))
}

fn home_dir(app: &AppHandle) -> Result<PathBuf, AppError> {
    app.path()
        .home_dir()
        .map_err(|e| AppError::Tauri(e.to_string()))
}

fn read_config(state: &AppState) -> Result<AppConfig, AppError> {
    state
        .config
        .lock()
        .map(|guard| guard.clone())
        .map_err(|_| AppError::Internal("config mutex poisoned".to_string()))
}

// ---------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------

#[tauri::command]
fn ping() -> &'static str {
    core::ping()
}

#[tauri::command]
fn open_url(url: String) -> Result<(), AppError> {
    core::open_url(&url)
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> Result<AppConfig, AppError> {
    read_config(&state)
}

/// Returns the live MCP server runtime status. The frontend renders a
/// badge from this in the Settings page so the user sees whether the
/// server is actually bound (and on what address), failed at boot or a
/// hot-reload (with the failure reason), or is intentionally disabled.
#[tauri::command]
fn mcp_status(state: State<'_, AppState>) -> Result<McpStatus, AppError> {
    let guard = state
        .mcp
        .lock()
        .map_err(|_| AppError::Internal("mcp mutex poisoned".to_string()))?;
    Ok(guard.status())
}

/// Reports whether the SCP listener is held and on which port. The
/// Overview page reads it on mount. A missing listener means the last
/// rebind failed, and the user must save a working config to restore it.
#[tauri::command]
fn scp_status(state: State<'_, AppState>) -> Result<ScpStatus, AppError> {
    let ae_title = read_config(&state)?.local_ae_title;
    let guard = state
        .listener
        .lock()
        .map_err(|_| AppError::Internal("listener mutex poisoned".to_string()))?;
    Ok(core::dimse::scp_status(guard.as_ref(), &ae_title))
}

/// Validates the new config, persists it to disk, swaps the in-memory
/// copy, and applies any rebinds the change implies — no app restart
/// required (M15).
///
/// Rebind triggers:
/// - SCP listener: `local_ae_title`, `listen_port`, `store_dir` or
///   `strict_called_ae` changed. The new bind is pre-validated (when the port also
///   changed) before the old listener is torn down, so a port that is
///   already in use surfaces as a save error without leaving the user
///   without a listener.
/// - MCP server: `mcp.enabled` or `mcp.port` changed. Old server is
///   gracefully shut down, new server starts in its place. Bind
///   failure transitions `mcp` to the `Failed` state rather than
///   propagating the error — MCP is opt-in ancillary and the rest of
///   the config save should still succeed.
#[tauri::command]
fn save_config(
    app: AppHandle,
    state: State<'_, AppState>,
    cfg: AppConfig,
) -> Result<AppConfig, AppError> {
    let path = data_paths(&app)?.config;
    save(&path, &cfg)?;

    let old_cfg = {
        let mut guard = state
            .config
            .lock()
            .map_err(|_| AppError::Internal("config mutex poisoned".to_string()))?;
        let old = guard.clone();
        *guard = cfg.clone();
        old
    };

    let port_changed = cfg.listen_port != old_cfg.listen_port;
    if cfg.local_ae_title != old_cfg.local_ae_title
        || port_changed
        || cfg.store_dir != old_cfg.store_dir
        || cfg.strict_called_ae != old_cfg.strict_called_ae
    {
        // SCP rebind failure is fatal to the save: without a listener
        // the app is non-functional for inbound DICOM, and the user
        // needs to know immediately so they can revert or pick a
        // different port.
        rebind_scp(&app, &state, &cfg, port_changed)?;
    }

    // MCP also restarts on a DICOM port change. Its config snapshot and
    // its reported bound DICOM port are taken at start, so both go stale
    // otherwise.
    if cfg.mcp != old_cfg.mcp || port_changed {
        rebind_mcp(&app, &state, &cfg, cfg.mcp.port != old_cfg.mcp.port);
    }

    Ok(cfg)
}

/// Rebuilds the `ScpContext` from current state + the new config, then
/// swaps the listener atomically.
///
/// Strategy:
/// 1. If the port changed, do a throwaway test-bind on the new port
///    first. Catches "port already in use" before tearing down the old
///    listener. Same-port rebinds (AE Title or store_dir only) skip
///    this — the old listener is on that port, so a test would always
///    fail.
/// 2. Shut down the old listener (joins its accept thread → port
///    released).
/// 3. Start the new listener. Failure leaves `state.listener` empty
///    and returns the error to the caller.
fn rebind_scp(
    app: &AppHandle,
    state: &State<'_, AppState>,
    cfg: &AppConfig,
    port_changed: bool,
) -> Result<(), AppError> {
    if port_changed {
        try_test_bind(cfg.listen_port)?;
    }

    let peers = app
        .try_state::<Arc<PeerStore>>()
        .ok_or_else(|| AppError::Internal("peers state missing".to_string()))?
        .inner()
        .clone();
    let worklist = app
        .try_state::<Arc<WorklistStore>>()
        .ok_or_else(|| AppError::Internal("worklist state missing".to_string()))?
        .inner()
        .clone();
    let scp = Arc::new(ScpContext {
        index: state.index.clone(),
        store_dir: cfg.store_dir.clone(),
        peers,
        local_ae_title: cfg.local_ae_title.clone(),
        worklist,
        strict_called_ae: cfg.strict_called_ae,
    });

    let old = {
        let mut guard = state
            .listener
            .lock()
            .map_err(|_| AppError::Internal("listener mutex poisoned".to_string()))?;
        guard.take()
    };
    if let Some(old) = old {
        old.shutdown();
    }

    // A changed port binds strictly, so a busy port surfaces as a save error.
    // An unchanged port may fall back in debug builds.
    let new_listener = start_listener(
        cfg.listen_port,
        cfg.local_ae_title.clone(),
        app.clone(),
        scp,
        DEV_PORT_FALLBACK && !port_changed,
    )?;
    let bound_port = new_listener.bind_port();

    let mut guard = state
        .listener
        .lock()
        .map_err(|_| AppError::Internal("listener mutex poisoned".to_string()))?;
    *guard = Some(new_listener);
    tracing::info!(
        configured = cfg.listen_port,
        bound = bound_port,
        ae = %cfg.local_ae_title,
        "SCP rebound"
    );
    Ok(())
}

/// Shuts down the previous MCP server (if any) and starts a new one
/// when the new config has it enabled. Errors are absorbed into
/// `McpRuntimeState::Failed` rather than propagated — see the
/// `save_config` doc comment.
fn rebind_mcp(app: &AppHandle, state: &State<'_, AppState>, cfg: &AppConfig, port_changed: bool) {
    let old = {
        let mut guard = match state.mcp.lock() {
            Ok(g) => g,
            Err(_) => {
                tracing::error!("mcp mutex poisoned during rebind");
                return;
            }
        };
        std::mem::replace(&mut *guard, McpRuntimeState::Disabled)
    };
    if let McpRuntimeState::Running(handle) = old {
        // Block_on is OK here: we are inside a sync Tauri command, and
        // `shutdown` is bounded by the graceful-shutdown future plus
        // serve-task await — typically sub-second.
        tauri::async_runtime::block_on(handle.shutdown());
    }

    let new_state = if cfg.mcp.enabled {
        let started = scp_bound_port(state).and_then(|dicom_port| {
            let options = mcp::ServeOptions {
                allow_fallback: DEV_PORT_FALLBACK && !port_changed,
                dicom_port,
            };
            build_and_start_mcp(app, state.index.clone(), cfg, options)
        });
        match started {
            Ok(handle) => McpRuntimeState::Running(handle),
            Err(reason) => {
                tracing::error!(error = %reason, port = cfg.mcp.port, "MCP rebind failed");
                McpRuntimeState::Failed(reason)
            }
        }
    } else {
        McpRuntimeState::Disabled
    };

    if let Ok(mut guard) = state.mcp.lock() {
        *guard = new_state;
    }
}

/// Returns the port the running SCP listener holds. It can differ from
/// `listen_port` after a debug-build fallback. Errors rather than guessing,
/// so MCP never reports a DICOM port the SCP does not hold.
fn scp_bound_port(state: &State<'_, AppState>) -> Result<u16, String> {
    let guard = state
        .listener
        .lock()
        .map_err(|_| "listener mutex poisoned".to_string())?;
    guard
        .as_ref()
        .map(|listener| listener.bind_port())
        .ok_or_else(|| "no SCP listener is running".to_string())
}

/// Fetches the Arc-shared stores from Tauri-managed state and starts a
/// fresh MCP server. Errors are stringified for storage in
/// `McpRuntimeState::Failed`.
fn build_and_start_mcp(
    app: &AppHandle,
    index: Arc<Index>,
    cfg: &AppConfig,
    options: mcp::ServeOptions,
) -> Result<mcp::ServerHandle, String> {
    let activity = app
        .try_state::<Arc<ActivityLog>>()
        .ok_or_else(|| "activity log state missing".to_string())?
        .inner()
        .clone();
    let peers = app
        .try_state::<Arc<PeerStore>>()
        .ok_or_else(|| "peers state missing".to_string())?
        .inner()
        .clone();
    let worklist = app
        .try_state::<Arc<WorklistStore>>()
        .ok_or_else(|| "worklist state missing".to_string())?
        .inner()
        .clone();
    tauri::async_runtime::block_on(mcp::start_server(
        Some(app.clone()),
        cfg.clone(),
        index,
        peers,
        worklist,
        activity,
        options,
    ))
    .map_err(|e| e.to_string())
}

/// Verifies a port is bindable by opening and immediately dropping a
/// throwaway listener. Used by `rebind_scp` to fail fast before tearing
/// down the active listener.
fn try_test_bind(port: u16) -> Result<(), AppError> {
    let addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
    let _probe = std::net::TcpListener::bind(addr)
        .map_err(|e| AppError::Io(format!("bind {addr} failed: {e}")))?;
    Ok(())
}

/// Walks the configured store directory and re-ingests every file.
///
/// Runs the synchronous scan in `spawn_blocking` so the Tauri async
/// runtime stays responsive for the rest of the UI. On completion the
/// `ScanReport` is also broadcast as a `store/scan-completed` event so
/// the Store page can re-fetch without a polling loop.
#[tauri::command]
async fn rescan_store(app: AppHandle, state: State<'_, AppState>) -> Result<ScanReport, AppError> {
    let idx = state.index.clone();
    let dir = read_config(&state)?.store_dir;

    let report = tauri::async_runtime::spawn_blocking(move || idx.rescan_dir(&dir))
        .await
        .map_err(|e| AppError::Internal(format!("rescan join error: {e}")))??;

    let _ = app.emit("store/scan-completed", &report);
    Ok(report)
}

#[tauri::command]
fn list_studies(state: State<'_, AppState>) -> Result<Vec<StudyRow>, AppError> {
    state.index.list_studies()
}

/// Reads the full element set of a single DICOM file, recursing into
/// sequences. Backs the drag-and-drop inspector — `path` is an absolute
/// path the OS hands us from a drop event, so no store-relative name
/// validation applies. Parsing can touch the whole file (pixel data
/// included), so it runs on the blocking pool rather than the async
/// executor, matching `rescan_store`.
#[tauri::command]
async fn read_dicom_file(path: String) -> Result<DicomFileProperties, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        read_dicom_properties(StdPathBuf::from(path).as_path())
    })
    .await
    .map_err(|e| AppError::Internal(format!("read_dicom_file join error: {e}")))?
}

#[tauri::command]
fn list_series_for_study(
    state: State<'_, AppState>,
    study_uid: String,
) -> Result<Vec<SeriesRow>, AppError> {
    state.index.list_series_for_study(&study_uid)
}

#[tauri::command]
fn list_instances_for_series(
    state: State<'_, AppState>,
    series_uid: String,
) -> Result<Vec<InstanceRow>, AppError> {
    state.index.list_instances_for_series(&series_uid)
}

#[tauri::command]
fn total_instance_count(state: State<'_, AppState>) -> Result<i64, AppError> {
    state.index.total_instance_count()
}

#[tauri::command]
fn list_instance_files_for_studies(
    state: State<'_, AppState>,
    study_uids: Vec<String>,
) -> Result<Vec<String>, AppError> {
    state.index.list_instance_files_for_studies(&study_uids)
}

// --- Activity log (M9) -----------------------------------------------

#[tauri::command]
fn list_activity(
    log: State<'_, Arc<ActivityLog>>,
    filter: Option<ActivityFilter>,
) -> Result<ActivityPage, AppError> {
    log.list(filter.unwrap_or_default())
}

#[tauri::command]
fn clear_activity(log: State<'_, Arc<ActivityLog>>) -> Result<(), AppError> {
    log.clear()
}

#[tauri::command]
fn activity_count(log: State<'_, Arc<ActivityLog>>) -> Result<i64, AppError> {
    log.count()
}

// --- Peers (M7) ------------------------------------------------------

#[tauri::command]
fn list_peers(peers: State<'_, Arc<PeerStore>>) -> Result<Vec<Peer>, AppError> {
    peers.list()
}

#[tauri::command]
fn create_peer(peers: State<'_, Arc<PeerStore>>, peer: NewPeer) -> Result<Peer, AppError> {
    peers.create(peer)
}

#[tauri::command]
fn update_peer(peers: State<'_, Arc<PeerStore>>, peer: UpdatePeer) -> Result<Peer, AppError> {
    peers.update(peer)
}

#[tauri::command]
fn delete_peer(peers: State<'_, Arc<PeerStore>>, id: String) -> Result<(), AppError> {
    peers.delete(&id)
}

// --- SCU operations (M8) --------------------------------------------

/// Helper: look a Peer up by id, returning a Validation error if the
/// id is unknown. The frontend already restricts the choice via a
/// dropdown, so the lookup failure path is mostly for hand-typed IDs.
fn resolve_peer(peers: &PeerStore, id: &str) -> Result<Peer, AppError> {
    peers
        .list()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::validation("peer_id", format!("unknown peer id {id}")))
}

#[tauri::command]
async fn scu_echo_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    peers: State<'_, Arc<PeerStore>>,
    peer_id: String,
) -> Result<ScuEchoResult, AppError> {
    let local_ae = read_config(&state)?.local_ae_title;
    let peer = resolve_peer(&peers, &peer_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let emitter = TauriEmitter::new(app);
        scu_echo(&emitter, &local_ae, &peer)
    })
    .await
    .map_err(|e| AppError::Internal(format!("scu_echo join: {e}")))?
}

#[tauri::command]
async fn scu_find_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    peers: State<'_, Arc<PeerStore>>,
    peer_id: String,
    root: QrRoot,
    level: FindLevel,
    keys: ScuQueryKeys,
) -> Result<ScuFindResult, AppError> {
    let local_ae = read_config(&state)?.local_ae_title;
    let peer = resolve_peer(&peers, &peer_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let emitter = TauriEmitter::new(app);
        scu_find(&emitter, &local_ae, &peer, root, level, keys)
    })
    .await
    .map_err(|e| AppError::Internal(format!("scu_find join: {e}")))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn scu_move_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    peers: State<'_, Arc<PeerStore>>,
    peer_id: String,
    root: QrRoot,
    level: FindLevel,
    keys: ScuQueryKeys,
    destination_ae: String,
) -> Result<ScuMoveResult, AppError> {
    let local_ae = read_config(&state)?.local_ae_title;
    let peer = resolve_peer(&peers, &peer_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let emitter = TauriEmitter::new(app);
        scu_move(
            &emitter,
            &local_ae,
            &peer,
            root,
            level,
            keys,
            &destination_ae,
        )
    })
    .await
    .map_err(|e| AppError::Internal(format!("scu_move join: {e}")))?
}

#[tauri::command]
async fn scu_get_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    peers: State<'_, Arc<PeerStore>>,
    peer_id: String,
    root: QrRoot,
    level: FindLevel,
    keys: ScuQueryKeys,
) -> Result<ScuGetResult, AppError> {
    let config = read_config(&state)?;
    let local_ae = config.local_ae_title;
    let store_dir = config.store_dir;
    let peer = resolve_peer(&peers, &peer_id)?;
    let index = state.index.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let emitter = TauriEmitter::new(app);
        scu_get(
            &emitter, &index, &store_dir, &local_ae, &peer, root, level, keys,
        )
    })
    .await
    .map_err(|e| AppError::Internal(format!("scu_get join: {e}")))?
}

#[tauri::command]
async fn scu_store_cmd(
    app: AppHandle,
    state: State<'_, AppState>,
    peers: State<'_, Arc<PeerStore>>,
    peer_id: String,
    files: Vec<String>,
) -> Result<Vec<ScuStoreOutcome>, AppError> {
    let local_ae = read_config(&state)?.local_ae_title;
    let peer = resolve_peer(&peers, &peer_id)?;
    let paths: Vec<StdPathBuf> = files.into_iter().map(StdPathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let emitter = TauriEmitter::new(app);
        scu_store(&emitter, &local_ae, &peer, &paths)
    })
    .await
    .map_err(|e| AppError::Internal(format!("scu_store join: {e}")))?
}

// --- Worklist (M11) --------------------------------------------------

#[tauri::command]
fn list_worklist(worklist: State<'_, Arc<WorklistStore>>) -> Result<Vec<WorklistEntry>, AppError> {
    worklist.list()
}

#[tauri::command]
fn create_worklist_entry(
    worklist: State<'_, Arc<WorklistStore>>,
    entry: NewWorklistEntry,
) -> Result<WorklistEntry, AppError> {
    worklist.create(entry)
}

#[tauri::command]
fn update_worklist_entry(
    worklist: State<'_, Arc<WorklistStore>>,
    entry: WorklistEntry,
) -> Result<WorklistEntry, AppError> {
    worklist.update(entry)
}

#[tauri::command]
fn delete_worklist_entry(
    worklist: State<'_, Arc<WorklistStore>>,
    id: String,
) -> Result<(), AppError> {
    worklist.delete(&id)
}

// --- CLI install (Settings → Command Line) ----------------------------
//
// These wrap `core::cli_install`, which installs a `nightowl-cli` entry
// on `$PATH` resolving to this desktop binary (the binary doubles as the
// CLI). They return `Result<_, String>` rather than `AppError` because
// the install surface is OS-shaped (symlink / path / permission
// failures), not domain-shaped, and the frontend only renders the
// message text.

/// Checks GitHub Releases for a newer build. Returns `None` when this build
/// is current.
#[tauri::command]
async fn check_for_update(app: AppHandle) -> Result<Option<core::updater::UpdateInfo>, AppError> {
    core::updater::check(&app).await
}

/// Reports whether this build can update itself. The frontend skips the
/// update check when it cannot.
#[tauri::command]
fn updates_supported() -> bool {
    core::updater::updates_supported()
}

/// Installs the release the user approved and restarts. The frontend calls
/// this only after the user confirms, because the restart stops the DICOM
/// listener. Fails if the newest release is no longer `version`.
#[tauri::command]
async fn install_update(app: AppHandle, version: String) -> Result<(), AppError> {
    core::updater::install(&app, &version).await
}

#[tauri::command]
fn cli_install_status() -> Result<core::cli_install::CliInstallStatus, String> {
    core::cli_install::status()
}

#[tauri::command]
fn cli_install_install() -> Result<String, String> {
    core::cli_install::install()
}

#[tauri::command]
fn cli_install_uninstall() -> Result<String, String> {
    core::cli_install::uninstall()
}

// ---------------------------------------------------------------------
// Entrypoint
// ---------------------------------------------------------------------

/// Runs every step of app boot, returning the first `AppError` rather
/// than panicking. Split out from the `.setup()` closure so any failure
/// can be reported visibly before the process exits — see the
/// `setup` block in [`run`] and `report_setup_failure`.
///
/// In release this binary is built with `panic = "abort"` and
/// `strip = true`. A bare `?` inside the setup closure therefore
/// produces an unsymbolicated `SIGABRT` with nothing on stderr when the
/// app is launched from Finder. Keeping this body as `Result<_, _>` is
/// what makes the failure recoverable enough to surface to the user.
fn try_setup(app: &mut tauri::App) -> Result<(), AppError> {
    let handle = app.handle();
    let paths = data_paths(handle)?;

    if let Some(parent) = paths.config.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let home = home_dir(handle)?;
    let default = AppConfig::default_with_home(&home);
    let cfg = load_or_default(&paths.config, default)?;
    tracing::info!(
        config_path = %paths.config.display(),
        store_dir = %cfg.store_dir.display(),
        ae_title = %cfg.local_ae_title,
        port = cfg.listen_port,
        "loaded config",
    );
    std::fs::create_dir_all(&cfg.store_dir)?;

    // Open the SOP Instance index alongside the config.
    let idx = Arc::new(Index::open(&paths.index)?);

    // Open the persistent activity log. We use the same
    // store.sqlite file but our own Connection so the activity
    // mutex does not contend with the SOP-index mutex.
    let activity = Arc::new(ActivityLog::open(&paths.index)?);
    app.manage(activity.clone());

    // Open the persistent peer list (peers.json next to
    // config.json). Empty on first launch.
    let peers = Arc::new(PeerStore::open(&paths.peers)?);
    tracing::info!(
        peers_path = %paths.peers.display(),
        peer_count = peers.list().map(|p| p.len()).unwrap_or(0),
        "loaded peers",
    );
    app.manage(peers.clone());

    // Open the worklist store (M11). Its own SQLite file so a
    // user reset of the SOP index does not nuke their
    // worklist data.
    let worklist = Arc::new(WorklistStore::open(&paths.worklist)?);
    tracing::info!(
        worklist_count = worklist.count().unwrap_or(0),
        "loaded worklist",
    );
    app.manage(worklist.clone());

    // Start the SCP listener AFTER managing the activity log
    // so its startup `SCP listening …` event is persisted.
    // The ScpContext bundles the SOP index (queried by M4 and
    // refreshed by M5) and the on-disk store directory (where
    // M5 writes received SOP Instances).
    let scp = Arc::new(ScpContext {
        index: idx.clone(),
        store_dir: cfg.store_dir.clone(),
        peers: peers.clone(),
        local_ae_title: cfg.local_ae_title.clone(),
        worklist: worklist.clone(),
        strict_called_ae: cfg.strict_called_ae,
    });
    let listener = start_listener(
        cfg.listen_port,
        cfg.local_ae_title.clone(),
        handle.clone(),
        scp,
        DEV_PORT_FALLBACK,
    )?;

    // M24: start the local MCP server when enabled. Treated as
    // ancillary — bind failure logs an error and continues, so
    // a busy port does not block app launch the way an SCP
    // bind failure does.
    let mcp_state = if cfg.mcp.enabled {
        let options = mcp::ServeOptions {
            allow_fallback: DEV_PORT_FALLBACK,
            dicom_port: listener.bind_port(),
        };
        match tauri::async_runtime::block_on(mcp::start_server(
            Some(handle.clone()),
            cfg.clone(),
            idx.clone(),
            peers.clone(),
            worklist.clone(),
            activity.clone(),
            options,
        )) {
            Ok(h) => McpRuntimeState::Running(h),
            Err(err) => {
                let reason = err.to_string();
                tracing::error!(error = %reason, port = cfg.mcp.port, "MCP server failed to start");
                McpRuntimeState::Failed(reason)
            }
        }
    } else {
        McpRuntimeState::Disabled
    };

    app.manage(AppState {
        config: Mutex::new(cfg.clone()),
        index: idx.clone(),
        listener: Mutex::new(Some(listener)),
        mcp: Mutex::new(mcp_state),
    });

    // Initial background scan so the Store page is populated
    // without the user having to click anything. Reports back
    // via the `store/scan-completed` event when finished.
    let store_dir = cfg.store_dir.clone();
    let app_handle = handle.clone();
    tauri::async_runtime::spawn_blocking(move || match idx.rescan_dir(&store_dir) {
        Ok(report) => {
            tracing::info!(
                seen = report.files_seen,
                inserted = report.files_inserted,
                updated = report.files_updated,
                skipped = report.files_skipped,
                errored = report.files_errored,
                elapsed_ms = report.elapsed_ms,
                "initial scan completed"
            );
            let _ = app_handle.emit("store/scan-completed", &report);
        }
        Err(err) => {
            tracing::error!(error = %err, "initial scan failed");
        }
    });

    Ok(())
}

/// Surfaces a setup failure to the user before the process exits.
///
/// Three best-effort channels, in order of usefulness:
/// 1. `tracing::error!` — visible on stderr if the app was launched
///    from a terminal or with `RUST_LOG` set.
/// 2. A `startup-error.log` file in the platform app-log directory
///    (`~/Library/Logs/<bundle id>/` on macOS), with the temp dir as
///    a fallback if the app log dir cannot be resolved.
/// 3. On macOS, a native dialog via `osascript` pointing at the log
///    path. This is the channel that actually reaches a user who
///    double-clicked the `.app` from Finder.
///
/// Each step swallows its own error rather than propagating — a
/// failure to report must not block the setup-failure error itself.
fn report_setup_failure(handle: &AppHandle, err: &AppError) {
    tracing::error!(error = %err, "setup failed");

    let log_path: PathBuf = match handle.path().app_log_dir() {
        Ok(dir) => {
            let _ = std::fs::create_dir_all(&dir);
            dir.join("startup-error.log")
        }
        Err(_) => std::env::temp_dir().join("nightowl-startup-error.log"),
    };

    let body = format!("NightOwl startup failed.\n\nError: {err}\n");
    let _ = std::fs::write(&log_path, body);

    #[cfg(target_os = "macos")]
    {
        // AppleScript dialog. The log path has no characters that
        // require escaping under our path resolution (the bundle id
        // and the OS app-log dir both produce only `[A-Za-z0-9./_-]`),
        // so a straight format is safe. We deliberately keep the
        // message body short and point at the log file rather than
        // try to escape an arbitrary error string for AppleScript.
        let script = format!(
            "display dialog \"NightOwl failed to start.\" & return & return & \
             \"See log file:\" & return & \"{}\" \
             with title \"NightOwl\" with icon stop \
             buttons {{\"OK\"}} default button \"OK\"",
            log_path.display(),
        );
        let _ = std::process::Command::new("osascript")
            .args(["-e", &script])
            .status();
    }
}

/// Resolves the log directory used by [`write_startup_breadcrumb`] and
/// the panic hook. Mirrors Tauri's `app_log_dir()` per platform so the
/// early diagnostic files land next to the ones `report_setup_failure`
/// writes once Tauri is up — one folder to look in regardless of which
/// channel produced the record. Falls back to the temp dir if the
/// platform's standard env vars are missing.
///
/// Uses the bundle identifier from [`core::paths::BUNDLE_ID`], which is
/// pinned to the value in `tauri.conf.json` by a unit test in that
/// module.
fn early_log_dir() -> PathBuf {
    let dir = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA")
            .map(|b| PathBuf::from(b).join(paths::BUNDLE_ID).join("logs"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library/Logs").join(paths::BUNDLE_ID))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|b| b.join(paths::BUNDLE_ID).join("logs"))
    };
    let dir = dir.unwrap_or_else(|| std::env::temp_dir().join(paths::BUNDLE_ID));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Writes `startup-breadcrumb.log` at the very top of `run()`. The
/// presence of this file confirms the binary executed past `main()`,
/// which is useful when triaging silent crashes on Windows where
/// `panic = "abort"` + `windows_subsystem = "windows"` swallows every
/// other signal. If the breadcrumb is missing after a failed launch,
/// the process never ran (commonly antivirus, a missing runtime DLL,
/// or a blocked binary).
fn write_startup_breadcrumb() {
    let path = early_log_dir().join("startup-breadcrumb.log");
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let body = format!("nightowl run() entered, unix_ts={ts}\n");
    let _ = std::fs::write(&path, body);
}

/// Installs a `std::panic::set_hook` that writes the panic location and
/// message to `early-panic.log`. The hook runs before `panic = "abort"`
/// fast-fails the process, so the record survives the abort. Catches
/// panics inside Tauri's window / webview construction — anywhere
/// upstream of the `setup` closure — which `report_setup_failure`
/// cannot reach.
fn install_panic_hook() {
    let log_path = early_log_dir().join("early-panic.log");
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_string());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string payload>".to_string());
        let body = format!(
            "NightOwl panicked before/during setup.\n\n\
             Location: {location}\n\
             Message: {payload}\n"
        );
        let _ = std::fs::write(&log_path, body);
    }));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Early-diagnostic instrumentation MUST run before anything else
    // touches Tauri. The breadcrumb proves the binary executed; the
    // panic hook captures any panic raised by Tauri's window / webview
    // construction (which fires before the `setup` closure and is
    // therefore invisible to `report_setup_failure`).
    write_startup_breadcrumb();
    install_panic_hook();

    // Best-effort tracing setup; honour RUST_LOG when present, default
    // to nightowl_lib=info,warn so we see scan summaries without drowning
    // in noise from upstream crates.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "nightowl_lib=info,warn".parse().unwrap()),
        )
        .try_init();

    // reqwest panics when it builds a client without a TLS provider. Install
    // ring before Tauri starts any network work, so the choice is explicit.
    core::updater::install_tls_provider();

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            if let Err(err) = try_setup(app) {
                report_setup_failure(app.handle(), &err);
                return Err(err.into());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ping,
            open_url,
            get_config,
            save_config,
            mcp_status,
            scp_status,
            rescan_store,
            read_dicom_file,
            list_studies,
            list_series_for_study,
            list_instances_for_series,
            total_instance_count,
            list_instance_files_for_studies,
            list_activity,
            clear_activity,
            activity_count,
            list_peers,
            create_peer,
            update_peer,
            delete_peer,
            scu_echo_cmd,
            scu_find_cmd,
            scu_move_cmd,
            scu_get_cmd,
            scu_store_cmd,
            list_worklist,
            create_worklist_entry,
            update_worklist_entry,
            delete_worklist_entry,
            cli_install_status,
            cli_install_install,
            cli_install_uninstall,
            check_for_update,
            install_update,
            updates_supported,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
