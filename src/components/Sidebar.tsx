import {
  Activity,
  ClipboardList,
  Database,
  FileSearch,
  Info,
  LayoutDashboard,
  Network,
  Plug,
  Send,
  Settings,
  Terminal,
} from "lucide-react";
import { useEffect, useState } from "react";
import type { ComponentType, SVGProps } from "react";
import { getVersion } from "@tauri-apps/api/app";

export type PageId =
  | "overview"
  | "peers"
  | "scu"
  | "activity"
  | "store"
  | "inspect"
  | "worklist"
  | "mcp"
  | "cli"
  | "settings"
  | "about";

interface SidebarItem {
  id: PageId;
  label: string;
  icon: ComponentType<SVGProps<SVGSVGElement>>;
}

const ITEMS: ReadonlyArray<SidebarItem> = [
  { id: "overview", label: "Overview", icon: LayoutDashboard },
  { id: "peers", label: "Peers", icon: Network },
  { id: "scu", label: "SCU", icon: Send },
  { id: "activity", label: "Activity", icon: Activity },
  { id: "store", label: "Store", icon: Database },
  { id: "inspect", label: "Inspect", icon: FileSearch },
  { id: "worklist", label: "Worklist", icon: ClipboardList },
  { id: "mcp", label: "MCP", icon: Plug },
  { id: "cli", label: "Command Line", icon: Terminal },
  { id: "settings", label: "Settings", icon: Settings },
  { id: "about", label: "About", icon: Info },
];

interface SidebarProps {
  currentPage: PageId;
  onSelect: (id: PageId) => void;
}

export function Sidebar({ currentPage, onSelect }: SidebarProps) {
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    getVersion()
      .then((v) => {
        if (!cancelled) setVersion(v);
      })
      .catch((err) => {
        console.error("failed to read app version", err);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <aside className="w-56 shrink-0 border-r border-slate-800 bg-slate-900">
      <div className="px-5 py-5 border-b border-slate-800">
        <div className="flex items-baseline gap-2">
          <div className="text-lg font-semibold">NightOwl</div>
          {version && (
            <div className="text-xs text-slate-500">v{version}</div>
          )}
        </div>
        <div className="text-xs text-slate-500">DICOM service tester</div>
      </div>
      <nav className="py-3">
        {ITEMS.map((item) => {
          const Icon = item.icon;
          const active = item.id === currentPage;
          return (
            <button
              type="button"
              key={item.id}
              onClick={() => onSelect(item.id)}
              className={
                "flex w-full items-center gap-3 px-5 py-2 text-sm transition-colors " +
                (active
                  ? "bg-slate-800 text-slate-100"
                  : "text-slate-400 hover:bg-slate-800/60 hover:text-slate-200")
              }
            >
              <Icon className="size-4" />
              {item.label}
            </button>
          );
        })}
      </nav>
    </aside>
  );
}
