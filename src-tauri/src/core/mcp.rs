//! Local MCP (Model Context Protocol) server (M24).
//!
//! Exposes a curated subset of NightOwl's capabilities — read-only views
//! of the SOP index, worklist and activity log; full CRUD over the
//! configured peer list; and the four active SCU operations (C-ECHO,
//! C-FIND, C-MOVE, C-STORE) — as MCP tools that external LLM clients
//! can call.
//!
//! The server runs inside the existing Tauri tokio runtime via an axum
//! router that nests `rmcp::transport::StreamableHttpService` at `/mcp`.
//! It binds to `127.0.0.1:<config.mcp.port>` so only processes on the
//! local machine can connect; there is no other authentication. The
//! "developer tool, no TLS, no auth" posture is consistent with the
//! rest of the app (see `PLAN.md` decision log).
//!
//! The MCP layer is a thin wrapper over the same `core::dimse`,
//! `core::store`, `core::peers`, `core::worklist` and `core::activity`
//! functions the existing Tauri commands call. It does not duplicate any
//! business logic.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, Implementation, ProtocolVersion, ServerCapabilities,
        ServerConfig,
    },
    schemars, tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    },
    ErrorData as McpError, ServerHandler,
};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::activity::{ActivityFilter, ActivityLog};
use super::config::AppConfig;
use super::dimse::{self, QrRoot, ScuQueryKeys};
use super::error::AppError;
use super::inspect::read_dicom_properties;
use super::peers::{NewPeer, PeerStore, UpdatePeer};
use super::ports;
use super::store::{FindLevel, Index};
use super::worklist::WorklistStore;

// ---------------------------------------------------------------------
// Handle returned from `start_server`
// ---------------------------------------------------------------------

/// Owns the background task serving the MCP HTTP endpoint.
///
/// `shutdown` carries a oneshot sender wired to axum's graceful
/// shutdown future; sending on it causes the serve loop to stop
/// accepting and drain. `serve_task` is awaited after the signal so
/// the port is fully released before this returns. Both are wrapped
/// in `Mutex<Option<...>>` so `shutdown()` is idempotent via a
/// `&self` receiver — second calls find empty options and return
/// quickly.
pub struct ServerHandle {
    pub bind_addr: SocketAddr,
    shutdown: std::sync::Mutex<Option<oneshot::Sender<()>>>,
    serve_task: std::sync::Mutex<Option<JoinHandle<()>>>,
}

impl ServerHandle {
    /// Stops the server gracefully: signals axum to exit its serve
    /// loop, waits for the serve task to finish so the bound port is
    /// fully released, then returns. Safe to call multiple times.
    pub async fn shutdown(&self) {
        let tx = self.shutdown.lock().ok().and_then(|mut g| g.take());
        if let Some(tx) = tx {
            let _ = tx.send(());
        }
        let task = self.serve_task.lock().ok().and_then(|mut g| g.take());
        if let Some(task) = task {
            let _ = task.await;
        }
    }
}

/// Port policy for one `start_server` call.
///
/// `dicom_port` is the SCP port that is actually bound. The MCP server
/// never falls back onto it.
pub struct ServeOptions {
    /// True in debug builds only. See `lib.rs::DEV_PORT_FALLBACK`.
    pub allow_fallback: bool,
    pub dicom_port: u16,
}

/// Runtime state of the MCP server, held by the Tauri-managed
/// `AppState`. The serialisable projection used by the frontend is
/// `McpStatus` below.
pub enum McpRuntimeState {
    /// `AppConfig.mcp.enabled` was false at boot.
    Disabled,
    /// Bind succeeded; the server is serving requests.
    Running(ServerHandle),
    /// Enabled in config but bind / start failed at boot. Held so the
    /// UI can surface the error inline rather than silently saying
    /// "disabled".
    Failed(String),
}

/// Serialisable view of `McpRuntimeState` returned to the frontend via
/// the `mcp_status` Tauri command. Discriminated by `state` for the
/// same TypeScript pattern the existing `AppError` discriminated union
/// uses.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum McpStatus {
    Disabled,
    Running { bind_addr: String, bind_port: u16 },
    Failed { reason: String },
}

impl McpRuntimeState {
    pub fn status(&self) -> McpStatus {
        match self {
            McpRuntimeState::Disabled => McpStatus::Disabled,
            McpRuntimeState::Running(handle) => McpStatus::Running {
                bind_addr: handle.bind_addr.to_string(),
                bind_port: handle.bind_addr.port(),
            },
            McpRuntimeState::Failed(reason) => McpStatus::Failed {
                reason: reason.clone(),
            },
        }
    }
}

