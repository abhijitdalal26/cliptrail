import { useEffect, useState } from "react";
import {
  IconRobot as Bot,
  IconCheck as Check,
  IconChevronDown as ChevronDown,
  IconCopy as Copy,
} from "@tabler/icons-react";
import { useCollections } from "../lib/collections";
import { type AiGrant, api, errorMessage, type AiClient } from "../lib/api";
import { relative } from "../lib/format";
import { cx } from "../lib/cx";
import { Button, Switch } from "../components/ui";
import { Row } from "../components/SettingsFields";
import { Section } from "./SettingsDialog";

const DOCS = "https://abhijitdalal26.github.io/cliptrail/docs/ai-assistants.html";

/** Settings → AI assistants: one switch connects every AI app found here; "Choose apps" for per-app control. */
export function AssistantsSection({ live, errorLive, onLive }: { live: boolean; errorLive?: string | null; onLive: (on: boolean) => void }) {
  const [clients, setClients] = useState<AiClient[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [choose, setChoose] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    void api.aiClients().then(setClients).catch((e) => setError(errorMessage(e)));
  }, []);

  const run = (f: () => Promise<AiClient[]>) => {
    setBusy(true);
    setError(null);
    f()
      .then(setClients)
      .catch((e) => {
        setError(errorMessage(e));
        void api.aiClients().then(setClients).catch(() => undefined);
      })
      .finally(() => setBusy(false));
  };

  const copyConfig = () => {
    void api
      .aiConfigSnippet()
      .then((s) => navigator.clipboard.writeText(s))
      .then(() => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1600);
      })
      .catch((e) => setError(errorMessage(e)));
  };

  // Only apps that are really here (or still connected from before) are listed.
  const list = (clients ?? []).filter((c) => c.installed || c.connected);
  const connected = list.filter((c) => c.connected);
  const found = list.filter((c) => c.installed);
  const names = (cs: AiClient[]) => cs.map((c) => c.name).join(", ");
  const lastUse = connected
    .filter((c) => c.last_used)
    .sort((a, b) => (b.last_used ?? 0) - (a.last_used ?? 0))[0];
  const status = !clients
    ? "Looking for AI apps…"
    : connected.length > 0
      ? `Connected: ${names(connected)}. ` +
        (lastUse
          ? `${lastUse.name} last used it ${relative(lastUse.last_used!)}.`
          : "Restart an app if it was open; it shows here once it has used ClipTrail.")
      : found.length > 0
        ? `Found on this computer: ${names(found)}.`
        : "No AI apps found on this computer. Use Copy config for any MCP app.";

  return (
    <Section title="AI assistants">
      <SessionAccess live={live} />
      <Row title="Read the live clipboard" error={errorLive}
        desc="Allow connected assistants to request the current clipboard, even before it appears in history. Copies from unknown or excluded apps are withheld.">
        <Switch label="Read the live clipboard" checked={live} onChange={onLive} />
      </Row>
      <Row
        title="Let AI assistants search my history"
        desc={
          <>
            {status}
            <span className="mt-1 flex items-start gap-1.5">
              <Bot size={13} className="mt-[2px] shrink-0 text-accent-text" />
              <span>
                Runs only on this computer; ClipTrail talks to no cloud. Sensitive clips are never shared.{" "}
                <button
                  className="text-accent-text hover:underline"
                  onClick={() => void api.openUrl(DOCS).catch(() => undefined)}
                >
                  How it works
                </button>
              </span>
            </span>
          </>
        }
        error={error}
      >
        <Switch
          label="Let AI assistants search my history"
          checked={connected.length > 0}
          disabled={busy || !clients || (connected.length === 0 && found.length === 0)}
          onChange={(on) => run(on ? api.aiConnectAll : api.aiDisconnectAll)}
        />
      </Row>

      <div className="flex items-center justify-between px-4 py-2.5">
        <button
          onClick={() => setChoose((v) => !v)}
          className="flex items-center gap-1.5 text-[12px] font-medium text-fg-3 hover:text-fg"
        >
          <ChevronDown size={13} className={cx("transition-transform duration-150", choose && "rotate-180")} />
          Choose apps
        </button>
        <Button size="sm" variant="ghost" icon={copied ? Check : Copy} onClick={copyConfig}>
          {copied ? "Copied" : "Copy config"}
        </Button>
      </div>

      {choose &&
        list.map((c) => (
          <Row
            key={c.id}
            title={c.name}
            desc={
              c.connected
                ? c.last_used
                  ? `Connected · used ${relative(c.last_used)}`
                  : "Connected · not used yet (restart the app)"
                : "Found on this computer"
            }
          >
            {c.connected ? (
              <Button size="sm" variant="ghost" disabled={busy} onClick={() => run(() => api.aiDisconnect(c.id))}>
                Disconnect
              </Button>
            ) : (
              <Button size="sm" disabled={busy} onClick={() => run(() => api.aiConnect(c.id))}>
                Connect
              </Button>
            )}
          </Row>
        ))}
    </Section>
  );
}

