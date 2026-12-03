import type { StudyRow } from "../lib/api";
import { formatDicomDate, latestStudies } from "../lib/overview";
import { Panel, PANEL_ACTION_CLASS } from "./Panel";

const RECENT_COUNT = 5;

interface RecentStudiesProps {
  studies: StudyRow[] | null;
  onOpen: () => void;
}

/** The newest studies in the local store. */
export function RecentStudies({ studies, onOpen }: RecentStudiesProps) {
  return (
    <Panel
      title="Recent studies"
      action={
        <button type="button" onClick={onOpen} className={PANEL_ACTION_CLASS}>
          Open Store
        </button>
      }
    >
      {studies === null ? (
        <p className="text-sm text-slate-500">Loading...</p>
      ) : studies.length === 0 ? (
        <p className="text-sm text-slate-500">
          The store is empty. Rescan it, or send studies with C-STORE.
        </p>
      ) : (
        <ul className="divide-y divide-slate-800/70">
          {latestStudies(studies, RECENT_COUNT).map((study) => (
            <li key={study.study_instance_uid} className="flex items-baseline gap-3 py-2 text-xs">
              <span className="w-20 shrink-0 font-mono text-slate-500">
                {study.study_date ? formatDicomDate(study.study_date) : "No date"}
              </span>
              <span className="min-w-0 flex-1 truncate text-slate-200">
                {study.patient_name ?? study.patient_id}
              </span>
              <span className="min-w-0 flex-1 truncate text-slate-400">
                {study.study_description ?? "No description"}
              </span>
              <span className="shrink-0 font-mono text-sky-300">{study.modalities ?? ""}</span>
              <span className="shrink-0 text-slate-500">
                {study.instance_count.toLocaleString()} instances
              </span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
