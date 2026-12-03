import type { ReactNode } from "react";

interface PanelProps {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}

/** Titled card for one section of the Overview page. */
export function Panel({ title, action, children }: PanelProps) {
  return (
    <section className="flex flex-col rounded border border-slate-800 bg-slate-900/50">
      <header className="flex items-center justify-between gap-3 border-b border-slate-800 px-4 py-2.5">
        <h2 className="text-sm font-medium text-slate-200">{title}</h2>
        {action}
      </header>
      <div className="flex-1 p-4">{children}</div>
    </section>
  );
}

/** Small text button for a panel header. */
export const PANEL_ACTION_CLASS =
  "text-xs text-sky-400 hover:text-sky-300 disabled:cursor-not-allowed disabled:text-slate-600";
