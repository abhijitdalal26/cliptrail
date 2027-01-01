import { useEffect, useRef, useState, type ReactNode } from "react";
import { format } from "date-fns";
import {
  IconCheck as Check,
  IconClipboard as Clipboard,
  IconClipboardTypography as ClipboardType,
  IconCopy as Copy,
  IconDownload as Download,
  IconExternalLink as ExternalLink,
  IconEye as Eye,
  IconEyeOff as EyeOff,
  IconFile as FileIcon,
  IconFolderMinus as FolderMinus,
  IconFolderOpen as FolderOpen,
  IconLoader2 as Loader2,
  IconMail as Mail,
  IconClick as MousePointerClick,
  IconRotate as RotateCcw,
  IconDeviceFloppy as Save,
  IconStar as Star,
  IconStopwatch as Timer,
  IconTrash as Trash2,
} from "@tabler/icons-react";
import { ImageSearch } from "./ImageSearch";
import { api, assetUrl, errorMessage, isTauri } from "../lib/api";
import { appName } from "../lib/apps";
import { cx } from "../lib/cx";
import { fullDate, isLightColor, parseColor, parseUrl, plural, relative, splitPath, untilLabel } from "../lib/format";
import { useHighlighted } from "../lib/highlight";
import { MOD } from "../lib/hooks";
import { isAndroid } from "../lib/platform";
import { KIND_META, subkindLabel } from "../lib/kinds";
import type { Clip, ClipSummary } from "../lib/types";
import { AppAvatar, Button, IconButton, KindBadge } from "../components/ui";
import { platformIcon, syncApi, useSyncView, useOtherDevice, type ImportedFile } from "../lib/sync";
import { Actions } from "./Actions";
import { FilePreview } from "../components/FilePreview";
import { mediaKind } from "../lib/media";
import { toast as showToast } from "../lib/toast";
import { CollectionIcon, CollectionMenu } from "../components/Collections";
import { useCollections } from "../lib/collections";
import { sheetShape, phoneDestination, copySelected, excerptFor, favoriteName, sensitiveAction } from "../lib/preview";
import { MatchExcerpt } from "../components/MatchExcerpt";

interface Props {
  summary: ClipSummary | null;
  onCopy: (id: string, plain: boolean) => Promise<boolean>;
  onTogglePin: (clip: ClipSummary) => void;
  onDelete: (clip: ClipSummary) => void;
  toast: (msg: string) => void;
  /** Trash view: Restore / Delete forever instead of copy and favorite. */
  trash?: boolean;
  onRestore?: (clip: ClipSummary) => void;
  onPurge?: (clip: ClipSummary) => void;
}

type Tab = "details" | "actions";

