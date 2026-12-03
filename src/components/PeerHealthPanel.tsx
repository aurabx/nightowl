import type { Peer } from "../lib/api";
import { formatRelative, type PeerHealth } from "../lib/overview";
import { Panel, PANEL_ACTION_CLASS } from "./Panel";

interface PeerHealthPanelProps {
  peers: Peer[] | null;
  /** Latest C-ECHO result per peer, keyed by AE Title. */
  health: Record<string, PeerHealth>;
  checking: boolean;
  onCheckAll: () => void;
  onOpen: () => void;
}

function healthText(entry: PeerHealth | undefined, nowMs: number): { text: string; tone: string } {
  if (!entry) return { text: "No echo yet", tone: "text-slate-500" };
  const when = formatRelative(entry.timestampMs, nowMs);
  if (entry.status === "success") {
    return { text: `Echo ok, ${when}`, tone: "text-emerald-400" };
  }
  return { text: `Echo failed, ${when}`, tone: "text-red-400" };
}

/** Peers with their latest echo result. Echoes run only when the user clicks Check all. */
export function PeerHealthPanel({
  peers,
  health,
  checking,
  onCheckAll,
  onOpen,
}: PeerHealthPanelProps) {
  const nowMs = Date.now();
  const canCheck = peers !== null && peers.length > 0 && !checking;

  return (
    <Panel
      title="Peers"
      action={
        <span className="flex items-center gap-3">
          <button type="button" onClick={onOpen} className={PANEL_ACTION_CLASS}>
            Open Peers
          </button>
          <button
            type="button"
            onClick={onCheckAll}
            disabled={!canCheck}
            className={PANEL_ACTION_CLASS}
          >
            {checking ? "Checking..." : "Check all"}
          </button>
        </span>
      }
    >
      {peers === null ? (
        <p className="text-sm text-slate-500">Loading...</p>
      ) : peers.length === 0 ? (
        <p className="text-sm text-slate-500">No peers yet.</p>
      ) : (
        <ul className="divide-y divide-slate-800/70">
          {peers.map((peer) => {
            const status = healthText(health[peer.ae_title], nowMs);
            const detail = health[peer.ae_title]?.message;
            return (
              <li key={peer.id} className="flex flex-col py-2">
                <div className="flex items-baseline justify-between gap-2">
                  <span className="truncate text-sm text-slate-200">{peer.name}</span>
                  <span className="shrink-0 font-mono text-xs text-sky-300">{peer.ae_title}</span>
                </div>
                <span className={`text-xs ${status.tone}`} title={detail}>
                  {status.text}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </Panel>
  );
}
