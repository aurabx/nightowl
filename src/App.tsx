import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Sidebar, type PageId } from "./components/Sidebar";
import { OverviewPage } from "./pages/Overview";
import { PeersPage } from "./pages/Peers";
import { ScuPage } from "./pages/Scu";
import { ActivityPage } from "./pages/Activity";
import { StorePage } from "./pages/Store";
import { InspectPage } from "./pages/Inspect";
import { WorklistPage } from "./pages/Worklist";
import { McpPage } from "./pages/Mcp";
import { CommandLinePage } from "./pages/CommandLine";
import { SettingsPage } from "./pages/Settings";
import { AboutPage } from "./pages/About";
import { UpdateBanner } from "./components/UpdateBanner";
import { useAppUpdate } from "./lib/useAppUpdate";

function App() {
  const [currentPage, setCurrentPage] = useState<PageId>("overview");
  const [pingResult, setPingResult] = useState<string>("(checking IPC...)");
  const [dismissedVersion, setDismissedVersion] = useState<string | null>(null);
  const update = useAppUpdate();

  // Verify the Tauri IPC channel is alive on mount. The backend `ping`
  // command returns "pong"; if anything else shows up we know wiring is
  // broken before any feature work begins.
  useEffect(() => {
    invoke<string>("ping")
      .then((result) => setPingResult(result))
      .catch((err) => setPingResult(`error: ${String(err)}`));
  }, []);

  return (
    <div className="flex h-full w-full bg-slate-950 text-slate-100">
      <Sidebar currentPage={currentPage} onSelect={setCurrentPage} />
      <main className="flex-1 overflow-auto">
        <div className="px-8 py-6">
          {update.available && update.available.version !== dismissedVersion && (
            <UpdateBanner
              update={update.available}
              busy={update.busy}
              error={update.installError}
              onInstall={() => void update.install()}
              onLater={() => setDismissedVersion(update.available?.version ?? null)}
            />
          )}
          {currentPage === "overview" && <OverviewPage onNavigate={setCurrentPage} />}
          {currentPage === "peers" && <PeersPage />}
          {currentPage === "scu" && <ScuPage />}
          {currentPage === "activity" && <ActivityPage />}
          {currentPage === "store" && <StorePage />}
          {currentPage === "inspect" && <InspectPage />}
          {currentPage === "worklist" && <WorklistPage />}
          {currentPage === "mcp" && <McpPage />}
          {currentPage === "cli" && <CommandLinePage />}
          {currentPage === "settings" && <SettingsPage />}
          {currentPage === "about" && <AboutPage update={update} />}
        </div>
        <footer className="px-8 py-3 text-xs text-slate-500 border-t border-slate-800">
          IPC self-check: {pingResult}
        </footer>
      </main>
    </div>
  );
}

export default App;
