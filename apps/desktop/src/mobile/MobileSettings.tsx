import { syncProgress } from "../lib/syncProgress";
import { useEffect, useRef, useState } from "react";
import { formatDistanceToNowStrict } from "date-fns";
import {
  IconArrowLeft as ArrowLeft,
  IconBatteryCharging as BatteryCharging,
  IconBell as Bell,
  IconCircleCheck as CircleCheck,
  IconClipboardText as ClipboardPaste,
  IconLink as Link2,
  IconDeviceDesktop as Monitor,
  IconMoon as Moon,
  IconQrcode as QrCode,
  IconRefresh as RefreshCw,
  IconShieldCheck as ShieldCheck,
  IconSun as Sun,
  IconTrash as Trash2,
  IconPlugConnectedX as Unplug,
} from "@tabler/icons-react";
import { api, errorMessage, listen } from "../lib/api";
import { androidApi, type AndroidStatus, type SettingsScreen } from "../lib/android";
import { cx } from "../lib/cx";
import { untilLabel } from "../lib/format";
import { isAndroid } from "../lib/platform";
import {
  otherDevices,
  platformIcon,
  reconnectNow,
  refreshSync,
  setSyncView,
  SHOW_RELAY,
  syncApi,
  useSyncView,
  type PairOutcome,
} from "../lib/sync";
import { setThemePref } from "../lib/theme";
import type { Settings, SettingsView, ThemePref } from "../lib/types";
import { ClearHistoryDialog } from "../components/ClearHistoryDialog";
import { RelayCard } from "../components/RelayCard";
import { Button, Segmented, Switch } from "../components/ui";
import { Row, Section, Select } from "../dashboard/SettingsDialog";
import { UpdatesSection } from "./MobileUpdates";

function ago(t: number | null | undefined): string {
  if (!t) return "never";
  if (Date.now() - t < 45_000) return "just now";
  return `${formatDistanceToNowStrict(t)} ago`;
}

const SIGNALS: Record<string, string> = {
  APP_FOREGROUND: "opening ClipTrail",
  QS_TILE: "the Quick Settings tile",
  NOTIFICATION: "the notification button",
  SHARE: "Share",
  PROCESS_TEXT: "the text menu",
  IN_APP: "the Save button",
  SHORTCUT: "the app icon shortcut",
  WIDGET: "the home screen widget",
};