/** The clip panel: title and favorite/delete on top, then the content (click to copy), details and the actions. */
export function Preview({ summary, onCopy, onTogglePin, onDelete, toast, trash, onRestore, onPurge }: Props) {
  const [full, setFull] = useState<Clip | null>(null);
  const [tab, setTab] = useState<Tab>("details");
  const id = summary?.id;
  const phones = useSyncView()?.phones?.filter(phone => phone.policy !== "off") ?? [];
  const remote = useRemoteFiles(summary, toast);

  useEffect(() => {
    if (!id) return;
    let alive = true;
    api
      .getClip(id)
      .then((c) => alive && setFull(c))
      .catch(() => alive && setFull(null));
    return () => {
      alive = false;
    };
  }, [id, summary?.last_seen_at]);

  if (!summary) return <NoSelection />;
  const clip: Clip | null = full && full.id === summary.id ? { ...full, ...summary } : null;
  const s = summary;
  const sub = subkindLabel(s.kind, s.subkind);
  // Images copied in a browser remember the page (see clipd-capture cfhtml).
  const page = s.kind === "image" ? parseUrl(s.preview) : null;
  const sheet = clip?.text && !s.masked && s.kind !== "sensitive" ? sheetShape(clip.text) : null;
  const hasActions = !trash && !s.masked && !["sensitive", "image", "file"].includes(s.kind);
  const shownTab: Tab = hasActions ? tab : "details";

  return (
    <div key={s.id} className="anim-fade flex h-full min-h-0 flex-col">
      <div className="scroll-y selectable min-h-0 flex-1 overflow-x-hidden">
        {/* Title, when and where, favorite and delete */}
        <div className="flex items-start gap-2 px-5 pt-5">
          <div className="min-w-0 flex-1">
            <h2 className="line-clamp-2 text-[15.5px] leading-[1.35] font-semibold tracking-[-0.015em] break-words text-fg">
              {clipTitle(s)}
            </h2>
            <MetaLine summary={s} trash={trash} />
          </div>
          {!trash && (
            <div className="-mt-0.5 -mr-1.5 flex shrink-0 items-center">
              {!s.masked && <CollectionMenu clip={s} compact />}
              {s.masked && s.collection_id && (
                <IconButton
                  icon={FolderMinus}
                  label="Remove from collection"
                  onClick={() => void api.setClipCollection(s.id, null).catch((e) => toast(errorMessage(e)))}
                />
              )}
              {(!s.masked || s.pinned) && <button
                aria-label={s.pinned ? "Remove from favorites" : "Add to favorites"}
                aria-pressed={s.pinned}
                title={`${s.pinned ? "Remove from favorites" : "Add to favorites"} (${MOD}+P)`}
                onClick={() => onTogglePin(s)}
                className={cx(
                  "grid h-8 w-8 place-items-center rounded-lg transition-colors hover:bg-hover",
                  s.pinned ? "text-[#f5b301]" : "text-fg-3 hover:text-fg",
                )}
              >
                <Star size={17} strokeWidth={2} className={cx(s.pinned && "fill-current")} />
              </button>}
              <IconButton icon={Trash2} label={isAndroid || s.masked ? "Delete permanently" : "Move to Trash"} shortcut="Del" tone="danger" onClick={() => onDelete(s)} />
            </div>
          )}
        </div>

        {!trash && s.pinned && !s.masked && s.kind !== "sensitive" && (
          <FavoriteName key={favoriteName(s)} clip={s} />
        )}

        {hasActions && !isAndroid && clip?.text && full?.last_seen_at === s.last_seen_at && (
          <TextWorkbench key={s.id + ":" + s.last_seen_at} source={clip.text} summary={s}
            phones={s.kind === "text" || s.kind === "link" ? phones : []} toast={toast} />
        )}

        {/* The content; clicking it copies it (dragging still selects part of it) */}
        <div className="px-5 pt-3.5">
          <MatchExcerpt clip={s} />
          <CopyArea
            enabled={!trash && !s.masked && s.kind !== "sensitive" && (!remote.enabled || (!remote.busy && mediaKind(s.files[remote.sel] ?? "") === "image"))}
            onCopy={() => remote.enabled ? copySelected(s.files, remote.sel, remote.copyImage) : onCopy(s.id, false)}
          >
            <Body summary={s} clip={clip} toast={toast} remote={remote} />
          </CopyArea>
        </div>

        {!trash && isTauri && !isAndroid && /Windows/i.test(navigator.userAgent) && s.kind === "image" && !s.masked && (
          <ImageSearch key={s.id} id={s.id} available={!!clip?.image_path} />
        )}

        {/* Tabs */}
        <div className="mt-3 flex gap-5 border-b border-line px-5">
          <TabButton on={shownTab === "details"} onClick={() => setTab("details")}>
            Details
          </TabButton>
          {hasActions && (
            <TabButton on={shownTab === "actions"} onClick={() => setTab("actions")}>
              Quick actions
            </TabButton>
          )}
        </div>

        {shownTab === "details" ? (
          <dl className="px-5 py-1 text-[12.5px]">
            <Row label="Category">
              <span className="inline-flex items-center gap-1.5">
                {KIND_META[s.kind].label}
                {sub && <KindBadge kind={s.kind} label={sub} />}
              </span>
            </Row>
            {/* No "Unknown app" row: phones can't tell which app a copy came from. */}
            {s.source_app && (
              <Row label="Source">
                <span className="inline-flex items-center gap-1.5">
                  <AppAvatar app={s.source_app} size={14} />
                  {appName(s.source_app)}
                </span>
              </Row>
            )}
            {page && (
              <Row label="From">
                <button
                  className="truncate text-accent-text hover:underline"
                  title={s.preview}
                  onClick={() => void api.openUrl(s.preview).catch((e) => toast(errorMessage(e)))}
                >
                  {page.host}
                </button>
              </Row>
            )}
            <DeviceRow deviceId={s.device_id} />
            <CollectionRow id={s.collection_id ?? null} />
            <Row label={s.kind === "image" ? "Resolution" : "Size"}>{sizeLabel(s)}</Row>
            <Row label="Copied">
              <span title={fullDate(s.created_at)}>
                {s.copy_count === 1
                  ? `Once · ${shortDate(s.created_at)}`
                  : `${s.copy_count} times · first on ${shortDate(s.created_at)}`}
              </span>
            </Row>
            {isTauri && !isAndroid && !s.masked && !trash && s.kind !== "sensitive" && (
              <LocalLabels key={s.id + ":" + s.last_seen_at} summary={s} toast={toast} />
            )}
            {isTauri && !isAndroid && !s.masked && !trash && <CopyDates key={s.id+":"+s.copy_count} id={s.id} />}
            {hasActions && isTauri && !isAndroid && <LocalDeadline key={s.id+":"+s.last_seen_at} summary={s} toast={toast} />}
            {sheet && <Row label="Tab-separated">
              <div className="max-w-64 space-y-1">
                <p>{sheet.rows} rows × {sheet.columns} columns · Plain text keeps tabs without cell styling.</p>
                {hasActions && isTauri && !isAndroid && <Button size="sm" onClick={() =>
                  void api.copyTable(s.id, s.last_seen_at).then(() => toast("Copied table and plain text"), e => toast(errorMessage(e)))}>
                  Copy as table
                </Button>}
              </div>
            </Row>}
            {clip?.html && <Row label="Format">Rich text · HTML stays local</Row>}
            {s.expires_at && <Row label="Expires">in {untilLabel(s.expires_at)}</Row>}
            {trash && s.deleted_at && <Row label="Deleted">{fullDate(s.deleted_at)}</Row>}
          </dl>
        ) : (
          <div className="pt-4">
            <Actions summary={s} original={clip?.text ?? null} bare />
          </div>
        )}
      </div>

      {/* Primary actions */}
      <div className="space-y-2 border-t border-line px-5 py-4">
        {trash ? (
          <>
            <Button variant="primary" icon={RotateCcw} onClick={() => onRestore?.(s)} className="h-10 w-full text-[13px]">
              Restore
            </Button>
            <Button variant="danger" icon={Trash2} onClick={() => onPurge?.(s)} className="h-9 w-full">
              Delete forever
            </Button>
          </>
        ) : (
          <>
            {remote.enabled ? (
              <RemoteFileActions summary={s} remote={remote} />
            ) : (
              <>
                <Button variant="primary" icon={Copy} onClick={() => onCopy(s.id, false)} className="h-10 w-full text-[13px]">
                  Copy
                </Button>
                <SecondaryAction summary={s} clip={clip} onCopy={onCopy} toast={toast} />
              </>
            )}
            {page && !isAndroid && (
              <Button
                icon={ExternalLink}
                className="h-9 w-full"
                title={s.preview}
                onClick={() => void api.openUrl(s.preview).catch((e) => toast(errorMessage(e)))}
              >
                Open page
              </Button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** The one extra action that fits this kind of clip (open, show, save, plain copy). */
function SecondaryAction({
  summary: s,
  clip,
  onCopy,
  toast,
}: {
  summary: ClipSummary;
  clip: Clip | null;
  onCopy: (id: string, plain: boolean) => void;
  toast: (m: string) => void;
}) {
  const fail = (e: unknown) => toast(errorMessage(e));
  const cls = "h-9 w-full";
  switch (s.kind) {
    case "link": {
      if (!clip?.text || s.masked) return null;
      const url = clip.text;
      if (isAndroid) return <PhoneDestination key={url} value={url} fail={fail} />;
      return (
        <Button icon={ExternalLink} className={cls} onClick={() => api.openUrl(url).catch(fail)}>
          Open in browser
        </Button>
      );
    }
    case "file":
      // Phone: every file has its own Import (and, for images, Copy / Save) button in the list above.
      if (isAndroid) return null;
      return s.files.length > 0 ? (
        <Button icon={FolderOpen} className={cls} onClick={() => api.revealPath(s.files[0]).catch(fail)}>
          Open in folder
        </Button>
      ) : null;
    case "image":
      if (isAndroid) return null;
      // A screenshot linked to the file the OS saved: show the real file.
      if (s.files.length > 0) {
        return (
          <Button
            icon={FolderOpen}
            title={s.files[0]}
            className={cls}
            onClick={() => api.revealPath(s.files[0]).catch(fail)}
          >
            Open in folder
          </Button>
        );
      }
      return (
        <Button
          icon={Download}
          title="Save a copy of this image as a PNG file"
          className={cls}
          onClick={() =>
            api
              .saveImage(s.id)
              .then((path) => path && toast(`Saved ${splitPath(path).name}`))
              .catch(fail)
          }
        >
          Save as…
        </Button>
      );
    case "contact": {
      if (!clip?.text || s.masked) return null;
      const v = clip.text;
      if (isAndroid) return <PhoneDestination key={v} value={v} fail={fail} />;
      return s.subkind === "email" || v.includes("@") ? (
        <Button icon={Mail} className={cls} onClick={() => api.openUrl(`mailto:${v}`).catch(fail)}>
          Write email
        </Button>
      ) : null;
    }
    case "sensitive":
      return null;
    default:
      return clip?.html ? (
        <Button icon={ClipboardType} className={cls} onClick={() => onCopy(s.id, true)} title="Copy without formatting">
          Copy as plain text
        </Button>
      ) : null;
  }
}

/** A short, human title for the clip. */
function clipTitle(s: ClipSummary): string {
  switch (s.kind) {
    case "image":
      return s.subkind === "screenshot" ? "Screenshot" : "Image";
    case "link":
      return parseUrl(s.preview)?.host ?? s.preview;
    case "file": {
      const { name } = splitPath(s.files[0] ?? s.preview);
      return s.files.length > 1 ? `${name} and ${s.files.length - 1} more` : name;
    }
    case "sensitive":
      return subkindLabel("sensitive", s.subkind) ?? "Sensitive";
    case "code":
      return firstLine(s.preview) || (subkindLabel("code", s.subkind) ?? "Code");
    default:
      return firstLine(s.preview) || KIND_META[s.kind].label;
  }
}

function firstLine(text: string): string {
  const line = text.split("\n").find((l) => l.trim()) ?? "";
  return line.trim().slice(0, 120);
}

/** "Nov 5, 7:22 PM" (with the year when it isn't this year). */
function shortDate(ms: number): string {
  const d = new Date(ms);
  return format(d, d.getFullYear() === new Date().getFullYear() ? "MMM d, h:mm a" : "MMM d, yyyy, h:mm a");
}

function TabButton({ on, onClick, children }: { on: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      onClick={onClick}
      className={cx(
        "-mb-px border-b-2 pt-1 pb-2 text-[12.5px] font-medium transition-colors",
        on ? "border-accent text-fg" : "border-transparent text-fg-3 hover:text-fg-2",
      )}
    >
      {children}
    </button>
  );
}

function sizeLabel(s: ClipSummary): string {
  if (s.kind === "image") return s.width && s.height ? `${s.width} × ${s.height}` : "—";
  if (s.kind === "file") return plural(s.files.length, "item");
  if (s.line_count > 1) return `${plural(s.char_count, "character")} · ${plural(s.line_count, "line")}`;
  return plural(s.char_count, "character");
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4 border-b border-line py-2.5 last:border-b-0">
      <dt className="shrink-0 text-fg-3">{label}</dt>
      <dd className="min-w-0 truncate text-right text-fg">{children}</dd>
    </div>
  );
}

/** Device row in the details list (only shown for clips from another device). */
/** "Copied 2 min ago · Chrome", or the device when the app isn't known. */
function MetaLine({ summary: s, trash }: { summary: ClipSummary; trash?: boolean }) {
  const other = useOtherDevice(s.device_id);
  const where = s.source_app ? appName(s.source_app) : other ? `on ${other.name}` : null;
  return (
    <div className="mt-1 flex items-center gap-1.5 text-[12px] text-fg-3">
      <span className="shrink-0">
        {trash && s.deleted_at ? `Deleted ${relative(s.deleted_at)}` : `Copied ${relative(s.last_seen_at)}`}
      </span>
      {where && (
        <>
          <span className="text-fg-4">·</span>
          <span className="truncate">{where}</span>
        </>
      )}
    </div>
  );
}

/** Wraps the clip content: a click copies it, with a brief "Copied" badge. */
function CopyArea({ enabled, onCopy, children }: { enabled: boolean; onCopy: () => Promise<boolean>; children: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  if (!enabled) return <>{children}</>;
  return (
    <div
      title="Click to copy"
      onClick={async (e) => {
        // Buttons inside the content (colour values, show in folder) do their own thing,
        // and a click that ends a text selection keeps the selection instead.
        if ((e.target as HTMLElement).closest("button, a, input, select, textarea")) return;
        if (window.getSelection()?.toString()) return;
        if (!await onCopy()) return;
        setCopied(true);
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setCopied(false), 1100);
      }}
      className="group/copy relative cursor-pointer rounded-xl transition-shadow hover:shadow-[0_0_0_2px_color-mix(in_oklab,var(--accent)_32%,transparent)]"
    >
      {children}
      <span
        className={cx(
          "pointer-events-none absolute top-2 right-2 inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11.5px] font-semibold shadow-soft transition-opacity duration-150",
          copied
            ? "bg-accent text-accent-fg opacity-100"
            : "bg-panel text-fg-2 opacity-0 group-hover/copy:opacity-100",
        )}
      >
        {copied ? <Check size={13} strokeWidth={2.6} /> : <Copy size={12} strokeWidth={2.2} />}
        {copied ? "Copied" : "Click to copy"}
      </span>
    </div>
  );
}

function DeviceRow({ deviceId }: { deviceId: string }) {
  const d = useOtherDevice(deviceId);
  if (!d) return null;
  const Icon = platformIcon(d.platform);
  return (
    <Row label="Device">
      <span className="inline-flex items-center gap-1.5">
        <Icon size={13} strokeWidth={2} className="shrink-0 text-fg-3" />
        {d.name}
      </span>
    </Row>
  );
}

function NoSelection() {
  return (
    <div className="grid h-full place-items-center px-8 text-center">
      <div>
        <div className="mx-auto mb-3 grid h-11 w-11 place-items-center rounded-xl bg-hover text-fg-3">
          <MousePointerClick size={20} strokeWidth={1.8} />
        </div>
        <div className="text-[13px] font-medium text-fg-2">Select a clip to preview it</div>
        <div className="mt-1 text-[12px] text-fg-3">Use ↑ ↓ to move, Enter to copy</div>
      </div>
    </div>
  );
}

function Loading() {
  return (
    <div className="space-y-2.5">
      {[92, 100, 76, 88, 54].map((w, i) => (
        <div key={i} className="skeleton h-3 rounded" style={{ width: `${w}%` }} />
      ))}
    </div>
  );
}

function Body({
  summary: s,
  clip,
  toast,
  remote,
}: {
  summary: ClipSummary;
  clip: Clip | null;
  toast: (m: string) => void;
  remote: RemoteFilesApi;
}) {
  const matchingLine = excerptFor(s)?.line;
  const loadedText = clip?.text;
  const textRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!textRef.current || !loadedText || !matchingLine) return;
    // Use a Range for wrapped text and code. This keeps highlighting and the
    // copied body unchanged and resolves the actual offset after wrapping.
    const root = textRef.current.querySelector("pre:not([aria-hidden])") ?? textRef.current;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let remaining = matchingLine - 1;
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (node.parentElement?.closest('[aria-hidden="true"]')) continue;
      const value = node.nodeValue ?? "";
      let pos = 0;
      while (remaining && pos < value.length) {
        const next = value.indexOf("\n", pos);
        if (next < 0) break;
        pos = next + 1;
        remaining--;
      }
      if (remaining || pos >= value.length) continue;
      const range = new Range();
      range.setStart(node, pos);
      range.setEnd(node, pos + 1);
      const box = node.parentElement?.closest<HTMLElement>(".scroll-y");
      if (box) box.scrollTop += range.getBoundingClientRect().top - box.getBoundingClientRect().top - 12;
      break;
    }
  }, [matchingLine, s.id, loadedText]);
  switch (s.kind) {
    case "image":
      return (
        <div className="checker overflow-hidden rounded-xl shadow-[0_0_0_1px_var(--border)]">
          <img
            src={assetUrl(clip?.image_path ?? s.thumb_path)}
            alt="Copied image"
            draggable={false}
            className="block h-auto max-h-[42vh] w-full object-contain"
          />
        </div>
      );
    case "code":
      return clip ? <div ref={textRef}><CodeBlock code={clip.text ?? s.preview} lang={s.subkind} /></div> : <Loading />;
    case "link":
      return <LinkView url={clip?.text ?? s.preview} />;
    case "color":
      return <ColorView value={clip?.text ?? s.preview} toast={toast} />;
    case "file": {
      if (isAndroid) return <RemoteFiles summary={s} remote={remote} />;
      const media = s.files.find((f) => mediaKind(f));
      return (
        <div className="space-y-3">
          {media && <FilePreview path={media} />}
          <FilesView files={s.files} />
        </div>
      );
    }
    case "sensitive":
      return <SensitiveView key={s.id} clip={clip} summary={s} />;
    case "contact":
      return <ContactView value={clip?.text ?? s.preview} sub={s.subkind} />;
    default:
      return clip ? (
        <div dir="auto" ref={textRef} className="scroll-y max-h-[38vh] rounded-xl border border-line bg-panel-2 px-4 py-3 text-[13.5px] leading-[1.65] break-words whitespace-pre-wrap text-fg">
          {clip.text}
        </div>
      ) : (
        <Loading />
      );
  }
}

export function CodeBlock({ code, lang }: { code: string; lang: string | null }) {
  const html = useHighlighted(code, lang);
  const lines = code.split("\n").length;
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-panel-2">
      <div className="flex items-center justify-between border-b border-line px-3 py-1.5 text-[11px] text-fg-3">
        <span className="font-medium">{subkindLabel("code", lang) ?? "Plain text"}</span>
        <span className="tabular-nums">{plural(lines, "line")}</span>
      </div>
      <div className="scroll-y flex max-h-[38vh] overflow-x-auto">
        <pre
          aria-hidden
          className="code sticky left-0 shrink-0 border-r border-line bg-panel-2 px-2.5 py-3 text-right text-[12px] leading-[20px] text-fg-4 select-none"
        >
          {Array.from({ length: lines }, (_, i) => i + 1).join("\n")}
        </pre>
        <pre
          className="code min-w-0 flex-1 px-3.5 py-3 text-[12px] leading-[20px] whitespace-pre text-fg"
          dangerouslySetInnerHTML={{ __html: html }}
        />
      </div>
    </div>
  );
}

