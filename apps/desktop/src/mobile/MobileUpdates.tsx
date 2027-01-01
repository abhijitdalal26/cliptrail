import { useSyncExternalStore } from "react";
import { IconDownload as Download, IconRefresh as RefreshCw } from "@tabler/icons-react";
import { api, errorMessage } from "../lib/api";
import { androidApi, type ApkUpdate } from "../lib/android";
import { Button } from "../components/ui";
import { Section } from "../dashboard/SettingsDialog";

interface State {
  result: ApkUpdate | null;
  checking: boolean;
  error: string | null;
}

let state: State = { result: null, checking: false, error: null };
const listeners = new Set<() => void>();
function set(patch: Partial<State>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}
function subscribe(cb: () => void) {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

async function checkForApkUpdate() {
  if (state.checking) return;
  set({ checking: true, error: null });
  try {
    set({ result: await androidApi.updateCheck() });

  } catch (e) {
    set({ error: errorMessage(e) });
  } finally {
    set({ checking: false });
  }
}

function useApkUpdate() {
  return useSyncExternalStore(subscribe, () => state);
}

function download(u: ApkUpdate) {
  void api.openUrl(u.apkUrl).catch(() => undefined);
}

export function UpdatesSection() {
  const u = useApkUpdate();
  const r = u.result;
  const status = u.checking
    ? "Checking…"
    : u.error
      ? u.error
      : r
        ? r.available
          ? `Version ${r.version} is available (you have ${r.currentVersion}).`
          : `You have the latest version (${r.currentVersion}).`
        : "Check GitHub for a newer Android release.";
  return (
    <Section title="Updates">
      <p className="px-4 py-3 text-[13px] text-fg-3">{status}</p>
      <div className="flex gap-1.5 px-4 pb-3.5">
        <Button size="sm" icon={RefreshCw} disabled={u.checking} onClick={() => void checkForApkUpdate()}>
          Check now
        </Button>
        {r?.available && (
          <Button size="sm" variant="primary" icon={Download} onClick={() => download(r)}>
            Download {r.version}
          </Button>
        )}
      </div>
    </Section>
  );
}