// ---------------------------------------------------------------------
// Tool input parameter shapes
// ---------------------------------------------------------------------
//
// Each tool that takes parameters uses a dedicated struct here so the
// generated JSON schema names the fields explicitly. Single-field tools
// still go through a struct rather than a bare `String` so the wire
// shape is uniformly `{ "field_name": "..." }` instead of positional.

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct StudyUidParams {
    /// DICOM Study Instance UID (`0020,000D`).
    pub study_instance_uid: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct SeriesUidParams {
    /// DICOM Series Instance UID (`0020,000E`).
    pub series_instance_uid: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct PeerIdParams {
    /// NightOwl-assigned peer UUID (from `list_peers`).
    pub peer_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct CreatePeerParams {
    /// Display name for the peer, shown in NightOwl's peer list.
    pub name: String,
    /// DICOM Application Entity Title of the peer: 1-16 printable ASCII characters, no leading or trailing whitespace.
    pub ae_title: String,
    /// Hostname or IP address the peer listens on.
    pub host: String,
    /// TCP port the peer listens on (1-65535).
    pub port: u16,
}

impl From<CreatePeerParams> for NewPeer {
    fn from(p: CreatePeerParams) -> Self {
        NewPeer {
            name: p.name,
            ae_title: p.ae_title,
            host: p.host,
            port: p.port,
        }
    }
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct UpdatePeerParams {
    /// NightOwl-assigned peer UUID to update (from `list_peers`).
    pub peer_id: String,
    /// Display name for the peer.
    pub name: String,
    /// DICOM Application Entity Title of the peer: 1-16 printable ASCII characters, no leading or trailing whitespace.
    pub ae_title: String,
    /// Hostname or IP address the peer listens on.
    pub host: String,
    /// TCP port the peer listens on (1-65535).
    pub port: u16,
}

impl From<UpdatePeerParams> for UpdatePeer {
    fn from(p: UpdatePeerParams) -> Self {
        UpdatePeer {
            id: p.peer_id,
            name: p.name,
            ae_title: p.ae_title,
            host: p.host,
            port: p.port,
        }
    }
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScuFindParams {
    /// NightOwl-assigned peer UUID (from `list_peers`).
    pub peer_id: String,
    /// `patient` for Patient Root Q/R; `study` for Study Root Q/R.
    pub root: QrRoot,
    /// Query/Retrieve level. PS3.4 Annex C.
    pub level: FindLevel,
    /// Matching keys. Empty fields become Universal Matching (return key
    /// only). Wildcards `*` and `?` allowed in patient_id / patient_name.
    #[serde(default)]
    pub keys: ScuQueryKeys,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScuMoveParams {
    /// NightOwl-assigned peer UUID (from `list_peers`).
    pub peer_id: String,
    pub root: QrRoot,
    pub level: FindLevel,
    #[serde(default)]
    pub keys: ScuQueryKeys,
    /// AE Title of the Move Destination. PS3.7 §9.1.4. Typically the
    /// requester itself; the responder must already know the destination
    /// by AE Title.
    pub destination_ae: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScuGetParams {
    /// NightOwl-assigned peer UUID (from `list_peers`).
    pub peer_id: String,
    pub root: QrRoot,
    pub level: FindLevel,
    #[serde(default)]
    pub keys: ScuQueryKeys,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScuStoreParams {
    /// NightOwl-assigned peer UUID (from `list_peers`).
    pub peer_id: String,
    /// Absolute filesystem paths to the DICOM Part-10 files to send.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ReadDicomFileParams {
    /// Absolute filesystem path to a DICOM Part-10 file to inspect.
    pub path: String,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ListActivityParams {
    /// Filter applied to the activity log. Every field is optional.
    pub filter: Option<ActivityFilter>,
}

/// Confirmation payload returned by the `delete_peer` tool.
/// `PeerStore::delete` returns `()` on success; this wraps the deleted
/// id so an LLM client gets a concrete confirmation object instead of
/// an empty result.
#[derive(Debug, Clone, Serialize)]
pub struct DeletePeerResult {
    pub id: String,
    pub deleted: bool,
}

// ---------------------------------------------------------------------
// Redacted config view returned by the `get_config` tool
// ---------------------------------------------------------------------

/// Public view of `AppConfig` returned through the MCP `get_config`
/// tool. We omit the nested `mcp` block because it is recursive metadata
/// (the LLM is already talking to the MCP server it would describe).
#[derive(Debug, Clone, Serialize)]
pub struct PublicConfig {
    pub local_ae_title: String,
    /// Port from `config.json`.
    pub listen_port: u16,
    /// Port the SCP is bound to. Differs from `listen_port` only when a
    /// debug build moved a busy port.
    pub bound_listen_port: u16,
    pub strict_called_ae: bool,
    pub store_dir: PathBuf,
}

impl PublicConfig {
    pub fn new(cfg: &AppConfig, bound_listen_port: u16) -> Self {
        Self {
            local_ae_title: cfg.local_ae_title.clone(),
            listen_port: cfg.listen_port,
            bound_listen_port,
            strict_called_ae: cfg.strict_called_ae,
            store_dir: cfg.store_dir.clone(),
        }
    }
}

// ---------------------------------------------------------------------
// The MCP handler
// ---------------------------------------------------------------------

/// Holds Arc-shared references to the same stores the Tauri commands
/// use, plus a snapshot of `AppConfig` taken at server-start time. The
/// snapshot is intentional: hot-reload of MCP settings is out of scope
/// for v1, so the LLM sees the boot-time AE Title for the lifetime of
/// the server.
///
/// `#[derive(Clone)]` is required because rmcp clones the handler per
/// session. All fields are cheap to clone: `Arc<T>` (one atomic
/// increment) and `AppHandle` (Tauri's own internal Arc).
#[derive(Clone)]
pub struct NightowlMcp {
    /// Tauri app handle, used by the SCU tools to emit DICOM activity
    /// events through `core::dimse::emit`. `Option` so the
    /// `core::mcp::tests::end_to_end_initialize` integration test can
    /// construct a handler without a Tauri runtime; production always
    /// passes `Some`. SCU tool calls return an internal error if it is
    /// `None`, which never happens in production.
    app: Option<AppHandle>,
    config: AppConfig,
    index: Arc<Index>,
    peers: Arc<PeerStore>,
    worklist: Arc<WorklistStore>,
    activity: Arc<ActivityLog>,
    /// DICOM SCP port bound when this server started. Reported by
    /// `get_config` next to the configured port.
    dicom_port: u16,
    /// Populated by the `#[tool_router]` macro and consumed by the
    /// `#[tool_handler]` impl below. The dead-code analyser does not
    /// see the macro-generated use site.
    #[allow(dead_code)]
    tool_router: ToolRouter<NightowlMcp>,
}

#[tool_router]
impl NightowlMcp {
    pub fn new(
        app: Option<AppHandle>,
        config: AppConfig,
        index: Arc<Index>,
        peers: Arc<PeerStore>,
        worklist: Arc<WorklistStore>,
        activity: Arc<ActivityLog>,
        dicom_port: u16,
    ) -> Self {
        Self {
            app,
            config,
            index,
            peers,
            worklist,
            activity,
            dicom_port,
            tool_router: Self::tool_router(),
        }
    }

    /// Returns a cloned `AppHandle` for SCU tools that need to emit
    /// activity events. Returns an internal error in the (test-only)
    /// case where the handler was constructed without a handle.
    fn require_app(&self) -> Result<AppHandle, McpError> {
        self.app.clone().ok_or_else(|| {
            McpError::internal_error(
                "SCU tools require a Tauri app handle; this server was \
                 constructed without one (test mode)."
                    .to_string(),
                None,
            )
        })
    }

    // ----- Read tools (11) -----

    #[tool(
        description = "Return NightOwl's effective configuration: local AE Title, DICOM listen port (configured and bound), store directory. Does NOT include the MCP server's own settings."
    )]
    fn get_config(&self) -> Result<CallToolResult, McpError> {
        ok_json(&PublicConfig::new(&self.config, self.dicom_port))
    }

    #[tool(
        description = "List every configured remote DICOM peer (Application Entity) with id, name, AE Title, host and port."
    )]
    fn list_peers(&self) -> Result<CallToolResult, McpError> {
        let peers = self.peers.list().map_err(to_mcp_err)?;
        ok_json(&peers)
    }

    #[tool(
        description = "List every DICOM study present in the local SOP Instance index. Returns patient demographics, study description, study date, modalities present, series count and instance count per study."
    )]
    fn list_studies(&self) -> Result<CallToolResult, McpError> {
        let studies = self.index.list_studies().map_err(to_mcp_err)?;
        ok_json(&studies)
    }

    #[tool(
        description = "List every series under the given Study Instance UID. Returns series UID, description, modality and instance count per series."
    )]
    fn list_series_for_study(
        &self,
        Parameters(params): Parameters<StudyUidParams>,
    ) -> Result<CallToolResult, McpError> {
        let rows = self
            .index
            .list_series_for_study(&params.study_instance_uid)
            .map_err(to_mcp_err)?;
        ok_json(&rows)
    }

    #[tool(
        description = "List every SOP Instance under the given Series Instance UID. Returns SOP Instance UID, SOP Class UID, transfer syntax, on-disk path and size for each instance."
    )]
    fn list_instances_for_series(
        &self,
        Parameters(params): Parameters<SeriesUidParams>,
    ) -> Result<CallToolResult, McpError> {
        let rows = self
            .index
            .list_instances_for_series(&params.series_instance_uid)
            .map_err(to_mcp_err)?;
        ok_json(&rows)
    }

    #[tool(description = "Return the total SOP Instance count in the local store index.")]
    fn count_instances(&self) -> Result<CallToolResult, McpError> {
        let n = self.index.total_instance_count().map_err(to_mcp_err)?;
        ok_json(&n)
    }

    #[tool(
        description = "Rescan the configured store directory: walk every file, ingest DICOM Part-10 files into the index, skip non-DICOM. Returns a ScanReport summarising the scan."
    )]
    async fn rescan_store(&self) -> Result<CallToolResult, McpError> {
        let idx = self.index.clone();
        let dir = self.config.store_dir.clone();
        let report = tauri::async_runtime::spawn_blocking(move || idx.rescan_dir(&dir))
            .await
            .map_err(|e| McpError::internal_error(format!("rescan join: {e}"), None))?
            .map_err(to_mcp_err)?;
        ok_json(&report)
    }

    #[tool(
        description = "Read a single DICOM Part-10 file from disk and return its full element set: file meta (transfer syntax, media storage SOP class/instance UID), plus every data element with its tag, keyword, VR, length and a rendered value. Sequence (SQ) elements are recursed — each carries a nested `items` array of its sub-elements. Binary elements (pixel data included) report a byte length and are never read into a value. `path` must be an absolute filesystem path."
    )]
    async fn read_dicom_file(
        &self,
        Parameters(params): Parameters<ReadDicomFileParams>,
    ) -> Result<CallToolResult, McpError> {
        let props = tauri::async_runtime::spawn_blocking(move || {
            read_dicom_properties(std::path::Path::new(&params.path))
        })
        .await
        .map_err(|e| McpError::internal_error(format!("read_dicom_file join: {e}"), None))?
        .map_err(to_mcp_err)?;
        ok_json(&props)
    }

    #[tool(description = "List every Modality Worklist (DMWL) scheduled procedure step entry.")]
    fn list_worklist(&self) -> Result<CallToolResult, McpError> {
        let rows = self.worklist.list().map_err(to_mcp_err)?;
        ok_json(&rows)
    }

    #[tool(
        description = "Return the total number of persisted activity log entries (every DIMSE association event NightOwl has seen, capped at 50,000)."
    )]
    fn count_activity(&self) -> Result<CallToolResult, McpError> {
        let n = self.activity.count().map_err(to_mcp_err)?;
        ok_json(&n)
    }

    #[tool(
        description = "Return a paginated, filtered page of activity log entries. The filter supports direction, status, peer AE Title, command, association id, free-text search, since-ms cutoff, limit (max 5000) and offset."
    )]
    fn list_activity(
        &self,
        Parameters(params): Parameters<ListActivityParams>,
    ) -> Result<CallToolResult, McpError> {
        let page = self
            .activity
            .list(params.filter.unwrap_or_default())
            .map_err(to_mcp_err)?;
        ok_json(&page)
    }

    // ----- Peer mutation tools (3) -----

    #[tool(
        description = "Create a new configured remote DICOM peer (Application Entity): name, AE Title, host and port. Rejects a duplicate AE Title. Returns the created peer including its assigned id."
    )]
    fn create_peer(
        &self,
        Parameters(params): Parameters<CreatePeerParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = self.peers.create(params.into()).map_err(to_mcp_err)?;
        ok_json(&peer)
    }

    #[tool(
        description = "Update an existing configured remote DICOM peer's name, AE Title, host and port. This is a full replace of those four fields, not a partial patch. Returns the updated peer."
    )]
    fn update_peer(
        &self,
        Parameters(params): Parameters<UpdatePeerParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = self.peers.update(params.into()).map_err(to_mcp_err)?;
        ok_json(&peer)
    }

    #[tool(description = "Delete a configured remote DICOM peer by id. This cannot be undone.")]
    fn delete_peer(
        &self,
        Parameters(params): Parameters<PeerIdParams>,
    ) -> Result<CallToolResult, McpError> {
        self.peers.delete(&params.peer_id).map_err(to_mcp_err)?;
        ok_json(&DeletePeerResult {
            id: params.peer_id,
            deleted: true,
        })
    }

    // ----- Active SCU tools (4) -----

    #[tool(
        description = "Send a DICOM C-ECHO (Verification SOP Class — the DICOM ping) to the given peer. Returns success, status code and elapsed milliseconds."
    )]
    async fn scu_echo(
        &self,
        Parameters(params): Parameters<PeerIdParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = resolve_peer(&self.peers, &params.peer_id).map_err(to_mcp_err)?;
        let local_ae = self.config.local_ae_title.clone();
        let app = self.require_app()?;
        let result = tauri::async_runtime::spawn_blocking(move || {
            let emitter = dimse::TauriEmitter::new(app);
            dimse::scu_echo(&emitter, &local_ae, &peer)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("scu_echo join: {e}"), None))?
        .map_err(to_mcp_err)?;
        ok_json(&result)
    }

    #[tool(
        description = "Send a DICOM C-FIND query (Patient Root or Study Root, level PATIENT/STUDY/SERIES/IMAGE) to the given peer. Returns matching identifiers."
    )]
    async fn scu_find(
        &self,
        Parameters(params): Parameters<ScuFindParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = resolve_peer(&self.peers, &params.peer_id).map_err(to_mcp_err)?;
        let local_ae = self.config.local_ae_title.clone();
        let app = self.require_app()?;
        let ScuFindParams {
            root, level, keys, ..
        } = params;
        let result = tauri::async_runtime::spawn_blocking(move || {
            let emitter = dimse::TauriEmitter::new(app);
            dimse::scu_find(&emitter, &local_ae, &peer, root, level, keys)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("scu_find join: {e}"), None))?
        .map_err(to_mcp_err)?;
        ok_json(&result)
    }

    #[tool(
        description = "Send a DICOM C-MOVE request to the given peer, asking it to transfer matching SOP Instances to the named destination AE. Returns completed / failed sub-operation counts and the final status."
    )]
    async fn scu_move(
        &self,
        Parameters(params): Parameters<ScuMoveParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = resolve_peer(&self.peers, &params.peer_id).map_err(to_mcp_err)?;
        let local_ae = self.config.local_ae_title.clone();
        let app = self.require_app()?;
        let ScuMoveParams {
            root,
            level,
            keys,
            destination_ae,
            ..
        } = params;
        let result = tauri::async_runtime::spawn_blocking(move || {
            let emitter = dimse::TauriEmitter::new(app);
            dimse::scu_move(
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
        .map_err(|e| McpError::internal_error(format!("scu_move join: {e}"), None))?
        .map_err(to_mcp_err)?;
        ok_json(&result)
    }

    #[tool(
        description = "Send a DICOM C-GET request to the given peer, pulling matching SOP Instances back over the SAME association and ingesting them into NightOwl's local store (they become searchable via list_studies / list_series). Returns completed / failed sub-operation counts, the final status, and the list of SOP Instance UIDs received."
    )]
    async fn scu_get(
        &self,
        Parameters(params): Parameters<ScuGetParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = resolve_peer(&self.peers, &params.peer_id).map_err(to_mcp_err)?;
        let local_ae = self.config.local_ae_title.clone();
        let store_dir = self.config.store_dir.clone();
        let index = self.index.clone();
        let app = self.require_app()?;
        let ScuGetParams {
            root, level, keys, ..
        } = params;
        let result = tauri::async_runtime::spawn_blocking(move || {
            let emitter = dimse::TauriEmitter::new(app);
            dimse::scu_get(
                &emitter, &index, &store_dir, &local_ae, &peer, root, level, keys,
            )
        })
        .await
        .map_err(|e| McpError::internal_error(format!("scu_get join: {e}"), None))?
        .map_err(to_mcp_err)?;
        ok_json(&result)
    }

    #[tool(
        description = "Send DICOM C-STORE for each given file to the given peer. Returns per-file outcome (success / failure / extracted SOP Instance UID / message)."
    )]
    async fn scu_store(
        &self,
        Parameters(params): Parameters<ScuStoreParams>,
    ) -> Result<CallToolResult, McpError> {
        let peer = resolve_peer(&self.peers, &params.peer_id).map_err(to_mcp_err)?;
        let local_ae = self.config.local_ae_title.clone();
        let app = self.require_app()?;
        let paths: Vec<PathBuf> = params.files.into_iter().map(PathBuf::from).collect();
        let outcomes = tauri::async_runtime::spawn_blocking(move || {
            let emitter = dimse::TauriEmitter::new(app);
            dimse::scu_store(&emitter, &local_ae, &peer, &paths)
        })
        .await
        .map_err(|e| McpError::internal_error(format!("scu_store join: {e}"), None))?
        .map_err(to_mcp_err)?;
        ok_json(&outcomes)
    }
}