function LocalLabels({summary, toast}: {summary: ClipSummary; toast: (message: string) => void}) {
  const [labels, setLabels] = useState<string[]>([]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(true);
  const [failed, setFailed] = useState(false);
  const { id, last_seen_at: seen } = summary;
  useEffect(() => {
    let current = true;
    void api.localLabels(id, seen).then(
      values => { if (current) { setLabels(values); setBusy(false); } },
      () => { if (current) setFailed(true); }
    );
    return () => { current = false; };
  }, [id, seen]);

  async function change(label: string, add: boolean) {
    if (busy || !label.trim()) return;
    setBusy(true);
    try {
      setLabels(await api.localLabels(id, seen, [label, add]));
      if (add) setInput("");
    } catch (e) {
      toast(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return <Row label="Local labels">
    {failed ? "Unavailable" : <div className="max-w-60 space-y-1">
      <div className="flex flex-wrap gap-1">
        {labels.map(label => <button key={label} disabled={busy} aria-label={"Remove label " + label}
          className="max-w-full truncate rounded bg-panel px-2 py-1 hover:text-danger"
          title={'Search with ? label:"' + label + '"'} onClick={() => void change(label, false)}>
          <bdi>{label}</bdi> ×
        </button>)}
      </div>
      <form className="flex gap-1" onSubmit={e => {e.preventDefault(); void change(input, true);}}>
        <input className="min-w-0 flex-1 border-b border-line" aria-label="New local label"
          maxLength={48} placeholder="Add a label" value={input} disabled={busy}
          onChange={e => setInput(e.target.value)} />
        <Button size="sm" type="submit" disabled={busy || !input.trim()}>Add</Button>
      </form>
      <p className="text-xs text-fg-3">Only on this device. Labels do not keep clips from expiring.</p>
    </div>}
  </Row>;
}

function LocalDeadline({summary:s,toast}:{summary:ClipSummary;toast:(s:string)=>void}) {
  const [date,setDate]=useState("");
  const save=(deadline:number|null)=>void api.localDeadline(s.id,s.last_seen_at,deadline)
    .then(()=>toast(deadline ? "Local deletion scheduled" : "Deadline cleared"),e=>toast(errorMessage(e)));
  return <Row label="Device-only text"><details>
    <summary>Schedule deletion</summary>
    <p className="max-w-56">Only for text already restricted to this device. Delete at local time even if pinned or filed. Copies on other devices stay there.</p>
    <input type="datetime-local" aria-label="Local deletion time" value={date} onChange={e=>setDate(e.target.value)}/>
    <div><Button size="sm" disabled={!date || !Number.isFinite(Date.parse(date))} onClick={()=>save(Date.parse(date))}>Schedule</Button>
    {s.expires_at && <Button size="sm" onClick={()=>save(null)}>Clear deadline</Button>}</div>
  </details></Row>;
}

function CopyDates({id}:{id:string}) {
  const [dates,setDates]=useState<number[]>([]);
  useEffect(() => {
    let active=true;
    void api.copyDates(id).then(list=>{if(active)setDates(list);}).catch(()=>{});
    return ()=>{active=false;};
  },[id]);
  if (!dates.length) return null;
  return <Row label="Local captures"><details><summary>{dates.length} recorded</summary>
    {dates.map(t=><div key={t}>{fullDate(t)}</div>)}</details></Row>;
}

function PhoneDestination({value, fail}: {value:string; fail:(e:unknown)=>void}) {
  const [review, setReview] = useState(false);
  const destination = phoneDestination(value);
  if (!destination) return null;
  if (!review) return <Button onClick={() => setReview(true)}>Review destination</Button>;
  return <div className="space-y-2">
    <p className="break-all text-xs" dir="ltr">{destination}</p>
    <Button onClick={() => {setReview(false); void api.openUrl(destination).catch(fail);}}>Open in another app</Button>
    <Button onClick={() => setReview(false)}>Cancel</Button>
  </div>;
}

function LinkView({ url }: { url: string }) {
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-panel-2">
      <div className="code px-4 py-3 text-[12px] leading-[1.6] break-all text-fg-2">{url}</div>
    </div>
  );
}

function ColorView({ value, toast }: { value: string; toast: (m: string) => void }) {
  const c = parseColor(value);
  if (!c) return <div className="code text-[13px]">{value}</div>;
  const light = isLightColor(c.hex);
  const rows: [string, string][] = [
    ["HEX", c.hex],
    ["RGB", c.rgb],
    ["HSL", c.hsl],
  ];
  return (
    <div className="space-y-3">
      <div className="checker overflow-hidden rounded-xl shadow-[inset_0_0_0_1px_var(--border)]">
        <div
          className="flex h-40 items-end p-4"
          style={{ background: c.css, color: light ? "rgb(0 0 0 / 0.75)" : "rgb(255 255 255 / 0.92)" }}
        >
          <span className="code text-[20px] font-semibold tracking-tight">{value}</span>
        </div>
      </div>
      <div className="divide-y divide-[var(--border)] overflow-hidden rounded-xl border border-line">
        {rows.map(([k, v]) => (
          <button
            key={k}
            onClick={() =>
              navigator.clipboard
                .writeText(v)
                .then(() => toast(`Copied ${k}`))
                .catch(() => undefined)
            }
            className="group flex w-full items-center gap-3 px-3.5 py-2.5 text-left transition-colors hover:bg-hover"
          >
            <span className="w-9 text-[11px] font-semibold text-fg-3">{k}</span>
            <span className="code flex-1 text-[12.5px] text-fg">{v}</span>
            <Clipboard size={13} className="text-fg-4 opacity-0 transition-opacity group-hover:opacity-100" />
          </button>
        ))}
      </div>
    </div>
  );
}

type ImportState =
  | { s: "checking" }
  | { s: "idle" }
  | { s: "importing" }
  | { s: "done"; file: ImportedFile }
  | { s: "failed"; message: string };

/** "very-long-invoice-name-2026.pdf" -> "very-long-inv…2026.pdf": keeps the start and the extension visible. */
function middleEllipsis(name: string, max = 30): string {
  if (name.length <= max) return name;
  const dot = name.lastIndexOf(".");
  const tail = dot > 0 && name.length - dot <= 8 ? name.slice(dot - 4 > 0 ? dot - 4 : 0) : name.slice(-8);
  return `${name.slice(0, max - tail.length - 1)}…${tail}`;
}

function bytesLabel(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * Phone: the copied files of a clip stay on the computer. This holds which file is selected and, per file,
 * whether it was imported (fetched on an explicit tap, never automatically) and saved to Downloads.
 */
function useRemoteFiles(s: ClipSummary | null, toast: (m: string) => void) {
  const enabled = isAndroid && !!s && s.kind === "file";
  const id = s?.id;
  const n = s?.files.length ?? 0;
  const [sel, setSel] = useState(0);
  const [states, setStates] = useState<Record<number, ImportState>>({});
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setSel(0);
    setStates({});
    if (!enabled || !id) return;
    let alive = true;
    for (let i = 0; i < n; i++) {
      syncApi.importedFile(id, i).then(
        (f) => alive && setStates((m) => ({ ...m, [i]: f ? { s: "done", file: f } : { s: "idle" } })),
        () => alive && setStates((m) => ({ ...m, [i]: { s: "idle" } })),
      );
    }
    return () => {
      alive = false;
    };
  }, [enabled, id, n]);

  const stateOf = (i: number): ImportState => states[i] ?? { s: "checking" };
  const put = (i: number, st: ImportState) => setStates((m) => ({ ...m, [i]: st }));
  const fail = (e: unknown) => toast(errorMessage(e));
  /** Run one button action; others stay disabled meanwhile. */
  const run = (p: Promise<unknown>, ok?: string) => {
    setBusy(true);
    p.then(
      () => ok && toast(ok),
      fail,
    ).finally(() => setBusy(false));
  };

  return {
    enabled,
    sel,
    setSel,
    stateOf,
    busy,
    /** Fetch file i from the computer. Only ever called from a tap on Import. */
    importFile: (i: number) => {
      if (!id) return;
      put(i, { s: "importing" });
      syncApi.importFile(id, i).then(
        (file) => put(i, { s: "done", file }),
        (e) => put(i, { s: "failed", message: errorMessage(e) }),
      );
    },
    save: (i: number) =>
      id &&
      run(
        syncApi.saveImported(id, i).then((file) => {
          put(i, { s: "done", file });
          showToast({
            message: "Saved to Downloads › ClipTrail",
            action: { label: "Open", run: () => void syncApi.openImported(id, i).catch(fail) },
          });
        }),
      ),
    open: (i: number) => id && run(syncApi.openImported(id, i)),
    copyImage: async (i: number) => {
      if (!id || busy) return false;
      setBusy(true);
      try {
        await syncApi.copyFile(id, i);
        toast("Copied");
        return true;
      } catch (e) {
        fail(e);
        return false;
      } finally {
        setBusy(false);
      }
    },
    saveImage: (i: number) => id && run(syncApi.saveFile(id, i), "Saved to Pictures › ClipTrail"),
  };
}
type RemoteFilesApi = ReturnType<typeof useRemoteFiles>;

/** Phone: one preview, the list of copied files under it; tap a file to show it. Buttons are at the bottom. */
function RemoteFiles({ summary: s, remote }: { summary: ClipSummary; remote: RemoteFilesApi }) {
  const device = useOtherDevice(s.device_id)?.name ?? "your computer";
  const [attempt, setAttempt] = useState(0);
  const { sel } = remote;
  const image = mediaKind(s.files[sel] ?? "") === "image";
  return (
    <div className="space-y-3">
      {image && (
        <RemotePreview
          key={`${s.id}:${sel}:${attempt}`}
          id={s.id}
          index={sel}
          device={device}
          onRetry={() => setAttempt((n) => n + 1)}
        />
      )}
      <div className="overflow-hidden rounded-xl border border-line">
        {s.files.map((f, i) => {
          const { name, dir } = splitPath(f);
          const st = remote.stateOf(i);
          const selected = i === sel;
          const multi = s.files.length > 1;
          return (
            <button
              key={`${s.id}:${i}`}
              type="button"
              onClick={() => remote.setSel(i)}
              aria-label={`Show ${name}`}
              aria-current={multi && selected ? "true" : undefined}
              className={cx(
                "flex min-h-12 w-full items-center gap-3 px-3.5 py-2.5 text-left",
                i > 0 && "border-t border-line",
                multi && selected && "bg-accent-soft shadow-[inset_3px_0_0_var(--accent)]",
              )}
            >
              <span className="k-file k-tile grid h-8 w-8 shrink-0 place-items-center rounded-lg">
                <FileIcon size={15} />
              </span>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[13px] font-medium text-fg" title={name}>
                  {middleEllipsis(name)}
                </span>
                <span className="block truncate text-[11.5px] text-fg-3">
                  {st.s === "done" && mediaKind(f) !== "image"
                    ? `${st.file.saved ? "Saved" : "Imported"} · ${bytesLabel(st.file.size)}${st.file.saved ? " · Downloads › ClipTrail" : ""}`
                    : st.s === "importing"
                      ? `Getting it from ${device}…`
                      : st.s === "failed"
                        ? st.message
                        : dir}
                </span>
              </span>
              {st.s === "importing" && <Loader2 size={16} className="shrink-0 animate-spin text-fg-3" />}
              {multi && selected && st.s !== "importing" && (
                <Check size={16} strokeWidth={2.4} className="shrink-0 text-accent-text" aria-hidden />
              )}
            </button>
          );
        })}
      </div>
      <div className="text-[12px] leading-[1.45] text-fg-3">
        {`On ${device}. Import brings just the selected file to this phone; files you don't import never leave your computer.`}
      </div>
    </div>
  );
}

/** Phone: the bottom buttons, acting on the selected file. Import is the only thing that fetches it. */
function RemoteFileActions({ summary: s, remote }: { summary: ClipSummary; remote: RemoteFilesApi }) {
  const i = remote.sel;
  const path = s.files[i] ?? "";
  const image = mediaKind(path) === "image";
  const st = remote.stateOf(i);
  const done = st.s === "done";
  const saved = done && st.file.saved;
  const lock = remote.busy;
  const big = "h-12 w-full text-[13.5px]";
  const nm = middleEllipsis(splitPath(path).name, 24);
  const importing = st.s === "importing";

  const importBtn = (label: string) => (
    <Button
      variant="primary"
      icon={importing ? Loader2 : Download}
      className={cx(big, importing && "[&>svg]:animate-spin")}
      disabled={importing || st.s === "checking" || lock}
      aria-label={`${label} ${nm}`}
      onClick={() => remote.importFile(i)}
    >
      {importing ? "Importing…" : label}
    </Button>
  );

  return (
    <>
      {st.s === "failed" && <div className="text-[12px] leading-[1.4] text-fg-3">{st.message}</div>}
      {image ? (
        <>
          <Button
            variant="primary"
            icon={Copy}
            className={big}
            disabled={lock}
            aria-label={`Copy ${nm}`}
            onClick={() => remote.copyImage(i)}
          >
            Copy
          </Button>
          <Button
            icon={Download}
            className={big}
            disabled={lock}
            aria-label={`Save ${nm} to Pictures`}
            onClick={() => remote.saveImage(i)}
          >
            Save
          </Button>
        </>
      ) : (
        <>
          {done ? (
            <Button
              variant="primary"
              icon={ExternalLink}
              className={big}
              disabled={lock}
              aria-label={`Open ${nm}`}
              onClick={() => remote.open(i)}
            >
              Open
            </Button>
          ) : (
            importBtn(st.s === "failed" ? "Try again" : "Import")
          )}
          {!done && st.s !== "failed" && (
            <div className="text-center text-[11.5px] leading-[1.4] text-fg-3">
              Import {nm} to open or save it.
            </div>
          )}
          <Button
            icon={saved ? Check : Save}
            className={big}
            disabled={!done || saved || lock}
            aria-label={saved ? `${nm} is saved to Downloads` : `Save ${nm} to Downloads`}
            onClick={() => remote.save(i)}
          >
            {saved ? "Saved" : "Save"}
          </Button>
        </>
      )}
    </>
  );
}

function RemotePreview({
  id,
  index,
  device,
  onRetry,
}: {
  id: string;
  index: number;
  device: string;
  onRetry: () => void;
}) {
  const [path, setPath] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    syncApi.filePreview(id, index).then(
      (p) => alive && setPath(p),
      (e) => alive && setError(errorMessage(e)),
    );
    return () => {
      alive = false;
    };
  }, [id, index]);
  return (
    <div className="checker grid min-h-[150px] place-items-center overflow-hidden rounded-xl shadow-[0_0_0_1px_var(--border)]">
      {path ? (
        <img
          src={assetUrl(path)}
          alt=""
          draggable={false}
          className="block h-auto max-h-[42vh] w-full object-contain"
        />
      ) : error ? (
        <div className="px-5 py-6 text-center text-[12.5px] leading-[1.45] text-fg-3">
          {error}
          <div className="mt-2.5">
            <Button size="sm" onClick={onRetry}>
              Try again
            </Button>
          </div>
        </div>
      ) : (
        <div className="text-[12.5px] text-fg-3">Getting the preview from {device}…</div>
      )}
    </div>
  );
}

