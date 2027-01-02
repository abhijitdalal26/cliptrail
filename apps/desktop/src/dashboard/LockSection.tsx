import { useEffect, useState, type FormEvent } from "react";
import { IconLock as LockKeyhole } from "@tabler/icons-react";
import { api, errorMessage, listen, type LockView } from "../lib/api";
import { Button, Switch } from "../components/ui";
import { Row } from "../components/SettingsFields";
import { Section } from "./SettingsDialog";

type Mode = "idle" | "enable" | "change" | "disable";

/** Settings → Security: turn the passphrase lock on, change or remove it.
 *  The passphrase wraps the secrets in the OS keychain / key file, so a
 *  stolen-but-locked machine (or a backup of the data dir) stays unreadable. */
export function LockSection() {
  const [lock, setLock] = useState<LockView | null>(null);
  const [guard,setGuard]=useState(false);
  const [mode, setMode] = useState<Mode>("idle");
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const load = () => void api.lockStatus().then(setLock).catch(() => undefined);
    load();
    void api.privateSession().then(setGuard).catch(()=>{});
    return listen("settings-changed", load);
  }, []);

  if (!lock) return null;
  const on = lock.state !== "off";

  const reset = () => {
    setMode("idle");
    setCurrent("");
    setNext("");
    setConfirm("");
    setError(null);
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy) return;
    if ((mode === "enable" || mode === "change") && next !== confirm) {
      setError("The passphrases don't match");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      if (mode === "enable") await api.lockEnable(next);
      else if (mode === "change") await api.lockChange(current, next);
      else if (mode === "disable") await api.lockDisable(current);
      if (mode === "disable") setGuard(false);
      reset();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const needsCurrent = mode === "change" || mode === "disable";
  const needsNext = mode === "enable" || mode === "change";

  return (
    <Section title="Security">
      {lock.state === "unlocked" && <Row title="Private session" desc="Restart locked when you close or hide the dashboard or after about five minutes without interacting with ClipTrail. This stops capture and sync until unlock, clears drafts and ends assistant access. Enable again after unlocking.">
        <Switch label="Private session" checked={guard} onChange={enabled=>void api.privateSession(enabled).then(setGuard).catch(e=>setError(errorMessage(e)))}/>
      </Row>}
      <Row
        title="Passphrase lock"
        desc={
          lock.state === "locked"
            ? "Locked — unlock ClipTrail to change this. Keys in the key store are wrapped with your passphrase."
            : on
              ? `On — the keys in ${lock.keystore} are wrapped with your passphrase.`
              : `Off — keys in ${lock.keystore} are readable by anyone using this account. Turn this on to require a passphrase at every start.`
        }
      >
        {mode === "idle" &&
          (lock.state === "locked" ? null : on ? (
            <div className="flex gap-1.5">
              <Button size="sm" onClick={() => setMode("change")}>
                Change…
              </Button>
              <Button size="sm" variant="danger" onClick={() => setMode("disable")}>
                Turn off…
              </Button>
            </div>
          ) : (
            <Button size="sm" variant="primary" icon={LockKeyhole} onClick={() => setMode("enable")}>
              Turn on…
            </Button>
          ))}
      </Row>
      {mode !== "idle" && (
        <Row title={mode === "enable" ? "Choose a passphrase" : mode === "change" ? "Change passphrase" : "Turn off the lock"}>
          <form onSubmit={(e) => void submit(e)} className="flex w-full max-w-[300px] flex-col gap-2">
            {needsCurrent && (
              <input
                type="password"
                autoFocus
                autoComplete="current-password"
                value={current}
                onChange={(e) => setCurrent(e.target.value)}
                placeholder={mode === "change" ? "Current passphrase" : "Passphrase"}
                className="h-8 rounded-lg border border-line bg-panel px-2.5 text-[12.5px] text-fg outline-none placeholder:text-fg-3 focus:border-accent"
              />
            )}
            {needsNext && (
              <>
                <input
                  type="password"
                  autoFocus={!needsCurrent}
                  autoComplete="new-password"
                  value={next}
                  onChange={(e) => setNext(e.target.value)}
                  placeholder="New passphrase"
                  className="h-8 rounded-lg border border-line bg-panel px-2.5 text-[12.5px] text-fg outline-none placeholder:text-fg-3 focus:border-accent"
                />
                <input
                  type="password"
                  autoComplete="new-password"
                  value={confirm}
                  onChange={(e) => setConfirm(e.target.value)}
                  placeholder="Repeat new passphrase"
                  className="h-8 rounded-lg border border-line bg-panel px-2.5 text-[12.5px] text-fg outline-none placeholder:text-fg-3 focus:border-accent"
                />
              </>
            )}
            {error && <div className="text-[12px] font-medium text-danger">{error}</div>}
            <div className="flex gap-1.5">
              <Button
                type="submit"
                size="sm"
                variant={mode === "disable" ? "danger" : "primary"}
                disabled={busy || !current && needsCurrent || !next && needsNext}
              >
                {busy ? "Working…" : mode === "enable" ? "Turn on" : mode === "change" ? "Change" : "Turn off"}
              </Button>
              <Button type="button" size="sm" variant="ghost" onClick={reset}>
                Cancel
              </Button>
            </div>
          </form>
        </Row>
      )}
    </Section>
  );
}
