import type { TileContent, Tone } from "../lib/overview";

const VALUE_TONE: Record<Tone, string> = {
  ok: "text-emerald-400",
  warn: "text-amber-300",
  error: "text-red-400",
  neutral: "text-slate-100",
};

interface StatusTileProps {
  label: string;
  content: TileContent | null;
  onOpen: () => void;
}

/** Summary tile. Clicking it opens the page the value comes from. */
export function StatusTile({ label, content, onOpen }: StatusTileProps) {
  return (
    <button
      type="button"
      onClick={onOpen}
      className="flex min-w-0 flex-col gap-1 rounded border border-slate-800 bg-slate-900/50 p-4 text-left transition-colors hover:border-slate-700 hover:bg-slate-900"
    >
      <span className="text-xs uppercase tracking-wide text-slate-500">
        {label}
      </span>
      {content ? (
        <>
          <span className={`truncate text-base font-semibold ${VALUE_TONE[content.tone]}`}>
            {content.value}
          </span>
          <span className="truncate text-xs text-slate-400" title={content.detail}>
            {content.detail}
          </span>
        </>
      ) : (
        <span className="text-sm text-slate-500">Loading...</span>
      )}
    </button>
  );
}
