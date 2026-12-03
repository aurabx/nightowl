import type { WorklistEntry } from "../lib/api";
import { dicomDay, formatDicomTime, worklistForDay } from "../lib/overview";
import { Panel, PANEL_ACTION_CLASS } from "./Panel";

interface TodaysWorklistProps {
  entries: WorklistEntry[] | null;
  onOpen: () => void;
}

/** Modality Worklist steps scheduled for today, earliest first. */
export function TodaysWorklist({ entries, onOpen }: TodaysWorklistProps) {
  const today = entries === null ? null : worklistForDay(entries, dicomDay(new Date()));

  return (
    <Panel
      title="Worklist today"
      action={
        <button type="button" onClick={onOpen} className={PANEL_ACTION_CLASS}>
          Open Worklist
        </button>
      }
    >
      {today === null ? (
        <p className="text-sm text-slate-500">Loading...</p>
      ) : today.length === 0 ? (
        <p className="text-sm text-slate-500">Nothing scheduled for today.</p>
      ) : (
        <ul className="divide-y divide-slate-800/70">
          {today.map((entry) => (
            <li key={entry.id} className="flex items-baseline gap-3 py-2 text-xs">
              <span className="w-12 shrink-0 font-mono text-slate-300">
                {formatDicomTime(entry.scheduled_procedure_step_start_time) ?? "No time"}
              </span>
              <span className="min-w-0 flex-1 truncate text-slate-200">{entry.patient_name}</span>
              <span className="shrink-0 font-mono text-sky-300">{entry.modality}</span>
              <span className="shrink-0 truncate font-mono text-slate-500">
                {entry.scheduled_station_ae_title}
              </span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
