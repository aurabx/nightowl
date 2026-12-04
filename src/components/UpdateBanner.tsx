import type { UpdateInfo } from "../lib/api";

const PRIMARY_BUTTON =
  "rounded bg-sky-600 px-4 py-1.5 text-sm font-medium text-white " +
  "hover:bg-sky-500 disabled:bg-slate-700 disabled:text-slate-500 " +
  "disabled:cursor-not-allowed";

const SECONDARY_BUTTON =
  "rounded border border-slate-700 px-4 py-1.5 text-sm text-slate-300 " +
  "hover:border-slate-500 disabled:opacity-50 disabled:cursor-not-allowed";

interface UpdateBannerProps {
  update: UpdateInfo;
  /** What the updater is doing. Install is disabled while any work runs. */
  busy: "checking" | "installing" | null;
  error: string | null;
  onInstall: () => void;
  onLater: () => void;
}

/**
 * Shown above every page when the launch check finds a newer release.
 * Installing restarts the app, so the install waits for a click.
 */
export function UpdateBanner({ update, busy, error, onInstall, onLater }: UpdateBannerProps) {
  const installing = busy === "installing";
  return (
    <div
      role="status"
      className="mb-6 flex flex-wrap items-center justify-between gap-4 rounded border border-sky-700/50 bg-sky-900/20 px-4 py-3 text-sm"
    >
      <div className="space-y-1">
        <p className="text-sky-100">
          NightOwl {update.version} is available. You have {update.current_version}.
        </p>
        <p className="text-xs text-slate-400">
          Installing restarts NightOwl. The DICOM listener stops, and any transfer in progress is lost.
        </p>
        {error && <p className="text-xs text-red-300">{error}</p>}
      </div>
      <div className="flex gap-2">
        <button type="button" onClick={onInstall} disabled={busy !== null} className={PRIMARY_BUTTON}>
          {installing ? "Installing…" : "Install and restart"}
        </button>
        <button type="button" onClick={onLater} disabled={busy !== null} className={SECONDARY_BUTTON}>
          Later
        </button>
      </div>
    </div>
  );
}
