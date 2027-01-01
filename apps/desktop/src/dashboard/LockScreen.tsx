import { useState, type FormEvent } from "react";
import { IconLock as LockKeyhole } from "@tabler/icons-react";
import { api, errorMessage } from "../lib/api";
import { Button } from "../components/ui";

/** Full-window gate shown when the key store is passphrase-locked:
 *  the pipeline couldn't open, so there's nothing to show until the
 *  right passphrase arrives. */
export function LockScreen({ onUnlocked }: { onUnlocked: () => void }) {
  const [passphrase, setPassphrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || !passphrase) return;
    setBusy(true);
    setError(null);
    try {
      await api.lockUnlock(passphrase);
      onUnlocked();
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 grid place-items-center p-6">
      <div className="anim-fade absolute inset-0 bg-[rgb(10_10_14/0.32)] backdrop-blur-[2px] dark:bg-[rgb(0_0_0/0.5)]" />
      <form
        onSubmit={(e) => void submit(e)}
        className="anim-pop relative w-full max-w-[380px] rounded-2xl border border-line bg-elevated p-7 shadow-pop"
      >
        <div className="flex flex-col items-center text-center">
          <img src="/logo.svg" alt="" className="h-12 w-12" draggable={false} />
          <h2 className="mt-3 flex items-center gap-2 text-[17px] font-semibold tracking-[-0.02em] text-fg">
            <LockKeyhole size={17} className="text-fg-3" />
            ClipTrail is locked
          </h2>
          <p className="mt-1.5 text-[12.5px] leading-[1.5] text-fg-3">
            Enter your passphrase to decrypt your keys and open your history.
          </p>
        </div>

        <label className="mt-5 block">
          <span className="sr-only">Passphrase</span>
          <input
            type="password"
            autoFocus
            autoComplete="current-password"
            value={passphrase}
            onChange={(e) => setPassphrase(e.target.value)}
            placeholder="Passphrase"
            className="h-9 w-full rounded-lg border border-line bg-panel px-3 text-[13px] text-fg outline-none placeholder:text-fg-3 focus:border-accent"
          />
        </label>

        {error && <div className="anim-fade mt-2.5 text-[12px] font-medium text-danger">{error}</div>}

        <Button type="submit" variant="primary" disabled={busy || !passphrase} className="mt-4 w-full">
          {busy ? "Unlocking…" : "Unlock"}
        </Button>

        <p className="mt-4 text-center text-[11.5px] leading-[1.45] text-fg-3">
          Forgotten it? There's no recovery — your clips stay safe on your other devices.
        </p>
      </form>
    </div>
  );
}