function FilesView({ files, reveal = true }: { files: string[]; reveal?: boolean }) {
  return (
    <div className="overflow-hidden rounded-xl border border-line">
      {files.map((f, i) => {
        const { name, dir } = splitPath(f);
        return (
          <div
            key={f + i}
            className={cx("group flex items-center gap-3 px-3.5 py-2.5", i > 0 && "border-t border-line")}
          >
            <span className="k-file k-tile grid h-8 w-8 shrink-0 place-items-center rounded-lg">
              <FileIcon size={15} />
            </span>
            <div className="min-w-0 flex-1">
              <div className="truncate text-[13px] font-medium text-fg">{name}</div>
              <div className="truncate text-[11.5px] text-fg-3">{dir}</div>
            </div>
            {reveal && (
              <IconButton
                icon={FolderOpen}
                label="Show in folder"
                className="opacity-0 group-hover:opacity-100"
                onClick={() => void api.revealPath(f).catch(() => undefined)}
              />
            )}
          </div>
        );
      })}
    </div>
  );
}

function SensitiveView({ clip, summary }: { clip: Clip | null; summary: ClipSummary }) {
  const [shown, setShown] = useState(false);
  return (
    <div className="space-y-3">
      <button
        onClick={() => setShown((v) => !v)}
        className="k-sensitive group relative w-full overflow-hidden rounded-xl border border-line bg-panel-2 px-4 py-5 text-left transition-colors hover:border-line-strong"
      >
        {shown && clip?.text ? (
          <div className="code text-[14px] break-all text-fg">{clip.text}</div>
        ) : (
          <div className="text-[20px] tracking-[0.25em] text-fg-3">••••••••••••</div>
        )}
        <div className="mt-3 flex items-center gap-1.5 text-[12px] text-fg-3">
          {shown ? <EyeOff size={13} /> : <Eye size={13} />}
          {shown ? "Click to hide" : "Click to reveal"}
        </div>
      </button>
      <div className="flex items-start gap-2.5 rounded-xl bg-hover px-3.5 py-3 text-[12px] leading-[1.5] text-fg-2">
        <Timer size={14} className="mt-0.5 shrink-0 text-fg-3" />
        <span>
          Detected as {subkindLabel("sensitive", summary.subkind)?.toLowerCase() ?? "sensitive"}. Masked and excluded from search.
          {sensitiveAction(summary) === "retained"
            ? " Saved before the expiry policy changed. Expires one hour after removal from both favorites and collections."
            : summary.expires_at && ` Unavailable in ${untilLabel(summary.expires_at)}. Cleanup runs in the background.`}
        </span>
      </div>
    </div>
  );
}

