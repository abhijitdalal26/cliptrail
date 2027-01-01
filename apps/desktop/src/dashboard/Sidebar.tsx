import { useEffect, useRef, useState } from "react";
import {
  IconChevronDown as ChevronDown,
  IconClock as Clock,
  IconKeyboard as Keyboard,
  IconLayoutDashboard as LayoutDashboard,
  IconPlayerPause as Pause,
  IconPencil as Pencil,
  IconPlayerPlay as Play,
  IconPlus as Plus,
  IconSettings as Settings,
  IconStar as Star,
  IconTrash as Trash2,
} from "@tabler/icons-react";
import { appName } from "../lib/apps";
import { api } from "../lib/api";
import { useWindowVisible } from "../lib/windowVisibility";
import { cx } from "../lib/cx";
import { compact } from "../lib/format";
import { moveKind, useKindOrder } from "../lib/kindOrder";
import { KIND_META } from "../lib/kinds";
import type { CaptureState, Collection, Kind, Stats } from "../lib/types";
import { CLIP_DRAG_TYPE, moveCollection, reorderCollections, useCollections } from "../lib/collections";
import { CollectionIcon } from "../components/Collections";
import { platformIcon, useDeviceInfo } from "../lib/sync";
import { sameView, type View } from "../lib/view";
import { AppAvatar, IconButton } from "../components/ui";
import { SyncStatusPill } from "./SyncStatusPill";

interface Props {
  view: View;
  onView: (v: View) => void;
  stats: Stats | null;
  app: string | null;
  onApp: (a: string | null) => void;
  device: string | null;
  onDevice: (d: string | null) => void;
  capture: CaptureState;
  onToggleCapture: () => void;
  onSettings: () => void;
  onShortcuts: () => void;
  onNewCollection: () => void;
  onEditCollection: (c: Collection) => void;
  /** A clip was dropped on a collection. */
  onDropClip: (clipId: string, c: Collection) => void;
}