#[tool_handler]
impl ServerHandler for NightowlMcp {
    fn get_info(&self) -> ServerConfig {
        // `ServerConfig` (`InitializeResult`) is `#[non_exhaustive]`
        // upstream, so we use the builder helpers rather than a struct
        // literal. Future rmcp versions may add fields without breaking
        // this construction.
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::default())
            .with_server_info(Implementation::from_build_env())
            .with_instructions(
                "NightOwl MCP server. Use the read tools to inspect peers, studies, \
                 series, instances, the modality worklist and the activity log. Use \
                 create_peer / update_peer / delete_peer to manage the configured \
                 peer list — these mutate NightOwl's local peers.json only, not any \
                 remote system. Use the scu_* tools to actively send C-ECHO / C-FIND \
                 / C-MOVE / C-GET / C-STORE to a configured peer (peer_id values come \
                 from `list_peers`). C-GET pulls SOP Instances directly into the local \
                 store and returns their UIDs; C-MOVE routes them to a named third-party \
                 destination and never touches the local store. NightOwl is a developer \
                 tool — do not use it against \
                 production PACS without explicit operator approval."
                    .to_string(),
            )
    }
}

// ---------------------------------------------------------------------
// Server lifecycle
// ---------------------------------------------------------------------

/// Binds the MCP HTTP service on `127.0.0.1:<config.mcp.port>` and spawns
/// the serve loop on the current tokio runtime.
///
/// Returns immediately with a `ServerHandle` carrying the actual bound
/// address (useful when `port == 0`, even though we currently always
/// require a non-zero port). Bind failure is returned as a Tauri error
/// rather than panicking — the caller in `lib.rs::setup` logs the error
/// and continues, treating MCP as ancillary.
pub async fn start_server(
    app: Option<AppHandle>,
    config: AppConfig,
    index: Arc<Index>,
    peers: Arc<PeerStore>,
    worklist: Arc<WorklistStore>,
    activity: Arc<ActivityLog>,
    options: ServeOptions,
) -> Result<ServerHandle, AppError> {
    let configured_port = config.mcp.port;
    let prototype = NightowlMcp::new(
        app,
        config,
        index,
        peers,
        worklist,
        activity,
        options.dicom_port,
    );

    let service = StreamableHttpService::new(
        move || Ok(prototype.clone()),
        LocalSessionManager::default().into(),
        StreamableHttpServerConfig::default(),
    );

    let router = axum::Router::new().nest_service("/mcp", service);

    let candidates = ports::candidate_ports(
        configured_port,
        options.allow_fallback,
        &[options.dicom_port],
    );
    let (std_listener, bound_port) = ports::bind_first_free(&candidates, |port| {
        std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
    })
    .map_err(|e| {
        AppError::Internal(format!(
            "mcp bind 127.0.0.1:{configured_port}{}: {e}",
            ports::tried_note(&candidates)
        ))
    })?;
    if bound_port != configured_port {
        tracing::warn!(
            configured = configured_port,
            bound = bound_port,
            "MCP configured port was busy; bound the next free port"
        );
    }
    std_listener
        .set_nonblocking(true)
        .map_err(|e| AppError::Internal(format!("mcp set_nonblocking: {e}")))?;
    let listener = TcpListener::from_std(std_listener)
        .map_err(|e| AppError::Internal(format!("mcp listener from_std: {e}")))?;
    let bind_addr = listener
        .local_addr()
        .unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], bound_port)));

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let serve_task = tokio::spawn(async move {
        let outcome = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                // Treat sender-dropped as "exit anyway" — equivalent to
                // an explicit shutdown signal. This avoids the serve
                // loop outliving the ServerHandle if the handle gets
                // dropped without an explicit shutdown call.
                let _ = shutdown_rx.await;
            })
            .await;
        if let Err(err) = outcome {
            tracing::error!(error = %err, "mcp serve loop exited with error");
        }
    });

    tracing::info!(%bind_addr, "MCP server listening on http://{bind_addr}/mcp");

    Ok(ServerHandle {
        bind_addr,
        shutdown: std::sync::Mutex::new(Some(shutdown_tx)),
        serve_task: std::sync::Mutex::new(Some(serve_task)),
    })
}

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