/** Settings as a full-screen sheet on the phone. */
export function MobileSettings({
  status,
  onStatus,
  pairLink,
  onPairLinkUsed,
  onClose,
}: {
  status: AndroidStatus | null;
  onStatus: (s: AndroidStatus) => void;
  pairLink: string | null;
  onPairLinkUsed: () => void;
  onClose: () => void;
}) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [errors, setErrors] = useState<Record<string, string | null>>({});
  const [clearing, setClearing] = useState(false);

  useEffect(() => {
    const load = () => void api.getSettings().then(setView).catch(() => undefined);
    load();
    const a = listen("settings-changed", load);
    const b = listen("capture-changed", load);
    return () => {
      a();
      b();
    };
  }, []);

  const save = async (patch: Partial<Settings>, field: string) => {
    if (!view) return;
    try {
      setView(await api.updateSettings(patch));
      setErrors((e) => ({ ...e, [field]: null }));
    } catch (e) {
      setErrors((x) => ({ ...x, [field]: errorMessage(e) }));
    }
  };

  const s = view?.settings;

  return (
    <div className="anim-sheet fixed inset-0 z-40 flex flex-col bg-bg">
      <div className="flex h-12 shrink-0 items-center gap-1 border-b border-line bg-bg px-1.5">
        <button
          aria-label="Back"
          onClick={onClose}
          className="grid h-10 w-10 place-items-center rounded-xl text-fg-2 active:bg-active"
        >
          <ArrowLeft size={21} strokeWidth={2} />
        </button>
        <span className="text-[15px] font-semibold text-fg">Settings</span>
      </div>

      <div className="scroll-y min-h-0 flex-1">
        <div className="space-y-6 px-4 pt-4 pb-10">
          <DevicesSection pairLink={pairLink} onPairLinkUsed={onPairLinkUsed} />

          {isAndroid && <CaptureSection status={status} onStatus={onStatus} view={view} />}

          {s && (
            <>
              <Section title="Appearance">
                <div className="px-4 py-3.5">
                  <div className="mb-2.5 text-[13px] font-medium text-fg">Theme</div>
                  <Segmented<ThemePref>
                    value={s.theme}
                    onChange={(t) => {
                      setThemePref(t, false);
                      void save({ theme: t }, "theme");
                    }}
                    options={[
                      { value: "system", label: "System", icon: Monitor },
                      { value: "light", label: "Light", icon: Sun },
                      { value: "dark", label: "Dark", icon: Moon },
                    ]}
                  />
                </div>
              </Section>

              <Section title="Privacy">
                <Row title="Keep new copies on this device"
                  desc="New captures stay out of sync even if you turn this off later. This cannot recall copies already shared."
                  error={errors.deviceOnly}>
                  <Switch label="Keep new copies on this device" checked={s.device_only}
                    onChange={(v) => void save({ device_only: v }, "deviceOnly")} />
                </Row>
                <Row
                  title="Clean links"
                  desc="Remove tracking parameters (utm_*, fbclid, …) from links you copy."
                  error={errors.cleanLinks}
                >
                  <Switch
                    label="Clean tracking parameters from links"
                    checked={s.clean_links}
                    onChange={(v) => void save({ clean_links: v }, "cleanLinks")}
                  />
                </Row>
                <Row title="Sensitive clips" desc="One-time codes and keys are masked and deleted after:" error={errors.ttl}>
                  <Select
                    value={String(s.sensitive_ttl_minutes)}
                    onChange={(v) => void save({ sensitive_ttl_minutes: Number(v) }, "ttl")}
                    options={[
                      ["5", "5 min"],
                      ["15", "15 min"],
                      ["60", "1 hour"],
                      ["1440", "1 day"],
                      ["10080", "7 days"],
                    ]}
                  />
                </Row>
                <div className="flex items-start gap-2 px-4 py-3 text-[12px] leading-[1.45] text-fg-3">
                  <ShieldCheck size={14} className="mt-[1px] shrink-0 text-success" />
                  ClipTrail skips clipboard items marked sensitive. Android can hide the source app, so exclusions may miss password manager copies.
                </div>
              </Section>

              <Section title="Storage">
                <Row title="Keep history" desc="Favorites are always kept." error={errors.retention}>
                  <Select
                    value={s.retention_days == null ? "forever" : String(s.retention_days)}
                    onChange={(v) => void save({ retention_days: v === "forever" ? null : Number(v) }, "retention")}
                    options={[
                      ["forever", "Forever"],
                      ["365", "1 year"],
                      ["90", "90 days"],
                      ["30", "30 days"],
                    ]}
                  />
                </Row>
              </Section>

              {isAndroid && <UpdatesSection />}

              <Section title="Danger zone">
                <Row title="Clear history" desc="Permanently delete the clips saved on this phone.">
                  <Button size="sm" variant="danger" icon={Trash2} onClick={() => setClearing(true)}>
                    Clear history…
                  </Button>
                </Row>
              </Section>
            </>
          )}

          <div className="flex items-center gap-3.5 rounded-2xl border border-line bg-panel px-4 py-3.5">
            <img src="/logo.svg" alt="" className="h-9 w-9" />
            <div className="min-w-0 flex-1">
              <div className="text-[13px] font-semibold text-fg">ClipTrail {view?.version ?? ""}</div>
              <div className="text-[12px] leading-[1.45] text-fg-3">
                Your clips stay on this phone, and go only to computers you pair, end-to-end encrypted. No
                telemetry. MIT license.
              </div>
            </div>
          </div>
        </div>
      </div>
      {clearing && <ClearHistoryDialog onClose={() => setClearing(false)} />}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Capture: the ways to save, the background service and its checklist

function CaptureSection({
  status: st,
  onStatus,
  view,
}: {
  status: AndroidStatus | null;
  onStatus: (s: AndroidStatus) => void;
  view: SettingsView | null;
}) {
  const [error, setError] = useState<string | null>(null);
  const run = (f: () => Promise<unknown>) => {
    f()
      .then(() => androidApi.status().then(onStatus))
      .then(() => setError(null))
      .catch((e) => setError(errorMessage(e)));
  };
  const open = (t: SettingsScreen) => run(() => androidApi.open(t));
  const capture = view?.capture;

  return (
    <Section title="Capture">
      <div className="px-4 py-3.5">
        <div className="text-[13px] font-medium text-fg">Ways to save what you copy</div>
        <div className="mt-0.5 text-[12.5px] leading-[1.45] text-fg-3">
          Android only lets the app you're using read the clipboard, so ClipTrail saves a copy when you ask it to.
        </div>
        <ul className="mt-2.5 space-y-1 text-[12.5px] leading-[1.45] text-fg-3">
          <li>
            Add the <span className="font-medium text-fg-2">Save clipboard</span> tile: swipe down twice › ✎ › drag it in.
          </li>
          <li>
            Long-press the ClipTrail icon › <span className="font-medium text-fg-2">Save clipboard</span>. Drag it out
            to put a one-tap button on your home screen.
          </li>
          <li>
            Add the <span className="font-medium text-fg-2">Save clipboard</span> widget: long-press the home screen ›
            Widgets › ClipTrail.
          </li>
          <li>
            <span className="font-medium text-fg-2">Share › Save to ClipTrail</span> from any app (text and images).
          </li>
          <li>
            Select text › ⋮ › <span className="font-medium text-fg-2">Save to ClipTrail</span>.
          </li>
          <li>Tap Save clipboard in ClipTrail to save the current item.</li>
        </ul>
        {st && st.lastCaptureAt > 0 && (
          <div className="mt-2.5 text-[12px] text-fg-3">
            Last saved {ago(st.lastCaptureAt)}
            {st.lastSignal ? ` via ${SIGNALS[st.lastSignal] ?? st.lastSignal}` : ""} · {st.captures} saved on this phone
          </div>
        )}
      </div>

      <Row title="Save clipboard on open"
        desc="Off by default, including after upgrading. Leave off for manual saves only. When on, opening or returning to ClipTrail reads the clipboard even when Android hides the source app."
        error={error}>
        <Switch label="Save clipboard on open" checked={st?.captureOnOpen ?? false}
          disabled={!st} onChange={(v) => run(() => androidApi.setCaptureOnOpen(v))} />
      </Row>
      <Row
        title="Save button in notifications"
        desc="Keeps a quiet ClipTrail notification with a Save clipboard button, and keeps sync with your computer going while ClipTrail is closed."
        error={error}
      >
        <Switch
          label="Save button in notifications"
          checked={st?.keepAlive ?? false}
          disabled={!st}
          onChange={(v) => run(() => androidApi.setKeepAlive(v))}
        />
      </Row>

      {st?.keepAlive && (
        <div className="space-y-1 px-2 py-2">
          <Step
            n={1}
            icon={Bell}
            done={st.notificationsAllowed}
            title="Allow notifications"
            detail="The Save clipboard button lives on the ClipTrail notification."
            action={{ label: "Allow", run: () => run(() => androidApi.requestNotifications()) }}
          />
          <Step
            n={2}
            icon={BatteryCharging}
            done={st.batteryUnrestricted}
            title="Keep ClipTrail running"
            detail={
              st.samsung
                ? "Allow unrestricted battery use. Then in Battery › Background usage limits: add ClipTrail to Never sleeping apps, and turn off Put unused apps to sleep."
                : "Allow unrestricted battery use so Android doesn't stop ClipTrail in the background."
            }
            action={{ label: "Allow", run: () => open("batteryOptimization") }}
            extra={st.samsung ? { label: "Battery settings", run: () => open("battery") } : undefined}
          />
        </div>
      )}

      <Row
        title="Pause saving"
        desc={
          capture?.paused
            ? capture.until
              ? `Paused — resumes in ${untilLabel(capture.until)}.`
              : "Paused until you resume."
            : "Nothing is saved while paused, from any path."
        }
      >
        {capture?.paused ? (
          <Button size="sm" variant="primary" onClick={() => void api.resumeCapture()}>
            Resume
          </Button>
        ) : (
          <div className="flex gap-1.5">
            <Button size="sm" onClick={() => void api.pauseCapture(15)}>
              15 min
            </Button>
            <Button size="sm" onClick={() => void api.pauseCapture(60)}>
              1 hour
            </Button>
          </div>
        )}
      </Row>
    </Section>
  );
}

function Step({
  n,
  icon: Icon,
  done,
  title,
  detail,
  action,
  extra,
}: {
  n: number;
  icon: typeof Bell;
  /** null = informational */
  done: boolean | null;
  title: string;
  detail: string;
  action: { label: string; run: () => void };
  extra?: { label: string; run: () => void };
}) {
  return (
    <div className={cx("flex gap-3 rounded-xl px-2.5 py-2.5", done === false && "bg-hover")}>
      <span
        className={cx(
          "mt-0.5 grid h-8 w-8 shrink-0 place-items-center rounded-full text-[12px] font-semibold",
          done ? "bg-[color-mix(in_oklab,var(--success)_16%,transparent)] text-success" : "bg-accent-soft text-accent-text",
        )}
      >
        {done ? <CircleCheck size={17} strokeWidth={2.2} /> : <Icon size={16} strokeWidth={2} aria-label={`Step ${n}`} />}
      </span>
      <div className="min-w-0 flex-1">
        <div className={cx("text-[13.5px] font-medium", done ? "text-fg-3" : "text-fg")}>{title}</div>
        {!done && <div className="mt-0.5 text-[12px] leading-[1.45] text-fg-3">{detail}</div>}
        {!done && (
          <div className="mt-2 flex gap-1.5">
            <Button size="sm" variant={done === false ? "primary" : "secondary"} onClick={action.run}>
              {action.label}
            </Button>
            {extra && (
              <Button size="sm" onClick={extra.run}>
                {extra.label}
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Devices: pair with the computer (QR / link), status, unpair

function DevicesSection({ pairLink, onPairLinkUsed }: { pairLink: string | null; onPairLinkUsed: () => void }) {
  const v = useSyncView();
  const [link, setLink] = useState("");
  const [pasting, setPasting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [paired, setPaired] = useState<PairOutcome | null>(null);
  const [confirmUnpair, setConfirmUnpair] = useState(false);
  const [reconnecting, setReconnecting] = useState(false);
  const started = useRef<string | null>(null);

  useEffect(() => refreshSync(), []);

  const pair = async (uri: string) => {
    setBusy(true);
    setError(null);
    try {
      const out = await syncApi.pair(uri.trim(), !manualOffer);
      setPaired(out);
      setPasting(false);
      setLink("");
      refreshSync();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const manualOffer = new URLSearchParams(link.trim().split("?")[1]).get("v") === "2";

  // A link identifies the hub. Sharing history requires a separate user action.
  useEffect(() => {
    if (!pairLink || started.current === pairLink || !v) return;
    started.current = pairLink;
    onPairLinkUsed();
    if (v.status.configured) {
      setError("This phone is already paired. Unpair it first to pair with another computer.");
      return;
    }
    setLink(pairLink);
    setPasting(true);
  }, [pairLink, v, onPairLinkUsed]);

  const scan = async () => {
    setError(null);
    try {
      const r = await androidApi.scanQr();
      if (r.text) {
        setLink(r.text);
        setPasting(true);
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  if (!v) return null;
  const st = v.status;
  const { gap, pending } = syncProgress(st);
  const isClient = st.configured && st.role === "client";
  const hub = otherDevices(v).find((d) => d.id !== st.device_id && !d.is_self);
  const HubIcon = platformIcon(hub?.platform ?? "windows");

  return (
    <>
    <Section title="Your computer">
      {paired && (
        <div className="anim-pop m-3 flex items-start gap-3 rounded-xl border border-line bg-panel-2 px-3.5 py-3">
          <CircleCheck size={19} className="mt-0.5 shrink-0 text-success" />
          <div className="min-w-0 flex-1 text-[13px]">
            <div className="font-semibold text-fg">Paired with {paired.hub_name}</div>
            <div className="mt-0.5 leading-[1.45] text-fg-3">
              Check code{" "}
              <span className="rounded-md bg-hover px-1.5 py-0.5 font-mono text-[14px] font-semibold tracking-[0.12em] text-fg">
                {paired.check_code}
              </span>{" "}
              should match the one on your computer. If it doesn't, unpair below.
            </div>
          </div>
        </div>
      )}

      {!isClient ? (
        <div className="px-4 py-4">
          <div className="flex items-start gap-3">
            <span className="grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-accent-soft text-accent-text">
              <Monitor size={19} strokeWidth={2} />
            </span>
            <div className="min-w-0 flex-1">
              <div className="text-[14px] font-semibold text-fg">Sync with your computer</div>
              <div className="mt-0.5 text-[12.5px] leading-[1.45] text-fg-3">
                Connect both devices to the same Wi-Fi. On your PC, open ClipTrail › Settings › Devices › Connect phone.
              </div>
            </div>
          </div>
          <div className="mt-3.5 grid grid-cols-2 gap-2">
            <Button variant="primary" icon={QrCode} disabled={busy} onClick={() => void scan()} className="h-10 text-[13px]">
              Scan QR code
            </Button>
            <Button icon={Link2} disabled={busy} onClick={() => setPasting((p) => !p)} className="h-10 text-[13px]">
              Paste link
            </Button>
          </div>
          {pasting && (
            <div className="anim-drop mt-3 space-y-2">
              <textarea
                value={link}
                onChange={(e) => setLink(e.target.value)}
                placeholder="cliptrail://pair?…"
                rows={3}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                className="code block w-full resize-none rounded-xl border border-line bg-panel-2 px-3 py-2.5 text-[12px] break-all text-fg outline-none focus:border-accent"
              />
              <div className="flex gap-2">
                <Button
                  icon={ClipboardPaste}
                  onClick={() =>
                    void (isAndroid ? androidApi.readClipboard().then((r) => r.text) : navigator.clipboard.readText())
                      .then((t) => {
                        setError(null);
                        setLink(t.trim());
                      })
                      .catch(() => setError("Couldn't read the clipboard; long-press the box and paste"))
                  }
                >
                  Paste
                </Button>
                <Button
                  variant="primary"
                  className="flex-1"
                  disabled={busy || !link.trim().startsWith("cliptrail://pair")}
                  onClick={() => void pair(link)}
                >
                  {busy ? "Pairing…" : manualOffer ? "Pair to receive clips" : "Connect and sync history"}
                </Button>
              </div>
              <p className="text-[12px] text-fg-3">{manualOffer ? "You’ll receive selected clips. The history already on both devices stays private." : "Pairing shares existing history and new clips allowed by your privacy settings. On Android, use Share → ClipTrail or Save clipboard to add clips."}</p>
            </div>
          )}
          {busy && !pasting && <div className="mt-3 text-[12.5px] text-fg-3">Pairing…</div>}
          {error && <div className="anim-fade mt-3 text-[12.5px] font-medium text-danger">{error}</div>}
        </div>
      ) : (
        <>
          <div className="flex items-center gap-3 px-4 py-3.5">
            <span className="relative grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-hover text-fg-2">
              <HubIcon size={18} strokeWidth={1.9} />
              {st.connected && (
                <span className="absolute -right-0.5 -bottom-0.5 h-3 w-3 rounded-full border-2 border-[var(--panel)] bg-success" />
              )}
            </span>
            <div className="min-w-0 flex-1">
              <div className="truncate text-[14px] font-semibold text-fg">{st.hub_name ?? "Your computer"}</div>
              <div className="truncate text-[12px] text-fg-3">
                {!v.enabled
                  ? "Sync is off"
                  : st.connected
                    ? st.space_id?.startsWith("manual-") ? "Connected · receiving selected clips" : pending ? "Connected · work pending" : "Connected"
                    : `Not connected${st.last_error ? ` · ${st.last_error}` : " · same Wi-Fi?"}`}
              </div>
            </div>
            <Switch
              label="Sync with my computer"
              checked={v.enabled}
              onChange={(on) =>
                void syncApi
                  .setEnabled(on)
                  .then(setSyncView)
                  .catch((e) => setError(errorMessage(e)))
              }
            />
          </div>
          {v.enabled && !st.connected && (
            <div className="flex items-center gap-3 px-4 pb-3">
              <div className="min-w-0 flex-1 text-[12px] leading-[1.45] text-fg-3">
                It retries on its own every minute or so. Same Wi-Fi as the computer, and ClipTrail running there?
              </div>
              <Button
                size="sm"
                variant="primary"
                icon={RefreshCw}
                disabled={reconnecting}
                onClick={() => {
                  setReconnecting(true);
                  setError(null);
                  void reconnectNow()
                    .then((ok) => {
                      if (!ok) setError(`Still can't reach ${st.hub_name ?? "your computer"}.`);
                    })
                    .catch((e) => setError(errorMessage(e)))
                    .finally(() => setReconnecting(false));
                }}
              >
                {reconnecting ? "Connecting…" : "Reconnect"}
              </Button>
            </div>
          )}
          {pending && (
            <div className="px-4 py-2.5 text-[12px] text-fg-3">
              {gap > 0 && `Sequence gap of ${gap}. `}
              {st.outbox > 0 && `${st.outbox} change${st.outbox === 1 ? "" : "s"} waiting to send. `}
              {st.pending_images > 0 && `${st.pending_images} image${st.pending_images === 1 ? "" : "s"} to fetch.`}
            </div>
          )}
          <div className="flex items-center gap-3 px-4 py-3">
            <div className="min-w-0 flex-1 text-[12px] leading-[1.45] text-fg-3">
              Unpairing stops sync. Clips on this phone stay.
            </div>
            <Button
              size="sm"
              variant={confirmUnpair ? "danger" : "secondary"}
              icon={Unplug}
              onClick={() => {
                if (!confirmUnpair) {
                  setConfirmUnpair(true);
                  window.setTimeout(() => setConfirmUnpair(false), 3500);
                  return;
                }
                setConfirmUnpair(false);
                setPaired(null);
                void syncApi
                  .unpair()
                  .then((ok) => {
                    setError(ok ? null : "Unpaired here. The computer was unreachable; remove the phone there too.");
                    refreshSync();
                  })
                  .catch((e) => setError(errorMessage(e)));
              }}
            >
              {confirmUnpair ? "Tap to confirm" : "Unpair"}
            </Button>
          </div>
          {error && <div className="px-4 pb-3 text-[12.5px] font-medium text-danger">{error}</div>}
        </>
      )}
    </Section>
    {SHOW_RELAY && isClient && v.enabled && (
      <Section title="Sync anywhere">
        <RelayCard view={v} mobile />
      </Section>
    )}
    </>
  );
}