export function Sidebar(p: Props) {
  const [skipError, setSkipError] = useState(false);
  const [allApps, setAllApps] = useState(false);
  const byKind = new Map(p.stats?.by_kind ?? []);
  const appCounts = new Map(p.stats?.top_apps ?? []);
  const [allSources, setAllSources] = useState<string[] | null>(null);
  const visible = useWindowVisible();
  const topApps = [...appCounts.keys()];
  const apps = allApps ? allSources ?? topApps : topApps.slice(0, 6);
  // Stats already contains the ten most common apps. Avoid a second
  // full-history GROUP BY unless the user actually opens a longer list.
  useEffect(() => {
    if (!visible || !allApps || (p.stats?.top_apps.length ?? 0) < 10) {
      setAllSources(null);
      return;
    }
    let active = true;
    void api.sourceApps().then((list) => {
      if (active) setAllSources(list);
    }).catch(() => { if (active) setAllSources(null); });
    return () => { active = false; };
  }, [allApps, p.stats, visible]);
  const deviceInfo = useDeviceInfo();
  // Only worth a section once clips come from more than one device.
  const devices = (p.stats?.by_device ?? []).length > 1 ? (p.stats?.by_device ?? []) : [];
  const [kinds, saveKinds] = useKindOrder();
  // Drag to reorder: `drag.to` is where the dragged kind would land.
  const [drag, setDrag] = useState<{ kind: Kind; to: number } | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const dragged = useRef(false);
  const shown = drag ? moveKind(kinds, drag.kind, drag.to) : kinds;

  /** Index (in the list without the dragged row) the pointer is over. */
  const slotAt = (y: number, kind: Kind) => {
    const rows = Array.from(list.current?.children ?? []).filter((el) => (el as HTMLElement).dataset.kind !== kind);
    return rows.filter((el) => {
      const r = el.getBoundingClientRect();
      return r.top + r.height / 2 < y;
    }).length;
  };

  const startDrag = (e: React.PointerEvent, kind: Kind) => {
    if (e.button !== 0) return;
    const startY = e.clientY;
    let to: number | null = null;
    dragged.current = false;
    const move = (ev: PointerEvent) => {
      if (to == null && Math.abs(ev.clientY - startY) < 5) return;
      to = slotAt(ev.clientY, kind);
      dragged.current = true;
      setDrag({ kind, to });
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      setDrag(null);
      if (to != null) saveKinds(moveKind(kinds, kind, to));
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  /** Alt+↑ / Alt+↓ moves the focused category. */
  const keyMove = (e: React.KeyboardEvent, kind: Kind) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const i = kinds.indexOf(kind);
    saveKinds(moveKind(kinds, kind, e.key === "ArrowUp" ? i - 1 : i + 1));
  };

  return (
    <nav className="flex h-full min-h-0 w-full lg:w-[232px] shrink-0 flex-col">
      <div className="scroll-y no-scrollbar min-h-0 flex-1 px-2.5 pt-1 pb-3">
        <Item
          icon={<LayoutDashboard size={15} strokeWidth={1.9} />}
          label="Dashboard"
          count={p.stats?.total}
          active={sameView(p.view, { type: "dashboard" })}
          onClick={() => p.onView({ type: "dashboard" })}
        />
        <Item
          icon={<Star size={15} strokeWidth={1.9} />}
          label="Favorites"
          count={p.stats?.pinned}
          active={sameView(p.view, { type: "favorites" })}
          onClick={() => p.onView({ type: "favorites" })}
        />
        <Item
          icon={<Clock size={15} strokeWidth={1.9} />}
          label="Recent"
          active={sameView(p.view, { type: "recent" })}
          onClick={() => p.onView({ type: "recent" })}
        />
        <Item
          icon={<Trash2 size={15} strokeWidth={1.9} />}
          label="Trash"
          count={p.stats?.trashed}
          active={sameView(p.view, { type: "trash" })}
          onClick={() => p.onView({ type: "trash" })}
        />

        <CollectionsSection
          view={p.view}
          onView={p.onView}
          onNew={p.onNewCollection}
          onEdit={p.onEditCollection}
          onDropClip={p.onDropClip}
        />

        <SectionLabel>Categories</SectionLabel>
        <div ref={list}>
          {shown.map((k) => {
            const Icon = KIND_META[k].icon;
            const n = byKind.get(k) ?? 0;
            return (
              <Item
                key={k}
                kind={k}
                lifted={drag?.kind === k}
                title="Drag to reorder (or Alt+↑ / Alt+↓)"
                onPointerDown={(e) => startDrag(e, k)}
                onKeyDown={(e) => keyMove(e, k)}
                icon={
                  <span className={`k-${k} k-fg`}>
                    <Icon size={15} strokeWidth={1.9} />
                  </span>
                }
                label={KIND_META[k].plural}
                count={n}
                dim={n === 0}
                active={sameView(p.view, { type: "kind", kind: k })}
                onClick={() => {
                  // The click that ends a drag isn't a selection.
                  if (dragged.current) {
                    dragged.current = false;
                    return;
                  }
                  p.onView({ type: "kind", kind: k });
                }}
              />
            );
          })}
        </div>

        {devices.length > 0 && (
          <>
            <SectionLabel>Devices</SectionLabel>
            {devices.map(([id, n]) => {
              const d = deviceInfo(id);
              const Icon = platformIcon(d.platform);
              return (
                <Item
                  key={id}
                  icon={<Icon size={16} strokeWidth={1.9} />}
                  label={d.name}
                  count={n}
                  active={p.device === id}
                  onClick={() => p.onDevice(p.device === id ? null : id)}
                />
              );
            })}
          </>
        )}

        {topApps.length > 0 && (
          <>
            <SectionLabel>Apps</SectionLabel>
            {apps.map((a) => (
              <Item
                key={a}
                icon={<AppAvatar app={a} size={16} />}
                label={appName(a)}
                count={appCounts.get(a)}
                active={p.app === a}
                onClick={() => p.onApp(p.app === a ? null : a)}
              />
            ))}
            {topApps.length > 6 && (
              <button
                onClick={() => setAllApps((v) => !v)}
                className="flex h-7 w-full items-center gap-2 rounded-lg px-2.5 text-[12px] text-fg-3 hover:text-fg"
              >
                <ChevronDown size={13} className={cx("transition-transform duration-150", allApps && "rotate-180")} />
                {allApps ? "Show less" : "Show all apps"}
              </button>
            )}
          </>
        )}
      </div>

      <div className="px-2.5 pt-1">
        <button type="button" className="w-full rounded-md px-2 py-1 text-left text-xs hover:bg-surface-2"
          aria-pressed={!!p.capture.skip_next}
          title="Skip the next supported desktop capture. Live assistant access stays blocked until another copy."
          onClick={() => void api.skipNext(!p.capture.skip_next).then(() => setSkipError(false), () => setSkipError(true))}>
          {p.capture.skip_next ? "Skipping next copy · Cancel" : "Skip next copy"}
        </button>
        {skipError && <p role="alert" className="text-xs">Couldn’t change skip setting</p>}
        {p.capture.withheld && <p className="px-2 text-xs text-fg-3">Live reads blocked until next capture</p>}
        <SyncStatusPill onOpen={p.onSettings} />
      </div>
      <div className="flex items-center gap-1 px-2.5 pt-1 pb-3">
        <button
          onClick={p.onToggleCapture}
          title={p.capture.paused ? "Resume capture" : "Pause capture"}
          className={cx(
            "group flex h-8 flex-1 items-center gap-2 rounded-lg px-2.5 text-[12px] font-medium transition-colors",
            p.capture.paused
              ? "bg-[color-mix(in_oklab,#f59e0b_14%,transparent)] text-[#b45309] dark:text-[#fbbf24]"
              : "text-fg-2 hover:bg-hover",
          )}
        >
          {p.capture.paused ? (
            <>
              <Play size={13} strokeWidth={2.2} className="shrink-0" />
              <span className="truncate">Paused · Resume</span>
            </>
          ) : (
            <>
              <span className="relative grid h-3.5 w-3.5 shrink-0 place-items-center">
                {/* Static halo: an endless ping kept the GPU busy (~8% of a core) while idle. */}
                <span className="absolute h-3 w-3 rounded-full bg-success opacity-20" />
                <span className="h-[7px] w-[7px] rounded-full bg-success" />
              </span>
              <span className="flex-1 text-left">Capturing</span>
              <Pause
                size={13}
                strokeWidth={2.2}
                className="shrink-0 text-fg-3 opacity-0 transition-opacity group-hover:opacity-100"
              />
            </>
          )}
        </button>
        <IconButton icon={Keyboard} label="Keyboard shortcuts" shortcut="?" tooltipSide="top" onClick={p.onShortcuts} />
        <IconButton icon={Settings} label="Settings" shortcut="Ctrl+," tooltipSide="top" onClick={p.onSettings} />
      </div>
    </nav>
  );
}

function SectionLabel({ children, action }: { children: React.ReactNode; action?: React.ReactNode }) {
  return (
    <div className="mt-4 mb-1 flex h-5 items-center justify-between pr-1 pl-2.5">
      <span className="text-[11px] font-semibold tracking-[0.04em] text-fg-3 uppercase">{children}</span>
      {action}
    </div>
  );
}

/** The user's collections: click to open, drag to reorder, drop clips on them. */
function CollectionsSection({
  view,
  onView,
  onNew,
  onEdit,
  onDropClip,
}: {
  view: View;
  onView: (v: View) => void;
  onNew: () => void;
  onEdit: (c: Collection) => void;
  onDropClip: (clipId: string, c: Collection) => void;
}) {
  const collections = useCollections();
  const [drag, setDrag] = useState<{ id: string; to: number } | null>(null);
  const [dropOn, setDropOn] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const dragged = useRef(false);
  const shown = drag ? moveCollection(collections, drag.id, drag.to) : collections;

  const slotAt = (y: number, id: string) =>
    Array.from(list.current?.children ?? [])
      .filter((el) => (el as HTMLElement).dataset.collection !== id)
      .filter((el) => {
        const r = el.getBoundingClientRect();
        return r.top + r.height / 2 < y;
      }).length;

  const startDrag = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0) return;
    const startY = e.clientY;
    let to: number | null = null;
    dragged.current = false;
    const move = (ev: PointerEvent) => {
      if (to == null && Math.abs(ev.clientY - startY) < 5) return;
      to = slotAt(ev.clientY, id);
      dragged.current = true;
      setDrag({ id, to });
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      setDrag(null);
      if (to != null) void reorderCollections(moveCollection(collections, id, to));
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const keyMove = (e: React.KeyboardEvent, id: string) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    const i = collections.findIndex((c) => c.id === id);
    void reorderCollections(moveCollection(collections, id, e.key === "ArrowUp" ? i - 1 : i + 1));
  };

  return (
    <>
      <SectionLabel
        action={<IconButton icon={Plus} label="New collection" size={22} tooltipSide="top" onClick={onNew} />}
      >
        Collections
      </SectionLabel>
      {collections.length === 0 ? (
        <button
          onClick={onNew}
          className="flex h-[30px] w-full items-center gap-2.5 rounded-lg border border-dashed border-line-strong px-2.5 text-[12.5px] text-fg-3 transition-colors hover:border-accent hover:text-fg"
        >
          <Plus size={14} strokeWidth={2} className="shrink-0" />
          New collection
        </button>
      ) : (
        <div ref={list}>
          {shown.map((c) => {
            const active = sameView(view, { type: "collection", id: c.id });
            const lifted = drag?.id === c.id;
            return (
              <div
                key={c.id}
                data-collection={c.id}
                className="group/col relative"
                onDragOver={(e) => {
                  if (!e.dataTransfer.types.includes(CLIP_DRAG_TYPE)) return;
                  e.preventDefault();
                  e.dataTransfer.dropEffect = "move";
                  setDropOn(c.id);
                }}
                onDragLeave={() => setDropOn((d) => (d === c.id ? null : d))}
                onDrop={(e) => {
                  const id = e.dataTransfer.getData(CLIP_DRAG_TYPE);
                  setDropOn(null);
                  if (id) {
                    e.preventDefault();
                    onDropClip(id, c);
                  }
                }}
              >
                <button
                  onClick={() => {
                    if (dragged.current) {
                      dragged.current = false;
                      return;
                    }
                    onView({ type: "collection", id: c.id });
                  }}
                  onMouseDown={(e) => e.preventDefault()}
                  onPointerDown={(e) => startDrag(e, c.id)}
                  onKeyDown={(e) => keyMove(e, c.id)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    onEdit(c);
                  }}
                  aria-label={`${c.name}, ${c.count === 1 ? "1 clip" : `${c.count} clips`}`}
                  aria-current={active ? "page" : undefined}
                  title="Drag to reorder (or Alt+↑ / Alt+↓) · right-click to edit"
                  className={cx(
                    "flex h-[30px] w-full items-center gap-2.5 rounded-lg px-2.5 text-[13px] transition-colors duration-150",
                    active ? "bg-active font-medium text-fg" : "text-fg-2 hover:bg-hover hover:text-fg",
                    lifted && "relative z-10 bg-panel shadow-soft ring-1 ring-[var(--border-strong)] select-none",
                    dropOn === c.id && "bg-accent-soft text-fg ring-2 ring-accent",
                  )}
                >
                  <span className="grid w-4 shrink-0 place-items-center">
                    <CollectionIcon collection={c} />
                  </span>
                  <span className="flex-1 truncate text-left">{c.name}</span>
                  {c.count > 0 && (
                    <span
                      className={cx(
                        "text-[11.5px] tabular-nums group-hover/col:opacity-0",
                        active ? "text-fg-2" : "text-fg-3",
                      )}
                    >
                      {compact(c.count)}
                    </span>
                  )}
                </button>
                <button
                  aria-label={`Edit “${c.name}”`}
                  title="Edit"
                  onClick={() => onEdit(c)}
                  className="absolute top-1/2 right-1 grid h-6 w-6 -translate-y-1/2 place-items-center rounded-md text-fg-3 opacity-0 transition-opacity group-hover/col:opacity-100 hover:bg-hover hover:text-fg focus-visible:opacity-100"
                >
                  <Pencil size={12} strokeWidth={2} />
                </button>
              </div>
            );
          })}
        </div>
      )}
    </>
  );
}

