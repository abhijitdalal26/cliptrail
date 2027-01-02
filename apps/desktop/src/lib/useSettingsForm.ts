import { useEffect, useState } from "react";
import { api, errorMessage, listen } from "./api";
import type { Settings, SettingsView } from "./types";

export function useSettingsForm() {
  const [view, setView] = useState<SettingsView | null>(null);
  const [errors, setErrors] = useState<Record<string, string | null>>({});
  useEffect(() => {
    let revision = 0;
    const load = () => {
      const request = ++revision;
      void api.getSettings().then(next => {
        if (request === revision) setView(next);
      }).catch(() => undefined);
    };
    load();
    const a = listen("settings-changed", load);
    const b = listen("capture-changed", load);
    return () => { ++revision; a(); b(); };
  }, []);

  const save = async (patch: Partial<Settings>, field: string) => {
    try {
      const v = await api.updateSettings(patch);
      setView(v);
      setErrors((e) => ({ ...e, [field]: null }));
      return true;
    } catch (e) {
      setErrors((x) => ({ ...x, [field]: errorMessage(e) }));
      return false;
    }
  };

  return { view, setView, save, errors, setErrors };
}
