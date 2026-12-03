import type { ActivityEvent } from "./api";
import { useTauriEvent } from "./useTauriEvent";

/** Subscribes to the backend `activity` stream while the component is mounted. */
export function useActivityStream(
  onEvent: (event: ActivityEvent) => void,
  onError: (message: string) => void,
): void {
  useTauriEvent<ActivityEvent>("activity", onEvent, onError);
}