function ContactView({ value, sub }: { value: string; sub: string | null }) {
  const email = sub === "email" || value.includes("@");
  return (
    <div>
      <div className="k-contact rounded-xl border border-line bg-panel-2 px-4 py-4">
        <div className="text-[17px] font-semibold tracking-[-0.01em] break-all text-fg">{value}</div>
        <div className="mt-1 text-[12px] text-fg-3">{email ? "Email address" : "Phone number"}</div>
      </div>
    </div>
  );
}

/** Which collection the clip is in, if any. */
function CollectionRow({ id }: { id: string | null }) {
  const c = useCollections().find((x) => x.id === id);
  if (!c) return null;
  return (
    <Row label="Collection">
      <span className="inline-flex items-center gap-1.5">
        <CollectionIcon collection={c} size={13} />
        {c.name}
      </span>
    </Row>
  );
}

function FavoriteName({ clip }: { clip: ClipSummary }) {
  const name = favoriteName(clip);
  const [draft, setDraft] = useState(name ?? "");
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const cancel = () => {
    setEditing(false);
    setDraft(name ?? "");
    setError("");
  };
  const save = async (value: string | null) => {
    setSaving(true);
    try {
      await api.setAlias(clip.id, value);
      setEditing(false);
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };
  if (!editing) {
    return (
      <button className="mx-5 mt-3 block max-w-[85%] truncate text-left text-[13px] font-medium text-accent-text"
        onClick={() => setEditing(true)} aria-label={name ? `Rename favorite ${name}` : "Name this favorite"}>
        {name ? `${name} · Rename` : "Name this favorite"}
      </button>
    );
  }
  return (
    <form className="mx-5 mt-3 space-y-2 text-xs text-fg-2" onSubmit={(e) => {
      e.preventDefault();
      if (draft.trim() && !saving) void save(draft.trim());
    }}>
      <label>Favorite name on this device
        <input autoFocus className="mt-1 block h-9 w-full rounded-md border border-line bg-panel px-2 text-sm"
          value={draft} onChange={(e) => setDraft(e.target.value)} autoComplete="off" spellCheck={false}
          onKeyDown={(e) => { if (e.key === "Escape" && !e.nativeEvent.isComposing) cancel(); }} />
      </label>
      <p>Search by name in the picker. Unpinning or deleting removes this local name.</p>
      {error && <p role="alert" className="text-danger">{error}</p>}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" variant="primary" size="sm" disabled={saving || !draft.trim()}>Save</Button>
        <Button type="button" size="sm" disabled={saving} onClick={cancel}>
          Cancel
        </Button>
        {name && <Button variant="danger" type="button" size="sm" disabled={saving} onClick={() => void save(null)}>Remove name</Button>}
      </div>
    </form>
  );
}

function TextWorkbench({ source, summary, phones, toast }: {
  source: string; summary: ClipSummary; phones: { pair_id: string; name: string }[]; toast: (message: string) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState(source);
  const [saving, setSaving] = useState(false);
  const [selection, setSelection] = useState("");
  const [status, setStatus] = useState("");
  const [confirm, setConfirm] = useState<{ id: string; text: string } | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const phone = phones.find(p => p.pair_id === confirm?.id);
  const find = (forward: boolean) => {
    const el = field.current;
    if (!el || !query) return;
    // Textarea selection offsets count CRLF as a single newline.
    const text = el.value;
    let i = forward ? text.indexOf(query, el.selectionEnd) : el.selectionStart ? text.lastIndexOf(query, el.selectionStart - 1) : -1;
    if (i < 0) i = forward ? text.indexOf(query) : text.lastIndexOf(query);
    if (i < 0) { setStatus("No match"); return; }
    el.focus();
    el.setSelectionRange(i, i + query.length);
    setSelection(query);
    setStatus("Line " + text.slice(0, i).split("\n").length);
    setConfirm(null);
  };
  const failed = (e: unknown) => toast(errorMessage(e));
  const close = () => {
    setEditing(false);
    setDraft(source);
    setQuery("");
    setConfirm(null);
    setSelection("");
    setStatus("");
  };
  const save = async () => {
    setSaving(true);
    try {
      await api.saveDraft(summary.id, source, summary.last_seen_at, draft);
      close();
      toast("Saved a new clip on this device only");
    } catch (e) {
      failed(e);
    } finally {
      setSaving(false);
    }
  };
  if (!editing) return <div className="flex flex-wrap gap-2 px-5 pt-3">
    <Button size="sm" onClick={() => setEditing(true)}>Find or edit once</Button>
    {phones.map(p => <Button key={p.pair_id} size="sm" onClick={() => { setEditing(true); setConfirm({ id:p.pair_id, text:source }); }}>Send to {p.name}…</Button>)}
  </div>;
  return <fieldset disabled={saving} className="min-w-0 space-y-2 px-5 pt-3 text-xs">
    <div className="flex flex-wrap items-center gap-2">
      <input className="min-w-0 flex-1" aria-label="Find within item" placeholder="Find within item" value={query} onChange={e => setQuery(e.target.value)} />
      <Button size="sm" onClick={() => find(false)}>Previous</Button>
      <Button size="sm" onClick={() => find(true)}>Next</Button>
      <span role="status">{status}</span>
    </div>
    <textarea ref={field} dir="auto" className="h-40 w-full rounded border border-line p-2" aria-label="Temporary plain text" spellCheck={false} value={draft}
      onSelect={e => { const el = e.currentTarget; setSelection(el.value.slice(el.selectionStart, el.selectionEnd)); setConfirm(null); }}
      onChange={e => { setDraft(e.target.value); setConfirm(null); setSelection(""); setStatus(""); }} />
    <p>Copy once leaves history unchanged. Save as new keeps the entire edit on this device only.</p>
    <div className="flex flex-wrap gap-2">
      <Button size="sm" disabled={!draft} onClick={() => void api.copyDraft(summary.id, source, summary.last_seen_at, selection || draft).then(() => toast("Copied for pasting"), failed)}>
        {selection ? "Copy selection" : "Copy once"}
      </Button>
      {draft !== source && <Button size="sm" disabled={!draft.trim()} onClick={() => void save()}>
        {saving ? "Saving…" : "Save as new"}
      </Button>}
      {!confirm && draft === source && phones.map(p => <Button key={p.pair_id} size="sm" onClick={() => setConfirm({ id:p.pair_id, text:selection || source })}>
        Review {selection ? "selection" : "full text"} for {p.name}
      </Button>)}
      <Button size="sm" onClick={close}>Cancel</Button>
    </div>
    {confirm && phone && <>
      <pre dir="auto" className="max-h-40 overflow-auto whitespace-pre-wrap break-words">{confirm.text}</pre>
      <Button size="sm" onClick={() => {
        setConfirm(null);
        void syncApi.sendPhone(phone.pair_id, summary.id, source, summary.last_seen_at, confirm.text).then(() => toast("Queued for " + phone.name), failed);
      }}>Send exactly this to {phone.name}</Button>
    </>}
  </fieldset>;
}
