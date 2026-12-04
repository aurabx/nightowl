// Typed bindings to the Tauri backend.
//
// Field names match the Rust `AppConfig` struct exactly (snake_case on
// both sides) so the JSON wire format and the on-disk `config.json` use
// one shared vocabulary.

import { invoke } from "@tauri-apps/api/core";

export interface McpConfig {
  enabled: boolean;
  port: number;
}

export interface AppConfig {
  local_ae_title: string;
  listen_port: number;
  strict_called_ae: boolean;
  store_dir: string;
  mcp: McpConfig;
}

// Shape of the error object the backend rejects with. See
// `src-tauri/src/core/error.rs` — discriminated union on `kind`.
export type AppError =
  | { kind: "Io"; message: string }
  | { kind: "Json"; message: string }
  | { kind: "Validation"; message: { field: string; reason: string } }
  | { kind: "Tauri"; message: string }
  | { kind: "Database"; message: string }
  | { kind: "DicomParse"; message: string }
  | { kind: "Update"; message: string }
  | { kind: "Internal"; message: string };

// --- Local store (M2) -------------------------------------------------

export interface ScanReport {
  files_seen: number;
  files_inserted: number;
  files_updated: number;
  files_skipped: number;
  files_errored: number;
  elapsed_ms: number;
}

export interface StudyRow {
  study_instance_uid: string;
  patient_id: string;
  patient_name: string | null;
  study_description: string | null;
  study_date: string | null;
  modalities: string | null;
  series_count: number;
  instance_count: number;
}

export interface SeriesRow {
  series_instance_uid: string;
  study_instance_uid: string;
  series_description: string | null;
  modality: string | null;
  instance_count: number;
}

export interface InstanceRow {
  sop_instance_uid: string;
  series_instance_uid: string;
  sop_class_uid: string;
  transfer_syntax_uid: string;
  file_path: string;
  size_bytes: number;
}

// --- DICOM file inspector --------------------------------------------

/** One item within a sequence, mirrors `core::inspect::DicomItem`. */
export interface DicomItem {
  elements: DicomElement[];
}

/** One DICOM element, mirrors `core::inspect::DicomElement`. Sequence
 * (`SQ`) elements carry their nested items; leaves omit `items`. */
export interface DicomElement {
  tag: string;
  group: number;
  element: number;
  name: string;
  vr: string;
  length: number | null;
  value: string;
  items?: DicomItem[];
}

/** Mirrors `core::inspect::DicomFileProperties`. */
export interface DicomFileProperties {
  file_path: string;
  file_name: string;
  size_bytes: number;
  transfer_syntax_uid: string;
  media_storage_sop_class_uid: string;
  media_storage_sop_instance_uid: string;
  element_count: number;
  elements: DicomElement[];
}

export function isAppError(err: unknown): err is AppError {
  return (
    typeof err === "object" &&
    err !== null &&
    typeof (err as { kind?: unknown }).kind === "string"
  );
}

/** Human-readable summary used for general error display. */
export function formatError(err: unknown): string {
  if (isAppError(err)) {
    if (err.kind === "Validation") {
      return `${err.message.field}: ${err.message.reason}`;
    }
    return `${err.kind}: ${err.message}`;
  }
  return String(err);
}

export function getConfig(): Promise<AppConfig> {
  return invoke<AppConfig>("get_config");
}

export function saveConfig(cfg: AppConfig): Promise<AppConfig> {
  return invoke<AppConfig>("save_config", { cfg });
}

// --- SCP status (Overview) -------------------------------------------

/** Mirrors `core::dimse::ScpStatus`. `bind_port` is null when no listener is held. */
export interface ScpStatus {
  listening: boolean;
  bind_port: number | null;
  ae_title: string;
}

export function scpStatus(): Promise<ScpStatus> {
  return invoke<ScpStatus>("scp_status");
}

// --- MCP server (M24) ------------------------------------------------

/** Discriminated union mirroring `core::mcp::McpStatus`. */
export type McpStatus =
  | { state: "disabled" }
  | { state: "running"; bind_addr: string; bind_port: number }
  | { state: "failed"; reason: string };

export function mcpStatus(): Promise<McpStatus> {
  return invoke<McpStatus>("mcp_status");
}

export function ping(): Promise<string> {
  return invoke<string>("ping");
}

export function openUrl(url: string): Promise<void> {
  return invoke<void>("open_url", { url });
}

// --- App updates ------------------------------------------------------

/** A release newer than the running build. */
export interface UpdateInfo {
  current_version: string;
  version: string;
}

/** Resolves to `true` when this build can update itself in place. */
export function updatesSupported(): Promise<boolean> {
  return invoke<boolean>("updates_supported");
}

