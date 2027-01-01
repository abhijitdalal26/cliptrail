import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { initTheme } from "./lib/theme";
import { api, isTauri } from "./lib/api";
import { isAndroid } from "./lib/platform";
import { Root } from "./Root";

initTheme();

const isPicker = location.hash.startsWith("#/picker");
document.documentElement.classList.toggle("picker", isPicker);

// Only an activity pulse crosses IPC. No keys or pointer coordinates.
if (isTauri && !isAndroid) {
  let last = 0;
  function active(event: Event) {
    if (!event.isTrusted || Date.now() - last < 5000) return;
    last = Date.now();
    void api.sessionActivity().catch(() => undefined);
  }
  for (const name of ["pointerdown", "keydown", "wheel"]) window.addEventListener(name, active, true);
}

// No browser context menu in the desktop app (text fields keep theirs).
window.addEventListener("contextmenu", (e) => {
  const t = e.target as HTMLElement;
  if (!t.closest("input, textarea, .selectable")) e.preventDefault();
});

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root picker={isPicker} />
  </StrictMode>,
);
