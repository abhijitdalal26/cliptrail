import { useSyncExternalStore } from "react";
import { isTauri } from "./api";
import { isAndroid } from "./platform";
import { bindTrayVisibility, createVisibility } from "./visibility";

// Picker unmounts its whole panel on hide. Only the native dashboard can
// remain mounted in the tray with a WebView that reports itself visible.
const dashboard = isTauri && !isAndroid && !location.hash.startsWith("#/picker");
export const windowVisibility = createVisibility(!dashboard && !document.hidden);

async function observeDashboard() {
  const [{ listen }, { getCurrentWindow }] = await Promise.all([
    import("@tauri-apps/api/event"), import("@tauri-apps/api/window"),
  ]);
  const current = getCurrentWindow();
  await Promise.all([
    listen("dashboard-shown", () => windowVisibility.set(true)),
    listen("dashboard-hidden", () => windowVisibility.set(false)),
  ]);
  const read = () => windowVisibility.initialize(current.isVisible().catch(() => !document.hidden));
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) windowVisibility.set(false);
    else void read();
  });
  await read();
}

if (dashboard) {
  bindTrayVisibility(windowVisibility, document.documentElement);
  void observeDashboard().catch(() => windowVisibility.set(!document.hidden));
} else {
  document.addEventListener("visibilitychange", () => windowVisibility.set(!document.hidden));
}

export function useWindowVisible() {
  return useSyncExternalStore(windowVisibility.subscribe, windowVisibility.snapshot);
}
