import { Plus, RefreshCw, Send } from "lucide-react";
import { ActivityFeed } from "../components/ActivityFeed";
import { PeerHealthPanel } from "../components/PeerHealthPanel";
import { RecentStudies } from "../components/RecentStudies";
import { SetupChecklist } from "../components/SetupChecklist";
import { StatusTile } from "../components/StatusTile";
import type { PageId } from "../components/Sidebar";
import { TodaysWorklist } from "../components/TodaysWorklist";
import {
  activityTile,
  mcpTile,
  scpTile,
  setupComplete,
  setupSteps,
  storeTile,
} from "../lib/overview";
import { useOverviewData } from "../lib/useOverviewData";

interface OverviewPageProps {
  onNavigate: (page: PageId) => void;
}

const ACTION_CLASS =
  "flex items-center gap-1.5 rounded border border-slate-700 px-3 py-1.5 text-sm text-slate-200 hover:bg-slate-800 disabled:opacity-50";

/** Default landing page. Shows status and recent activity, and sends nothing to peers on load. */
export function OverviewPage({ onNavigate }: OverviewPageProps) {
  const data = useOverviewData();

  // The checklist needs all three inputs. Until they load, it stays hidden
  // rather than showing empty steps.
  const steps =
    data.peers && data.store && data.mcp
      ? setupSteps({
          peerCount: data.peers.length,
          studyCount: data.store.studies.length,
          mcpRunning: data.mcp.state === "running",
        })
      : null;

  return (
    <section className="space-y-6">
      <header className="flex items-start justify-between gap-3">
        <div>
          <h1 className="text-2xl font-semibold">Overview</h1>
          <p className="mt-1 text-sm text-slate-400">
            Listener, store and worklist status, with the latest DICOM activity.
          </p>
        </div>
        <div className="flex shrink-0 flex-wrap justify-end gap-2">
          <button type="button" onClick={() => onNavigate("scu")} className={ACTION_CLASS}>
            <Send className="size-4" />
            Send echo
          </button>
          <button
            type="button"
            onClick={data.rescan}
            disabled={data.rescanning}
            className={ACTION_CLASS}
          >
            <RefreshCw className={`size-4 ${data.rescanning ? "animate-spin" : ""}`} />
            {data.rescanning ? "Rescanning" : "Rescan store"}
          </button>
          <button type="button" onClick={() => onNavigate("worklist")} className={ACTION_CLASS}>
            <Plus className="size-4" />
            Worklist entry
          </button>
        </div>
      </header>

      {data.error && (
        <p className="rounded border border-red-700/50 bg-red-900/20 p-3 text-sm text-red-300">
          {data.error}
        </p>
      )}

      {steps && !setupComplete(steps) && (
        <SetupChecklist steps={steps} onNavigate={onNavigate} />
      )}

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <StatusTile
          label="SCP listener"
          content={scpTile(data.scp)}
          onOpen={() => onNavigate("settings")}
        />
        <StatusTile
          label="MCP server"
          content={mcpTile(data.mcp)}
          onOpen={() => onNavigate("mcp")}
        />
        <StatusTile
          label="Local store"
          content={storeTile(data.store)}
          onOpen={() => onNavigate("store")}
        />
        <StatusTile
          label="Activity, 24h"
          content={activityTile(data.activity)}
          onOpen={() => onNavigate("activity")}
        />
      </div>

      <div className="grid gap-4 lg:grid-cols-3">
        <div className="lg:col-span-2">
          <ActivityFeed events={data.feed} onOpen={() => onNavigate("activity")} />
        </div>
        <PeerHealthPanel
          peers={data.peers}
          health={data.peerHealth}
          checking={data.checkingPeers}
          onCheckAll={data.checkAllPeers}
          onOpen={() => onNavigate("peers")}
        />
      </div>

      <div className="grid gap-4 lg:grid-cols-2">
        <RecentStudies
          studies={data.store?.studies ?? null}
          onOpen={() => onNavigate("store")}
        />
        <TodaysWorklist entries={data.worklist} onOpen={() => onNavigate("worklist")} />
      </div>
    </section>
  );
}