/** Resolves to the newer release, or `null` when this build is the newest. */
export function checkForUpdate(): Promise<UpdateInfo | null> {
  return invoke<UpdateInfo | null>("check_for_update");
}

/**
 * Downloads, verifies, and installs the release named by `version`, then
 * restarts the app. Rejects if the newest release is no longer `version`.
 * The restart ends the process, so the promise does not resolve on success.
 */
export function installUpdate(version: string): Promise<void> {
  return invoke<void>("install_update", { version });
}

// --- Local store (M2) -------------------------------------------------

export function rescanStore(): Promise<ScanReport> {
  return invoke<ScanReport>("rescan_store");
}

export function listStudies(): Promise<StudyRow[]> {
  return invoke<StudyRow[]>("list_studies");
}

/** Reads the full top-level element set of a single DICOM file. The
 * `path` is an absolute filesystem path (from a drop event). */
export function readDicomFile(path: string): Promise<DicomFileProperties> {
  return invoke<DicomFileProperties>("read_dicom_file", { path });
}

export function listSeriesForStudy(studyUid: string): Promise<SeriesRow[]> {
  return invoke<SeriesRow[]>("list_series_for_study", { studyUid });
}

export function listInstancesForSeries(seriesUid: string): Promise<InstanceRow[]> {
  return invoke<InstanceRow[]>("list_instances_for_series", { seriesUid });
}

export function totalInstanceCount(): Promise<number> {
  return invoke<number>("total_instance_count");
}

/** Expands a list of study UIDs into the absolute paths of every SOP
 * Instance in those studies. Used by the SCU C-STORE form so users pick
 * studies from the local store rather than typing paths. */
export function listInstanceFilesForStudies(
  studyUids: string[],
): Promise<string[]> {
  return invoke<string[]>("list_instance_files_for_studies", { studyUids });
}

// --- Activity log (M9) ------------------------------------------------

export type ActivityDirection = "inbound" | "outbound" | "info";
export type ActivityStatus = "info" | "success" | "warning" | "error";

/** Matches PersistedActivityEvent + ActivityEvent flattened on the wire. */
export interface ActivityEvent {
  id: number;
  timestamp_ms: number;
  direction: ActivityDirection;
  peer_ae_title: string | null;
  peer_host: string | null;
  command: string | null;
  status: ActivityStatus;
  message: string;
  association_id: string;
}

export interface ActivityFilter {
  direction?: ActivityDirection;
  status?: ActivityStatus;
  peer_ae_title?: string;
  command?: string;
  association_id?: string;
  search?: string;
  since_ms?: number;
  limit?: number;
  offset?: number;
}

export interface ActivityPage {
  events: ActivityEvent[];
  total: number;
}

export function listActivity(filter?: ActivityFilter): Promise<ActivityPage> {
  return invoke<ActivityPage>("list_activity", { filter });
}

export function clearActivity(): Promise<void> {
  return invoke<void>("clear_activity");
}

export function activityCount(): Promise<number> {
  return invoke<number>("activity_count");
}

// --- Peers (M7) ------------------------------------------------------

export interface Peer {
  id: string;
  name: string;
  ae_title: string;
  host: string;
  port: number;
}

export interface NewPeer {
  name: string;
  ae_title: string;
  host: string;
  port: number;
}

export interface UpdatePeer {
  id: string;
  name: string;
  ae_title: string;
  host: string;
  port: number;
}

export function listPeers(): Promise<Peer[]> {
  return invoke<Peer[]>("list_peers");
}

export function createPeer(peer: NewPeer): Promise<Peer> {
  return invoke<Peer>("create_peer", { peer });
}

export function updatePeer(peer: UpdatePeer): Promise<Peer> {
  return invoke<Peer>("update_peer", { peer });
}

export function deletePeer(id: string): Promise<void> {
  return invoke<void>("delete_peer", { id });
}

// --- SCU operations (M8) ---------------------------------------------

export type QrRoot = "patient" | "study";
export type QrLevel = "PATIENT" | "STUDY" | "SERIES" | "IMAGE";

export interface ScuQueryKeys {
  patient_id?: string;
  patient_name?: string;
  study_instance_uid?: string;
  study_date?: string;
  modality?: string;
  series_instance_uid?: string;
  sop_instance_uid?: string;
  /** Empty-valued tag names to also include as return keys. */
  return_keys?: string[];
}

export interface ScuEchoResult {
  success: boolean;
  status: number;
  elapsed_ms: number;
  message: string;
}

export interface ScuFindMatch {
  fields: Record<string, string>;
}

