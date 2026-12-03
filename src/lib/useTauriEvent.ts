import { useEffect, useRef } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { formatError } from "./api";

/**
 * Subscribes to a backend event while the calling component is mounted.
 * The latest callbacks are read through refs, so callers can pass inline
 * closures without re-registering the listener on each render.
 */
export function useTauriEvent<T>(
  eventName: string,
  onEvent: (payload: T) => void,
  onError: (message: string) => void,
): void {
  const onEventRef = useRef(onEvent);
  const onErrorRef = useRef(onError);

  useEffect(() => {
    onEventRef.current = onEvent;
    onErrorRef.current = onError;
  });

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | null = null;
    listen<T>(eventName, (e) => onEventRef.current(e.payload))
      .then((fn) => {
        // The component can unmount before `listen` resolves. Release the
        // listener at once in that case, so it does not leak.
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch((err: unknown) => onErrorRef.current(formatError(err)));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [eventName]);
}
