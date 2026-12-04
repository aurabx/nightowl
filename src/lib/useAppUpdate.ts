import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import {
  checkForUpdate,
  formatError,
  installUpdate,
  updatesSupported,
  type UpdateInfo,
} from "./api";

/** Update state shared by the About page and the startup banner. */
export interface AppUpdate {
  /** Version of the running build, or `null` until it loads. */
  currentVersion: string | null;
  /**
   * Whether this build can update itself. `null` until the answer arrives.
   * `false` for debug builds, unbundled binaries, and `.deb` or `.rpm` installs.
   */
  supported: boolean | null;
  /** The newer release found by the last successful check, if any. */
  available: UpdateInfo | null;
  /** True after a successful check found no newer release. */
  upToDate: boolean;
  /** What the updater is doing now, or `null` when idle. */
  busy: "checking" | "installing" | null;
  /** Message from the last failed check. */
  checkError: string | null;
  /** Message from the last failed install. */
  installError: string | null;
  check: () => Promise<void>;
  install: () => Promise<void>;
}

/**
 * Checks for a newer release once when the app starts, and exposes manual
 * check and install actions. Callers must get the user's confirmation before
 * they call `install`, because installing restarts the app.
 */
export function useAppUpdate(): AppUpdate {
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [supported, setSupported] = useState<boolean | null>(null);
  const [available, setAvailable] = useState<UpdateInfo | null>(null);
  const [upToDate, setUpToDate] = useState(false);
  const [busy, setBusy] = useState<AppUpdate["busy"]>(null);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [installError, setInstallError] = useState<string | null>(null);
  // Refs, not state: a second click must be refused before React re-renders.
  const checkingRef = useRef(false);
  const installingRef = useRef(false);

  const check = useCallback(async () => {
    if (checkingRef.current || installingRef.current) return;
    checkingRef.current = true;
    setBusy("checking");
    setCheckError(null);
    try {
      const update = await checkForUpdate();
      setAvailable(update);
      setUpToDate(update === null);
      // A fresh check replaces the release the failed install named.
      setInstallError(null);
    } catch (err) {
      setCheckError(formatError(err));
    } finally {
      checkingRef.current = false;
      // An install may have started while this check ran. Keep its state.
      setBusy((current) => (current === "checking" ? null : current));
    }
  }, []);

  const install = useCallback(async () => {
    if (!available || installingRef.current) return;
    installingRef.current = true;
    setBusy("installing");
    setInstallError(null);
    try {
      await installUpdate(available.version);
    } catch (err) {
      installingRef.current = false;
      setInstallError(formatError(err));
      setBusy(null);
    }
  }, [available]);

  useEffect(() => {
    getVersion()
      .then(setCurrentVersion)
      .catch((err: unknown) => console.error("failed to read app version", formatError(err)));
    updatesSupported()
      .then((ok) => {
        setSupported(ok);
        if (ok) void check();
      })
      .catch((err: unknown) => {
        setCheckError(formatError(err));
      });
  }, [check]);

  return {
    currentVersion,
    supported,
    available,
    upToDate,
    busy,
    checkError,
    installError,
    check,
    install,
  };
}
