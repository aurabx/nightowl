import { Check, Circle } from "lucide-react";
import type { SetupStep } from "../lib/overview";
import type { PageId } from "./Sidebar";

const STEP_TEXT: Record<SetupStep["id"], { label: string; page: PageId }> = {
  peer: { label: "Add a remote peer", page: "peers" },
  study: {
    label: "Index at least one study. Rescan the store, or send one with C-STORE.",
    page: "store",
  },
  mcp: {
    label: "Turn on the MCP server so LLM clients can connect. Optional.",
    page: "mcp",
  },
};

interface SetupChecklistProps {
  steps: SetupStep[];
  onNavigate: (page: PageId) => void;
}

/** First-run checklist. The Overview page shows it until the required steps are done. */
export function SetupChecklist({ steps, onNavigate }: SetupChecklistProps) {
  return (
    <section className="rounded border border-sky-800/50 bg-sky-950/20 p-4">
      <h2 className="text-sm font-medium text-slate-200">Get started</h2>
      <ul className="mt-3 space-y-2">
        {steps.map((step) => {
          const text = STEP_TEXT[step.id];
          return (
            <li key={step.id} className="flex items-center gap-3 text-sm">
              {step.done ? (
                <Check className="size-4 shrink-0 text-emerald-400" />
              ) : (
                <Circle className="size-4 shrink-0 text-slate-600" />
              )}
              <span className={step.done ? "text-slate-500 line-through" : "text-slate-200"}>
                {text.label}
              </span>
              {!step.done && (
                <button
                  type="button"
                  onClick={() => onNavigate(text.page)}
                  className="ml-auto shrink-0 text-xs text-sky-400 hover:text-sky-300"
                >
                  Open
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
