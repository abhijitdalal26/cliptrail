// Which shell are we in? The same UI runs as the desktop app (Windows /
// Linux / macOS), as the Android app, and in a browser with the mock
// backend. In the browser, add `?platform=android` to preview the phone UI.

import { useSyncExternalStore } from "react";
import { isTauri } from "./api";

const params = typeof location !== "undefined" ? new URLSearchParams(location.search) : null;

/** Running as the Android app (or the browser mock asked to pretend). */
export const isAndroid =
  (typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent)) || params?.get("platform") === "android";

/** Browser preview can use the phone layout. Desktop zoom must keep the
 * native title bar, lock screen and keyboard commands. */
const narrow = typeof window !== "undefined" ? window.matchMedia("(max-width: 640px)") : null;

function subscribe(cb: () => void) {
  narrow?.addEventListener("change", cb);
  return () => narrow?.removeEventListener("change", cb);
}

/** True when the single-column phone layout should be used. */
export function useMobileLayout(): boolean {
  return useSyncExternalStore(subscribe, () => isAndroid || (!isTauri && !!narrow?.matches));
}
