import { ArrowDownLeft, ArrowUpRight, Info } from "lucide-react";
import type {
  ActivityDirection,
  ActivityEvent,
  ActivityStatus,
} from "../lib/api";
import { formatClock } from "../lib/overview";
import { Panel, PANEL_ACTION_CLASS } from "./Panel";

function DirectionGlyph({ direction }: { direction: ActivityDirection }) {
  if (direction === "inbound") {
    return <ArrowDownLeft className="size-3.5 shrink-0 text-sky-400" aria-label="inbound" />;
  }
  if (direction === "outbound") {
    return <ArrowUpRight className="size-3.5 shrink-0 text-emerald-400" aria-label="outbound" />;
  }
  return <Info className="size-3.5 shrink-0 text-slate-500" aria-label="info" />;
}

const STATUS_DOT: Record<ActivityStatus, string> = {
  info: "bg-slate-500",
  success: "bg-emerald-400",
  warning: "bg-amber-400",
  error: "bg-red-400",
};

interface ActivityFeedProps {
  events: ActivityEvent[] | null;
  onOpen: () => void;
}

/** Latest DIMSE events, newest first. New events arrive through the activity stream. */
export function ActivityFeed({ events, onOpen }: ActivityFeedProps) {
  return (
    <Panel
      title="Live activity"
      action={
        <button type="button" onClick={onOpen} className={PANEL_ACTION_CLASS}>
          Open Activity
        </button>
      }
    >
      {events === null ? (
        <p className="text-sm text-slate-500">Loading...</p>
      ) : events.length === 0 ? (
        <p className="text-sm text-slate-500">
          No activity yet. Send an echo, or wait for an inbound association.
        </p>
      ) : (
        <ul className="divide-y divide-slate-800/70">
          {events.map((event) => (
            <li key={event.id} className="flex items-center gap-3 py-1.5 text-xs">
              <DirectionGlyph direction={event.direction} />
              <span className={`size-1.5 shrink-0 rounded-full ${STATUS_DOT[event.status]}`} />
              <span className="w-28 shrink-0 truncate font-mono text-slate-300">
                {event.command ?? ""}
              </span>
              <span className="w-24 shrink-0 truncate font-mono text-sky-300">
                {event.peer_ae_title ?? ""}
              </span>
              <span className="min-w-0 flex-1 truncate text-slate-400" title={event.message}>
                {event.message}
              </span>
              <span className="shrink-0 font-mono text-slate-500">
                {formatClock(event.timestamp_ms)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
