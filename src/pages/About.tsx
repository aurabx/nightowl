import type { MouseEvent } from "react";
import { formatError, openUrl } from "../lib/api";
import type { AppUpdate } from "../lib/useAppUpdate";

const NIGHTOWL_URL = "https://aurabox.cloud/nightowl";

const PRIMARY_BUTTON =
  "rounded bg-sky-600 px-4 py-1.5 text-sm font-medium text-white " +
  "hover:bg-sky-500 disabled:bg-slate-700 disabled:text-slate-500 " +
  "disabled:cursor-not-allowed";

const SECONDARY_BUTTON =
  "rounded border border-slate-700 px-4 py-1.5 text-sm text-slate-300 " +
  "hover:border-slate-500 disabled:opacity-50 disabled:cursor-not-allowed";

interface AboutPageProps {
  update: AppUpdate;
}

export function AboutPage({ update }: AboutPageProps) {
  const handleOpen = async (e: MouseEvent<HTMLAnchorElement>) => {
    e.preventDefault();
    try {
      await openUrl(NIGHTOWL_URL);
    } catch (err) {
      console.error("failed to open url", formatError(err));
    }
  };

  const busy = update.busy !== null;
  const canUpdate = update.supported !== false;

  return (
    <div>
      <h1 className="text-2xl font-semibold">About</h1>
      <div className="mt-6 space-y-2">
        <div className="text-lg">NightOwl by Aurabox</div>
        <a
          href={NIGHTOWL_URL}
          onClick={handleOpen}
          className="text-sm text-sky-400 hover:text-sky-300 hover:underline"
        >
          {NIGHTOWL_URL}
        </a>
      </div>

      <section className="mt-8 max-w-xl space-y-3">
        <h2 className="text-lg font-semibold">Updates</h2>
        <p className="text-sm text-slate-400">
          Version {update.currentVersion ?? "…"}.{" "}
          {canUpdate
            ? "NightOwl checks for a new version when it starts."
            : "This build cannot update itself. Development builds, unpacked binaries, and .deb or .rpm installs must download new releases from GitHub."}
        </p>

        {canUpdate && update.busy === "installing" && update.available && (
          <p className="text-sm text-sky-300">
            Installing version {update.available.version}. NightOwl will restart.
          </p>
        )}
        {canUpdate && update.available && update.busy !== "installing" && (
          <p className="text-sm text-sky-300">
            Version {update.available.version} is available.
          </p>
        )}
        {canUpdate && update.upToDate && update.checkError === null && (
          <p className="text-sm text-slate-400">You have the latest version.</p>
        )}
        {update.checkError && <p className="text-sm text-red-300">{update.checkError}</p>}
        {update.installError && <p className="text-sm text-red-300">{update.installError}</p>}

        {canUpdate && (
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              onClick={() => void update.check()}
              disabled={busy}
              className={SECONDARY_BUTTON}
            >
              {update.busy === "checking" ? "Checking…" : "Check for updates"}
            </button>
            {update.available && (
              <button
                type="button"
                onClick={() => void update.install()}
                disabled={busy}
                className={PRIMARY_BUTTON}
              >
                {update.busy === "installing"
                  ? "Installing…"
                  : `Install ${update.available.version} and restart`}
              </button>
            )}
          </div>
        )}

        {canUpdate && update.available && (
          <p className="text-xs text-slate-500">
            Installing restarts NightOwl. The DICOM listener stops, and any transfer in progress is lost.
          </p>
        )}
      </section>
    </div>
  );
}