function Item({
  icon,
  label,
  count,
  active,
  dim,
  onClick,
  kind,
  lifted,
  title,
  onPointerDown,
  onKeyDown,
}: {
  icon: React.ReactNode;
  label: string;
  count?: number;
  active: boolean;
  dim?: boolean;
  onClick: () => void;
  /** Reorderable category rows. */
  kind?: Kind;
  lifted?: boolean;
  title?: string;
  onPointerDown?: (e: React.PointerEvent) => void;
  onKeyDown?: (e: React.KeyboardEvent) => void;
}) {
  return (
    <button
      onClick={onClick}
      onMouseDown={(e) => e.preventDefault()}
      onPointerDown={onPointerDown}
      onKeyDown={onKeyDown}
      data-kind={kind}
      title={title}
      className={cx(
        "flex h-[30px] w-full items-center gap-2.5 rounded-lg px-2.5 text-[13px] transition-colors duration-150",
        active ? "bg-active font-medium text-fg" : "text-fg-2 hover:bg-hover hover:text-fg",
        dim && !active && !lifted && "opacity-55",
        lifted && "relative z-10 bg-panel shadow-soft ring-1 ring-[var(--border-strong)] select-none",
      )}
    >
      <span className="grid w-4 shrink-0 place-items-center">{icon}</span>
      <span className="flex-1 truncate text-left">{label}</span>
      {count != null && count > 0 && (
        <span className={cx("text-[11.5px] tabular-nums", active ? "text-fg-2" : "text-fg-3")}>{compact(count)}</span>
      )}
    </button>
  );
}
