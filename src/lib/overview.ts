// Pure helpers for the Overview page. None of these call the backend, so
// each one takes plain values and returns plain values.

import type {
  ActivityEvent,
  McpStatus,
  ScpStatus,
  StudyRow,
  WorklistEntry,
} from "./api";

/** Studies and instance count read from the local store. */
export interface StoreSummary {
  studies: StudyRow[];
  instanceCount: number;
}

/** Event and error counts for the last 24 hours of activity. */
export interface ActivitySummary {
  total24h: number;
  errors24h: number;
}

/** Health of one peer, taken from its latest C-ECHO result. */
export interface PeerHealth {
  status: "success" | "error";
  timestampMs: number;
  message: string;
}

export type Tone = "ok" | "warn" | "error" | "neutral";

/** Text and tone for one status tile. A null value means it has not loaded. */
export interface TileContent {
  value: string;
  detail: string;
  tone: Tone;
}

export interface SetupStep {
  id: "peer" | "study" | "mcp";
  done: boolean;
  /** Required steps decide whether the setup checklist is still shown. */
  required: boolean;
}

const MS_PER_MINUTE = 60_000;

/** Local calendar day as a DICOM DA value (YYYYMMDD). */
export function dicomDay(date: Date): string {
  const yyyy = String(date.getFullYear()).padStart(4, "0");
  const mm = String(date.getMonth() + 1).padStart(2, "0");
  const dd = String(date.getDate()).padStart(2, "0");
  return `${yyyy}${mm}${dd}`;
}

/** Worklist steps scheduled for `day` (YYYYMMDD), earliest first. Steps without a start time sort first. */
export function worklistForDay(
  entries: WorklistEntry[],
  day: string,
): WorklistEntry[] {
  return entries
    .filter((entry) => entry.scheduled_procedure_step_start_date === day)
    .sort((a, b) =>
      (a.scheduled_procedure_step_start_time ?? "").localeCompare(
        b.scheduled_procedure_step_start_time ?? "",
      ),
    );
}

/** Newest studies first, up to `count`. Undated studies sort last. */
export function latestStudies(studies: StudyRow[], count: number): StudyRow[] {
  return [...studies]
    .sort((a, b) => (b.study_date ?? "").localeCompare(a.study_date ?? ""))
    .slice(0, count);
}

export function peerHealthFromEcho(
  success: boolean,
  message: string,
  timestampMs: number,
): PeerHealth {
  return { status: success ? "success" : "error", timestampMs, message };
}

/**
 * Reads a C-ECHO result from the activity stream or log. Only the SCU
 * response carries a success or error status, so other events return null.
 */
export function peerHealthFromActivity(event: ActivityEvent): PeerHealth | null {
  if (event.command !== "C-ECHO-RSP" || event.direction !== "inbound") {
    return null;
  }
  if (event.status !== "success" && event.status !== "error") {
    return null;
  }
  return {
    status: event.status,
    timestampMs: event.timestamp_ms,
    message: event.message,
  };
}

export function scpTile(scp: ScpStatus | null): TileContent | null {
  if (!scp) return null;
  if (!scp.listening || scp.bind_port === null) {
    return {
      value: "Not listening",
      detail: "The last rebind failed. Save a working config in Settings.",
      tone: "error",
    };
  }
  return {
    value: "Listening",
    detail: `${scp.ae_title} on port ${scp.bind_port}`,
    tone: "ok",
  };
}

export function mcpTile(mcp: McpStatus | null): TileContent | null {
  if (!mcp) return null;
  switch (mcp.state) {
    case "running":
      return { value: "Running", detail: mcp.bind_addr, tone: "ok" };
    case "failed":
      return { value: "Failed", detail: mcp.reason, tone: "error" };
    case "disabled":
      return { value: "Disabled", detail: "Turn it on in MCP.", tone: "neutral" };
  }
}

export function storeTile(store: StoreSummary | null): TileContent | null {
  if (!store) return null;
  return {
    value: `${store.instanceCount.toLocaleString()} instances`,
    detail: `${store.studies.length.toLocaleString()} studies`,
    tone: "neutral",
  };
}

export function activityTile(
  activity: ActivitySummary | null,
): TileContent | null {
  if (!activity) return null;
  return {
    value: `${activity.total24h.toLocaleString()} events`,
    detail: `${activity.errors24h.toLocaleString()} errors`,
    tone: activity.errors24h > 0 ? "warn" : "neutral",
  };
}

export function setupSteps(input: {
  peerCount: number;
  studyCount: number;
  mcpRunning: boolean;
}): SetupStep[] {
  return [
    { id: "peer", done: input.peerCount > 0, required: true },
    { id: "study", done: input.studyCount > 0, required: true },
    { id: "mcp", done: input.mcpRunning, required: false },
  ];
}

/** True when every required setup step is done. The checklist then hides. */
export function setupComplete(steps: SetupStep[]): boolean {
  return steps.every((step) => step.done || !step.required);
}

/** Relative time such as "just now", "5m ago", "3h ago" or "2d ago". */
export function formatRelative(timestampMs: number, nowMs: number): string {
  // A clock change can put the timestamp slightly ahead of `now`.
  const minutes = Math.floor(Math.max(0, nowMs - timestampMs) / MS_PER_MINUTE);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  return `${Math.floor(hours / 24)}d ago`;
}

/** Local wall-clock time as HH:MM:SS. */
export function formatClock(timestampMs: number): string {
  const d = new Date(timestampMs);
  return [d.getHours(), d.getMinutes(), d.getSeconds()]
    .map((part) => String(part).padStart(2, "0"))
    .join(":");
}

/** DICOM DA value (YYYYMMDD) as YYYY-MM-DD. Other values pass through unchanged. */
export function formatDicomDate(value: string): string {
  return /^\d{8}$/.test(value)
    ? `${value.slice(0, 4)}-${value.slice(4, 6)}-${value.slice(6, 8)}`
    : value;
}

/** DICOM TM value (HHMMSS with optional fraction) as HH:MM. Null when absent or malformed. */
export function formatDicomTime(value: string | null): string | null {
  if (value === null || !/^\d{4}/.test(value)) return null;
  return `${value.slice(0, 2)}:${value.slice(2, 4)}`;
}