export interface ScuFindResult {
  matches: ScuFindMatch[];
  elapsed_ms: number;
}

export interface ScuMoveResult {
  completed: number;
  failed: number;
  status: number;
  status_label: string;
  elapsed_ms: number;
}

export interface ScuGetResult {
  completed: number;
  failed: number;
  status: number;
  status_label: string;
  /**
   * SOP Instance UIDs successfully ingested from the peer during this
   * C-GET. Unlike C-MOVE (where the SCU never sees the sub-ops), the
   * C-GET SCU receives every instance directly and can enumerate them.
   */
  received_sop_instance_uids: string[];
  elapsed_ms: number;
}

export interface ScuStoreOutcome {
  file: string;
  success: boolean;
  sop_instance_uid: string | null;
  message: string;
}

export function scuEcho(peerId: string): Promise<ScuEchoResult> {
  return invoke<ScuEchoResult>("scu_echo_cmd", { peerId });
}

export function scuFind(
  peerId: string,
  root: QrRoot,
  level: QrLevel,
  keys: ScuQueryKeys,
): Promise<ScuFindResult> {
  return invoke<ScuFindResult>("scu_find_cmd", { peerId, root, level, keys });
}

export function scuMove(
  peerId: string,
  root: QrRoot,
  level: QrLevel,
  keys: ScuQueryKeys,
  destinationAe: string,
): Promise<ScuMoveResult> {
  return invoke<ScuMoveResult>("scu_move_cmd", {
    peerId,
    root,
    level,
    keys,
    destinationAe,
  });
}

export function scuGet(
  peerId: string,
  root: QrRoot,
  level: QrLevel,
  keys: ScuQueryKeys,
): Promise<ScuGetResult> {
  return invoke<ScuGetResult>("scu_get_cmd", { peerId, root, level, keys });
}

export function scuStore(
  peerId: string,
  files: string[],
): Promise<ScuStoreOutcome[]> {
  return invoke<ScuStoreOutcome[]>("scu_store_cmd", { peerId, files });
}

// --- Worklist (M11) --------------------------------------------------

export interface WorklistEntry {
  id: string;
  accession_number: string;
  patient_id: string;
  patient_name: string;
  patient_birth_date: string | null;
  patient_sex: string | null;
  study_instance_uid: string;
  requested_procedure_id: string | null;
  requested_procedure_description: string | null;
  scheduled_station_ae_title: string;
  scheduled_procedure_step_start_date: string;
  scheduled_procedure_step_start_time: string | null;
  scheduled_procedure_step_id: string;
  scheduled_procedure_step_description: string | null;
  modality: string;
}

export interface NewWorklistEntry {
  accession_number: string;
  patient_id: string;
  patient_name: string;
  patient_birth_date?: string;
  patient_sex?: string;
  study_instance_uid?: string;
  requested_procedure_id?: string;
  requested_procedure_description?: string;
  scheduled_station_ae_title: string;
  scheduled_procedure_step_start_date: string;
  scheduled_procedure_step_start_time?: string;
  scheduled_procedure_step_id?: string;
  scheduled_procedure_step_description?: string;
  modality: string;
}

export function listWorklist(): Promise<WorklistEntry[]> {
  return invoke<WorklistEntry[]>("list_worklist");
}

export function createWorklistEntry(entry: NewWorklistEntry): Promise<WorklistEntry> {
  return invoke<WorklistEntry>("create_worklist_entry", { entry });
}

export function updateWorklistEntry(entry: WorklistEntry): Promise<WorklistEntry> {
  return invoke<WorklistEntry>("update_worklist_entry", { entry });
}

export function deleteWorklistEntry(id: string): Promise<void> {
  return invoke<void>("delete_worklist_entry", { id });
}

// --- CLI install (Settings → Command Line) ----------------------------

// Mirrors `core::cli_install::CliInstallStatus`. The desktop binary
// doubles as the CLI; "installing" puts a `nightowl-cli` entry on $PATH
// that resolves to it.
export type CliInstallState =
  | "installed"
  | "stale"
  | "not_installed"
  | "unsupported";

export interface CliInstallStatus {
  platform: string;
  binary_path: string;
  install_path: string | null;
  status: CliInstallState;
  path_hint: string | null;
}

export function cliInstallStatus(): Promise<CliInstallStatus> {
  return invoke<CliInstallStatus>("cli_install_status");
}

// Resolves to the path the CLI entry was created at.
export function cliInstall(): Promise<string> {
  return invoke<string>("cli_install_install");
}

// Resolves to a human-readable description of what was removed.
export function cliUninstall(): Promise<string> {
  return invoke<string>("cli_install_uninstall");
}