/// Looks up a peer by NightOwl id, returning a Validation error if the
/// id is unknown. Mirrors `resolve_peer` in `lib.rs` — duplicated rather
/// than imported because that helper lives in the Tauri command layer
/// and depends on `tauri::State`.
fn resolve_peer(peers: &PeerStore, id: &str) -> Result<super::peers::Peer, AppError> {
    peers
        .list()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::validation("peer_id", format!("unknown peer id {id}")))
}

/// Renders a serialisable value as a pretty-printed JSON string wrapped
/// in a single `ContentBlock::text(...)` entry. Pretty-printed because the
/// primary consumer is an LLM and the slightly larger payload is offset
/// by improved readability inside the model's context.
fn ok_json<T: Serialize>(value: &T) -> Result<CallToolResult, McpError> {
    let body = serde_json::to_string_pretty(value)
        .map_err(|e| McpError::internal_error(format!("serialise tool result: {e}"), None))?;
    Ok(CallToolResult::success(vec![ContentBlock::text(body)]))
}

/// Converts our internal `AppError` to the MCP `ErrorData` the SDK
/// expects. Validation errors map to `invalid_params` (the LLM is being
/// asked to fix its input); everything else maps to `internal_error`.
fn to_mcp_err(err: AppError) -> McpError {
    match err {
        AppError::Validation(v) => {
            McpError::invalid_params(format!("{}: {}", v.field, v.reason), None)
        }
        other => McpError::internal_error(other.to_string(), None),
    }
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------
//
// The tests exercise the per-tool dispatch shape without booting Tauri
// or the HTTP transport: each test opens a temp store, builds a thin
// NightowlMcp without a real AppHandle, and calls the tool method
// directly. Tests for SCU tools are NOT included here — they require a
// live peer and an AppHandle and are covered by the existing dimse
// integration tests.

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    // Smoke-test the helpers; the full tool path is exercised by the
    // integration verification described in PLAN-NEXT.md M24.

    #[test]
    fn to_mcp_err_maps_validation_to_invalid_params() {
        let err = AppError::validation("peer_id", "unknown");
        let mcp = to_mcp_err(err);
        // The exact code is rmcp-internal; we just check the message
        // contains the field name so an LLM can see what was wrong.
        assert!(format!("{mcp:?}").contains("peer_id"));
    }

    #[test]
    fn to_mcp_err_maps_other_to_internal_error() {
        let err = AppError::Internal("boom".to_string());
        let mcp = to_mcp_err(err);
        assert!(format!("{mcp:?}").contains("boom"));
    }

    #[test]
    fn ok_json_round_trips_through_call_tool_result() {
        #[derive(Serialize)]
        struct Sample {
            name: String,
            count: i32,
        }
        let result = ok_json(&Sample {
            name: "hi".into(),
            count: 7,
        })
        .expect("ok");

        // Extract the JSON body by serialising the result and parsing
        // the JSON-RPC envelope. This is more robust than depending on
        // CallToolResult's Debug representation, which is internal to
        // rmcp and may change between versions.
        let envelope = serde_json::to_value(&result).expect("serialise");
        let text = envelope
            .pointer("/content/0/text")
            .and_then(|v| v.as_str())
            .expect("text content present");

        let parsed: serde_json::Value = serde_json::from_str(text).expect("body is valid JSON");
        assert_eq!(parsed["name"], "hi");
        assert_eq!(parsed["count"], 7);
        // Pretty-printed: contains a newline between fields. A regression
        // to `to_string` (no formatting) would collapse this.
        assert!(text.contains('\n'));
    }

    #[test]
    fn public_config_drops_mcp_block() {
        let cfg = AppConfig::default_with_home(Path::new("/tmp"));
        let public = PublicConfig::new(&cfg, cfg.listen_port);
        let json = serde_json::to_string(&public).unwrap();
        assert!(!json.contains("mcp"));
        assert!(json.contains("local_ae_title"));
    }

    /// Builds a `NightowlMcp` backed by fresh, isolated stores in a temp
    /// directory, for tests that call tool methods directly without
    /// booting the HTTP transport or an AppHandle. The returned
    /// `TempDir` must be kept alive for the test's duration (it deletes
    /// the directory on drop).
    fn test_handler() -> (tempfile::TempDir, NightowlMcp) {
        let dir = tempfile::tempdir().expect("create temp dir");
        let index = std::sync::Arc::new(
            crate::core::store::Index::open(&dir.path().join("store.sqlite")).expect("open index"),
        );
        let peers = std::sync::Arc::new(
            crate::core::peers::PeerStore::open(&dir.path().join("peers.json"))
                .expect("open peers"),
        );
        let worklist = std::sync::Arc::new(
            crate::core::worklist::WorklistStore::open(&dir.path().join("worklist.sqlite"))
                .expect("open worklist"),
        );
        let activity = std::sync::Arc::new(
            crate::core::activity::ActivityLog::open(&dir.path().join("activity.sqlite"))
                .expect("open activity"),
        );
        let cfg = AppConfig::default_with_home(dir.path());
        let dicom_port = cfg.listen_port;
        let mcp = NightowlMcp::new(None, cfg, index, peers, worklist, activity, dicom_port);
        (dir, mcp)
    }

    /// Holds a busy port, then starts the MCP server configured on it with
    /// fallback allowed. The DICOM port is set to the next port, so the
    /// fallback must skip it. Checks the server moves into the span and
    /// reports the port it bound.
    #[tokio::test]
    async fn start_server_moves_past_a_busy_port_when_fallback_allowed() {
        let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("hold an ephemeral port");
        let busy = holder.local_addr().expect("holder address").port();
        let dicom_port = busy + 1;

        let tmp = tempfile::tempdir().expect("create temp dir");
        let index = std::sync::Arc::new(
            crate::core::store::Index::open(&tmp.path().join("store.sqlite")).expect("open index"),
        );
        let peers = std::sync::Arc::new(
            crate::core::peers::PeerStore::open(&tmp.path().join("peers.json"))
                .expect("open peers"),
        );
        let worklist = std::sync::Arc::new(
            crate::core::worklist::WorklistStore::open(&tmp.path().join("worklist.sqlite"))
                .expect("open worklist"),
        );
        let activity = std::sync::Arc::new(
            crate::core::activity::ActivityLog::open(&tmp.path().join("activity.sqlite"))
                .expect("open activity"),
        );

        let mut cfg = AppConfig::default_with_home(tmp.path());
        cfg.mcp = crate::core::config::McpConfig {
            enabled: true,
            port: busy,
        };

        let handle = start_server(
            None,
            cfg,
            index,
            peers,
            worklist,
            activity,
            ServeOptions {
                allow_fallback: true,
                dicom_port,
            },
        )
        .await
        .expect("start_server moves past the busy port");

        let bound = handle.bind_addr.port();
        assert!(
            bound > busy && bound <= busy + crate::core::ports::FALLBACK_SPAN,
            "bound {bound} is outside the fallback span after busy {busy}"
        );
        assert_ne!(bound, dicom_port, "fallback must skip the DICOM port");
        handle.shutdown().await;
    }

    /// Extracts and parses the JSON text body of a successful tool call
    /// result, mirroring the approach `ok_json_round_trips_through_call_tool_result`
    /// uses to avoid depending on `CallToolResult`'s internal Debug shape.
    fn tool_result_json(result: &CallToolResult) -> serde_json::Value {
        let envelope = serde_json::to_value(result).expect("serialise result");
        let text = envelope
            .pointer("/content/0/text")
            .and_then(|v| v.as_str())
            .expect("text content present");
        serde_json::from_str(text).expect("body is valid JSON")
    }

    #[test]
    fn create_peer_tool_then_list_peers_shows_it() {
        let (_dir, mcp) = test_handler();
        let created = mcp
            .create_peer(Parameters(CreatePeerParams {
                name: "Test SCP".to_string(),
                ae_title: "TESTSCP".to_string(),
                host: "localhost".to_string(),
                port: 11113,
            }))
            .expect("create_peer succeeds");
        let created = tool_result_json(&created);
        assert_eq!(created["ae_title"], "TESTSCP");
        assert!(created["id"].as_str().is_some_and(|id| !id.is_empty()));

        let listed = mcp.list_peers().expect("list_peers succeeds");
        let listed = tool_result_json(&listed);
        assert_eq!(listed.as_array().expect("array").len(), 1);
    }

    #[test]
    fn create_peer_tool_duplicate_ae_title_returns_invalid_params() {
        let (_dir, mcp) = test_handler();
        mcp.create_peer(Parameters(CreatePeerParams {
            name: "First".to_string(),
            ae_title: "DUP".to_string(),
            host: "localhost".to_string(),
            port: 11113,
        }))
        .expect("first create_peer succeeds");

        let err = mcp
            .create_peer(Parameters(CreatePeerParams {
                name: "Second".to_string(),
                ae_title: "DUP".to_string(),
                host: "localhost".to_string(),
                port: 11114,
            }))
            .expect_err("duplicate AE title should fail");
        assert!(format!("{err:?}").contains("ae_title"));
    }

    #[test]
    fn update_peer_tool_changes_fields() {
        let (_dir, mcp) = test_handler();
        let created = mcp
            .create_peer(Parameters(CreatePeerParams {
                name: "Original".to_string(),
                ae_title: "ORIG".to_string(),
                host: "localhost".to_string(),
                port: 11113,
            }))
            .expect("create_peer succeeds");
        let id = tool_result_json(&created)["id"]
            .as_str()
            .expect("id present")
            .to_string();

        let updated = mcp
            .update_peer(Parameters(UpdatePeerParams {
                peer_id: id.clone(),
                name: "Renamed".to_string(),
                ae_title: "RENAMED".to_string(),
                host: "192.168.1.5".to_string(),
                port: 4242,
            }))
            .expect("update_peer succeeds");
        let updated = tool_result_json(&updated);
        assert_eq!(updated["id"], id);
        assert_eq!(updated["name"], "Renamed");
        assert_eq!(updated["ae_title"], "RENAMED");
        assert_eq!(updated["port"], 4242);
    }

    #[test]
    fn delete_peer_tool_removes_peer_then_second_delete_errors() {
        let (_dir, mcp) = test_handler();
        let created = mcp
            .create_peer(Parameters(CreatePeerParams {
                name: "To delete".to_string(),
                ae_title: "DEL".to_string(),
                host: "localhost".to_string(),
                port: 11113,
            }))
            .expect("create_peer succeeds");
        let id = tool_result_json(&created)["id"]
            .as_str()
            .expect("id present")
            .to_string();

        let deleted = mcp
            .delete_peer(Parameters(PeerIdParams {
                peer_id: id.clone(),
            }))
            .expect("delete_peer succeeds");
        let deleted = tool_result_json(&deleted);
        assert_eq!(deleted["id"], id);
        assert_eq!(deleted["deleted"], true);

        let err = mcp
            .delete_peer(Parameters(PeerIdParams { peer_id: id }))
            .expect_err("second delete of the same id should fail");
        assert!(format!("{err:?}").contains("id"));
    }

    #[test]
    fn create_peer_and_update_peer_tool_input_schemas_include_expected_fields() {
        let router = NightowlMcp::tool_router();
        for (tool_name, needles) in [
            (
                "create_peer",
                ["name", "ae_title", "host", "port"].as_slice(),
            ),
            (
                "update_peer",
                ["peer_id", "name", "ae_title", "host", "port"].as_slice(),
            ),
        ] {
            let tool = router
                .get(tool_name)
                .unwrap_or_else(|| panic!("{tool_name} tool registered"));
            let schema = serde_json::to_string(&tool.input_schema).expect("serialise input schema");
            for needle in needles {
                assert!(
                    schema.contains(needle),
                    "{tool_name} input schema is missing field `{needle}`: {schema}",
                );
            }
        }
    }

    /// Every tool advertised in the M24 plan must register through the
    /// `#[tool]` macro expansion. This test catches accidental drops
    /// (e.g. a macro typo that silently omits a method from the router)
    /// without needing to boot the HTTP transport or mock an AppHandle.
    /// The static `Self::tool_router()` constructor generated by
    /// `#[tool_router]` returns a `ToolRouter<Self>` we can introspect.
    #[test]
    fn tool_router_registers_every_documented_tool() {
        let router = NightowlMcp::tool_router();
        let expected = [
            "get_config",
            "list_peers",
            "create_peer",
            "update_peer",
            "delete_peer",
            "list_studies",
            "list_series_for_study",
            "list_instances_for_series",
            "count_instances",
            "rescan_store",
            "read_dicom_file",
            "list_worklist",
            "list_activity",
            "count_activity",
            "scu_echo",
            "scu_find",
            "scu_move",
            "scu_get",
            "scu_store",
        ];
        for name in expected {
            assert!(
                router.has_route(name),
                "MCP tool `{name}` is missing from the router — \
                 the #[tool] macro likely failed to register it.",
            );
        }
        // Reverse direction: catch tools that exist but are not
        // documented. A new tool added without updating this list and
        // the PLAN-NEXT.md M24 entry is a documentation drift bug.
        let registered: Vec<String> = router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert_eq!(
            registered.len(),
            expected.len(),
            "tool count drifted: expected {} ({:?}), router has {} ({:?})",
            expected.len(),
            expected,
            registered.len(),
            registered,
        );
    }

    /// End-to-end smoke test: boot the real MCP server on a random
    /// loopback port, POST a JSON-RPC `initialize` request via HTTP,
    /// and assert the response contains `serverInfo`. Verifies the
    /// entire rmcp + axum + JSON-RPC wiring without going through
    /// Claude Code or any other external client.
    ///
    /// The handler is constructed with `None` for the Tauri app handle
    /// (production always passes `Some`). All read tools work without
    /// it; the four SCU tools would return an internal error if called,
    /// which is fine — we only exercise the protocol envelope here.
    #[tokio::test]
    async fn end_to_end_initialize_returns_server_info() {
        // reqwest panics without a rustls provider. `run()` installs one for
        // the app, so this test needs the same setup.
        crate::core::updater::install_tls_provider();
        let tmp = std::env::temp_dir().join(format!(
            "nightowl-mcp-e2e-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();

        let index = std::sync::Arc::new(
            crate::core::store::Index::open(&tmp.join("store.sqlite")).expect("open index"),
        );
        let peers = std::sync::Arc::new(
            crate::core::peers::PeerStore::open(&tmp.join("peers.json")).expect("open peers"),
        );
        let worklist = std::sync::Arc::new(
            crate::core::worklist::WorklistStore::open(&tmp.join("worklist.sqlite"))
                .expect("open worklist"),
        );
        let activity = std::sync::Arc::new(
            crate::core::activity::ActivityLog::open(&tmp.join("activity.sqlite"))
                .expect("open activity"),
        );

        // Port 0 → OS picks a free ephemeral port. The actual bound
        // address comes back via `handle.bind_addr`.
        let mut cfg = AppConfig::default_with_home(&tmp);
        cfg.mcp = crate::core::config::McpConfig {
            enabled: true,
            port: 0,
        };

        let dicom_port = cfg.listen_port;
        let handle = start_server(
            None,
            cfg,
            index,
            peers,
            worklist,
            activity,
            ServeOptions {
                allow_fallback: false,
                dicom_port,
            },
        )
        .await
        .expect("start_server");
        let bind = handle.bind_addr;

        // JSON-RPC initialize. The protocol version is the original MCP
        // spec version — still accepted by rmcp 3.9's version negotiation.
        // The Mcp-Protocol-Version header is required by rmcp's streamable
        // HTTP transport for initialize requests.
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "nightowl-test", "version": "0.0.0" }
            }
        });

        let client = reqwest::Client::new();
        let response = client
            .post(format!("http://{bind}/mcp"))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .json(&body)
            .send()
            .await
            .expect("HTTP POST initialize");

        assert!(
            response.status().is_success(),
            "initialize HTTP status: {}",
            response.status(),
        );
        let body = response.text().await.expect("read body");
        // The server may respond with plain JSON or with an SSE stream
        // (`data: {...}\n\n`). Either way, a successful initialise
        // result contains `serverInfo` — a substring match is enough
        // to confirm the wiring without coupling to the exact wire
        // format.
        assert!(
            body.contains("serverInfo"),
            "initialize response missing serverInfo. Body was:\n{body}",
        );

        handle.shutdown().await;

        // Best-effort cleanup; failure is harmless (temp).
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Sanity-check the schemars-derived input schema for a tool that
    /// takes a non-trivial structured input. If `JsonSchema` ever stops
    /// being derived on `ScuQueryKeys` or its surrounding wrapper, the
    /// rmcp macro will fall back to an `any` schema and clients lose
    /// per-field hinting. We assert the schema mentions the field names
    /// rather than depending on the exact JSON Schema spelling, which
    /// can vary between schemars releases.
    #[test]
    fn scu_find_tool_input_schema_includes_query_fields() {
        let router = NightowlMcp::tool_router();
        let tool = router.get("scu_find").expect("scu_find tool registered");
        let schema = serde_json::to_string(&tool.input_schema).expect("serialise input schema");
        for needle in [
            "peer_id",
            "root",
            "level",
            "keys",
            "patient_id",
            "study_instance_uid",
        ] {
            assert!(
                schema.contains(needle),
                "scu_find input schema is missing field `{needle}`: {schema}",
            );
        }
    }
}