function SessionAccess({ live }: { live: boolean }) {
  const collections = useCollections();
  const [session, setSession] = useState<AiGrant | null>(null);
  const [code, setCode] = useState("");
  const [collection, setCollection] = useState("");
  const [minutes, setMinutes] = useState(15);
  const [rights, setRights] = useState({ save: false, pin: false, copy: false, live: false });
  const [error, setError] = useState("");
  useEffect(() => {
    let current = true;
    const refresh = () => void api.aiSession().then(s => { if (current) setSession(s); }).catch(() => {});
    refresh();
    const timer = setInterval(refresh, 5000);
    return () => { current = false; clearInterval(timer); };
  }, []);
  async function update(grant: AiGrant | null) {
    setError("");
    try {
      setSession(await api.aiAuthorize(grant));
      setCode("");
      setRights({ save: false, pin: false, copy: false, live: false });
    } catch (e) { setError(errorMessage(e)); }
  }
  return <div className="space-y-3 py-3 text-xs">
    <p>Ask your assistant to search ClipTrail, then enter its session code. Access starts read-only for one shared collection and ends when ClipTrail quits.</p>
    {session ? <>
      <p role="status">{collections.find(c => c.id === session.collection)?.name ?? "Collection unavailable"} · until {new Date(session.expires).toLocaleTimeString()} · Read
        {session.pin && ", pin"}{session.save && ", save"}{session.copy && ", copy"}{session.live && ", live reads"}</p>
      <Button size="sm" onClick={() => void update(null)}>Revoke session</Button>
    </> : <>
      <div className="flex flex-wrap gap-2">
        <input className="rounded border border-line p-2" aria-label="Session code" placeholder="16-character code" autoComplete="off" maxLength={16} value={code} onChange={e => setCode(e.target.value.trim().toUpperCase())} />
        <select className="max-w-48" aria-label="Collection to share" value={collection} onChange={e => setCollection(e.target.value)}>
          <option value="">Choose collection</option>
          {collections.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
        <select aria-label="Session duration" value={minutes} onChange={e => setMinutes(Number(e.target.value))}>
          {[5, 15, 30, 60].map(m => <option key={m} value={m}>{m} minutes</option>)}
        </select>
      </div>
      <div className="flex flex-wrap gap-3">
        {(["save", "pin", "copy", "live"] as const).map(k => <label key={k}><input type="checkbox" disabled={k === "live" && !live} checked={rights[k] && (k !== "live" || live)}
          onChange={e => setRights({ ...rights, [k]: e.target.checked })} /> {{save:"Save new text",pin:"Pin",copy:"Write clipboard",live:"Read matching live text"}[k]}</label>)}
      </div>
      <Button size="sm" disabled={!collection || !/^[0-9A-F]{16}$/.test(code)}
        onClick={() => void update({ code, collection, ...rights, live: live && rights.live, expires: Date.now() + minutes * 60000 })}>Approve session</Button>
    </>}
    {error && <p role="alert">{error}</p>}
  </div>;
}
