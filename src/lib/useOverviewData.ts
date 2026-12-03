import { useCallback, useEffect, useRef, useState } from "react";
import {
  type ActivityEvent,
  type McpStatus,
  type Peer,
  type ScpStatus,
  type WorklistEntry,
  formatError,
  listActivity,
  listPeers,
  listStudies,
  listWorklist,
  mcpStatus,
  rescanStore,
  scpStatus,
  scuEcho,
  totalInstanceCount,
} from "./api";
import {
  type ActivitySummary,
  type PeerHealth,
  type StoreSummary,
  peerHealthFromActivity,
  peerHealthFromEcho,
} from "./overview";
import { useActivityStream } from "./useActivityStream";
import { useTauriEvent } from "./useTauriEvent";

/** Newest events kept in the live feed. */
const FEED_SIZE = 20;
const DAY_MS = 24 * 60 * 60 * 1000;
/** Merges a burst of activity events into one count refresh. */
const COUNT_DEBOUNCE_MS = 750;
/** Keeps the 24-hour window current while the page stays open. */
const COUNT_INTERVAL_MS = 60_000;

export interface OverviewData {
  scp: ScpStatus | null;
  mcp: McpStatus | null;
  store: StoreSummary | null;
  worklist: WorklistEntry[] | null;
  activity: ActivitySummary | null;
  feed: ActivityEvent[] | null;
  peers: Peer[] | null;
  /** Latest C-ECHO result per peer, keyed by AE Title. */
  peerHealth: Record<string, PeerHealth>;
  checkingPeers: boolean;
  rescanning: boolean;
  /** Latest load failure, shown as a banner. Each section still loads on its own. */
  error: string | null;
  checkAllPeers: () => Promise<void>;
  rescan: () => Promise<void>;
}

async function loadStore(): Promise<StoreSummary> {
  const [studies, instanceCount] = await Promise.all([
    listStudies(),
    totalInstanceCount(),
  ]);
  return { studies, instanceCount };
}

async function loadActivity(nowMs: number): Promise<ActivitySummary> {
  const sinceMs = nowMs - DAY_MS;
  const [all, errors] = await Promise.all([
    listActivity({ since_ms: sinceMs, limit: 1 }),
    listActivity({ since_ms: sinceMs, status: "error", limit: 1 }),
  ]);
  return { total24h: all.total, errors24h: errors.total };
}

async function loadFeed(): Promise<ActivityEvent[]> {
  const page = await listActivity({ limit: FEED_SIZE });
  return page.events;
}

/** Reads the latest C-ECHO result for each peer from the activity log. */
async function loadPeerHealth(
  peers: Peer[],
): Promise<Record<string, PeerHealth>> {
  const entries = await Promise.all(
    peers.map(async (peer): Promise<[string, PeerHealth] | null> => {
      const page = await listActivity({
        peer_ae_title: peer.ae_title,
        command: "C-ECHO-RSP",
        limit: 1,
      });
      const latest = page.events[0];
      const health = latest ? peerHealthFromActivity(latest) : null;
      return health ? [peer.ae_title, health] : null;
    }),
  );
  return Object.fromEntries(
    entries.filter((entry): entry is [string, PeerHealth] => entry !== null),
  );
}

/** Sends one C-ECHO and turns the outcome into a health record. */
async function echoPeer(peer: Peer): Promise<PeerHealth> {
  try {
    const result = await scuEcho(peer.id);
    return peerHealthFromEcho(result.success, result.message, Date.now());
  } catch (err) {
    return peerHealthFromEcho(false, formatError(err), Date.now());
  }
}

export function useOverviewData(): OverviewData {
  const [scp, setScp] = useState<ScpStatus | null>(null);
  const [mcp, setMcp] = useState<McpStatus | null>(null);
  const [store, setStore] = useState<StoreSummary | null>(null);
  const [worklist, setWorklist] = useState<WorklistEntry[] | null>(null);
  const [activity, setActivity] = useState<ActivitySummary | null>(null);
  const [feed, setFeed] = useState<ActivityEvent[] | null>(null);
  const [peers, setPeers] = useState<Peer[] | null>(null);
  const [peerHealth, setPeerHealth] = useState<Record<string, PeerHealth>>({});
  const [checkingPeers, setCheckingPeers] = useState<boolean>(false);
  const [rescanning, setRescanning] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);
  const countTimer = useRef<number | null>(null);

  const report = useCallback((err: unknown) => setError(formatError(err)), []);

  const refreshActivity = useCallback(() => {
    loadActivity(Date.now()).then(setActivity, report);
  }, [report]);

  const scheduleActivityRefresh = useCallback(() => {
    if (countTimer.current !== null) return;
    countTimer.current = window.setTimeout(() => {
      countTimer.current = null;
      refreshActivity();
    }, COUNT_DEBOUNCE_MS);
  }, [refreshActivity]);

  const refreshStore = useCallback(() => {
    loadStore().then(setStore, report);
  }, [report]);

  // Each section loads on its own, so one failing call does not blank the rest.
  useEffect(() => {
    setError(null);
    scpStatus().then(setScp, report);
    mcpStatus().then(setMcp, report);
    refreshStore();
    listWorklist().then(setWorklist, report);
    refreshActivity();
    loadFeed().then(setFeed, report);
    listPeers().then((list) => {
      setPeers(list);
      loadPeerHealth(list).then(
        (health) => setPeerHealth((prev) => ({ ...prev, ...health })),
        report,
      );
    }, report);
  }, [report, refreshActivity, refreshStore]);

  useEffect(() => {
    const id = window.setInterval(refreshActivity, COUNT_INTERVAL_MS);
    return () => {
      window.clearInterval(id);
      if (countTimer.current !== null) {
        window.clearTimeout(countTimer.current);
        countTimer.current = null;
      }
    };
  }, [refreshActivity]);

  // The backend emits this after the startup scan and after any rescan.
  useTauriEvent("store/scan-completed", () => refreshStore(), report);

  useActivityStream((event) => {
    setFeed((prev) => [
      event,
      ...(prev ?? []).filter((existing) => existing.id !== event.id),
    ].slice(0, FEED_SIZE));
    const health = peerHealthFromActivity(event);
    const aeTitle = event.peer_ae_title;
    if (health && aeTitle) {
      setPeerHealth((prev) => ({ ...prev, [aeTitle]: health }));
    }
    scheduleActivityRefresh();
  }, report);

  const checkAllPeers = useCallback(async () => {
    if (!peers || peers.length === 0) return;
    setCheckingPeers(true);
    try {
      // One echo at a time keeps the activity log readable and avoids a burst
      // of associations against a peer.
      for (const peer of peers) {
        const health = await echoPeer(peer);
        setPeerHealth((prev) => ({ ...prev, [peer.ae_title]: health }));
      }
    } finally {
      setCheckingPeers(false);
    }
  }, [peers]);

  const rescan = useCallback(async () => {
    setRescanning(true);
    try {
      await rescanStore();
      refreshStore();
    } catch (err) {
      report(err);
    } finally {
      setRescanning(false);
    }
  }, [refreshStore, report]);

  return {
    scp,
    mcp,
    store,
    worklist,
    activity,
    feed,
    peers,
    peerHealth,
    checkingPeers,
    rescanning,
    error,
    checkAllPeers,
    rescan,
  };
}
