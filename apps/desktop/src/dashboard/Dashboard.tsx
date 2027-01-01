import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { format, startOfDay } from "date-fns";
import {
  IconAlertTriangle as AlertTriangle,
  IconArrowLeft as ArrowLeft,
  IconFlame as Flame,
  IconFolderSymlink as FolderInput,
  IconKeyboard as Keyboard,
  IconLayoutSidebarRight as PanelRight,
  IconPencil as Pencil,
} from "@tabler/icons-react";
import { api, errorMessage, isTauri, listen, onClipsChanged, type LockView } from "../lib/api";
import { appName } from "../lib/apps";
import { dayKey, plural } from "../lib/format";
import { heatmapStart } from "../lib/heat";
import { isTypingTarget, useDebounced, useEvent, useTick } from "../lib/hooks";
import { KIND_META } from "../lib/kinds";
import { dismiss, toast } from "../lib/toast";
import type { CaptureState, ClipSummary, Collection, ListQuery, Stats } from "../lib/types";
import { collectionsLoaded, moveClip, useCollections } from "../lib/collections";
import { CollectionDialog, CollectionIcon } from "../components/Collections";
import { useClips } from "../lib/useClips";
import { useWindowVisible, windowVisibility } from "../lib/windowVisibility";
import { RECENT_DAYS, type View } from "../lib/view";
import { Button, Chip, Segmented } from "../components/ui";
import { Toasts } from "../components/Toasts";
import { Heatmap, HeatLegend } from "./Heatmap";
import { LockScreen } from "./LockScreen";
import { Preview } from "./Preview";
import { SettingsDialog } from "./SettingsDialog";
import { ShortcutsSheet } from "./ShortcutsSheet";
import { useQueuePublisher } from "../lib/queueEvents";
import { addToQueue, QUEUE_LIMIT } from "../lib/queue";
import { QueueDialog } from "./QueueDialog";
import { FilingDialog } from "./FilingDialog";
import { toggleFiling, type Selection } from "../lib/filing";
import { Sidebar } from "./Sidebar";
import { Timeline, type TimelineHandle } from "./Timeline";
import { UpdateNotices } from "./Updates";
import { Welcome } from "./Welcome";
import { TitleBar } from "./TitleBar";
import { useDeviceInfo } from "../lib/sync";
import { DateFilterButton, type DateFilter } from "../components/DateFilter";
import { dashboardKey, dateBounds, deletionNote } from "./navigation";

type Range = "any" | "today" | "7d" | "30d";
const DAY = 86_400_000;
const UNDO_MS = 5000;

export function Dashboard() {
  useTick(60_000); // keep relative times fresh
  const shown = useWindowVisible();
  const todayStart = startOfDay(Date.now()).getTime();

  const [view, setView] = useState<View>({ type: "dashboard" });
  const [app, setApp] = useState<string | null>(null);
  const [device, setDevice] = useState<string | null>(null);
  const deviceInfo = useDeviceInfo();
  const [search, setSearch] = useState("");
  const debounced = useDebounced(search.trim(), 160);
  const [range, setRange] = useState<Range>("any");
  const [jump, setJump] = useState<DateFilter | null>(null);
  const [compactPane, setCompactPane] = useState<"menu" | "list" | "preview">("list");
  const [activeOption, setActiveOption] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [modal, setModal] = useState<"settings" | "shortcuts" | null>(null);
  /** New (null) or edit (a collection) dialog; undefined = closed. */
  const [collectionDialog, setCollectionDialog] = useState<Collection | null | undefined>(undefined);
  const collections = useCollections();
  const collection = view.type === "collection" ? (collections.find((c) => c.id === view.id) ?? null) : null;

  const [stats, setStats] = useState<Stats | null>(null);
  const [dayCounts, setDayCounts] = useState<Map<string, number> | null>(null);
  const [capture, setCapture] = useState<CaptureState>({ paused: false, until: null });
  const [pickerKey, setPickerKey] = useState("Ctrl+Shift+Space");
  const [backendError, setBackendError] = useState<string | null>(null);
  const [hotkeyError, setHotkeyError] = useState<string | null>(null);
  const [lock, setLock] = useState<LockView | null>(null);

  const [queue, setQueue] = useState<string[]>([]);
  const [reviewQueue, setReviewQueue] = useState(false);
  const [filing, setFiling] = useState<Selection[] | null>(null);
  const [review, setReview] = useState<Selection[] | null>(null);
  const toggleFilingItem = useEvent((clip: ClipSummary) => {
    if (!filing) return;
    const next = toggleFiling(filing, clip);
    if (next === filing) toast(`Select up to ${QUEUE_LIMIT} clips`);
    else setFiling(next);
  });
  useQueuePublisher(queue, setQueue);
  useEffect(() => {
    if (lock?.state === "locked") {
      setQueue([]);
      setReviewQueue(false);
      setFiling(null);
      setReview(null);
    }
  }, [lock]);
  const toggleQueue = useEvent((clip: ClipSummary) => {
    if (queue.includes(clip.id)) {
      setQueue((ids) => ids.filter((id) => id !== clip.id));
    } else if (queue.length >= QUEUE_LIMIT) {
      toast(`A paste queue holds up to ${QUEUE_LIMIT} clips`);
    } else {
      setQueue((ids) => addToQueue(ids, clip));
    }
  });

  const searchRef = useRef<HTMLInputElement>(null);
  const timeline = useRef<TimelineHandle>(null);

  // ---------- query ----------
  const query = useMemo<ListQuery>(() => {
    const now = Date.now();
    const from =
      range === "today" ? todayStart : range === "7d" ? now - 7 * DAY : range === "30d" ? now - 30 * DAY : null;
    const recentFrom = view.type === "recent" ? now - RECENT_DAYS * DAY : null;
    return {
      kind: view.type === "kind" ? view.kind : null,
      pinned_only: view.type === "favorites",
      collection_id: view.type === "collection" ? view.id : null,
      source_app: app,
      device_id: device,
      search: debounced || null,
      from: from ?? recentFrom,
      ...(jump && dateBounds(jump.start, jump.end)),
    };
  }, [view, app, device, debounced, range, jump, todayStart]);

  const inTrash = view.type === "trash";
  const clips = useClips(query, 80, inTrash, shown);

  // A new filter starts at the newest matching clip.
  useEffect(() => setSelectedId(null), [query]);

  // The open collection was deleted (here or on another device).
  useEffect(() => {
    if (view.type === "collection" && collectionsLoaded() && !collections.some((c) => c.id === view.id)) {
      setView({ type: "dashboard" });
    }
  }, [view, collections]);

  const lastDeleted = useRef<{ id: string; toast: number; until: number } | null>(null);
  const deleting = useRef(new Set<string>());
  const visible = clips.items;
  const selected = visible.find((c) => c.id === selectedId) ?? visible[0] ?? null;

  // ---------- meta (sidebar counts, heatmap) ----------
  const metadataRequest = useRef(0);
  const invalidateMetadata = useCallback(() => { metadataRequest.current++; }, []);
  const refreshMeta = useCallback(() => {
    if (!windowVisibility.snapshot()) return;
    const request = ++metadataRequest.current;
    void api.stats().then((next) => {
      if (request === metadataRequest.current) setStats(next);
    }).catch(() => undefined);
    const from = heatmapStart().getTime();
    void api
      .dayCounts(from, Date.now() + DAY)
      .then((d) => {
        if (request === metadataRequest.current) setDayCounts(new Map(d.map((x) => [x.day, x.count])));
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    if (shown) refreshMeta();
    return invalidateMetadata;
  }, [refreshMeta, shown, todayStart, invalidateMetadata]);

  useEffect(() => {
    void api.captureState().then(setCapture).catch(() => undefined);
    void api
      .getSettings()
      .then((v) => {
        setPickerKey(v.settings.picker_shortcut);
        setHotkeyError(v.hotkey_error ?? null);
      })
      .catch(() => undefined);
    void api.backendStatus().then(setBackendError).catch(() => undefined);
    void api.lockStatus().then(setLock).catch(() => undefined);
    if (isTauri) {
      void api
        .windowEffects()
        .then((on) => document.documentElement.classList.toggle("vibrant", on))
        .catch(() => undefined);
    }
  }, []);

  const refreshAll = useEvent(() => {
    if (!windowVisibility.snapshot()) return;
    void clips.refresh();
    refreshMeta();
  });

  useEffect(() => {
    let t: ReturnType<typeof setTimeout> | undefined;
    const un = onClipsChanged(() => {
      if (!windowVisibility.snapshot()) return;
      clearTimeout(t);
      t = setTimeout(refreshAll, 120);
    });
    const unVisibility = windowVisibility.subscribe(() => clearTimeout(t));
    const a = listen("capture-changed", (c: CaptureState) => setCapture(c));
    const budget = listen("image-budget",()=>toast({message:"Image capture paused. Review Storage in Settings.",tone:"error"}));
    const b = listen("open-settings", () => setModal("settings"));
    const c = listen("settings-changed", () => {
      void api
        .getSettings()
        .then((v) => {
          setPickerKey(v.settings.picker_shortcut);
          setHotkeyError(v.hotkey_error ?? null);
        })
        .catch(() => undefined);
      void api.lockStatus().then(setLock).catch(() => undefined);
    });
    const d = listen("backend-changed", () => {
      void api.backendStatus().then(setBackendError).catch(() => undefined);
    });
    return () => {
      clearTimeout(t);
      un();
      unVisibility();
      budget();
      a();
      b();
      c();
      d();
    };
  }, [refreshAll]);

  // ---------- actions ----------
  const copy = useEvent(async (id: string, plain: boolean) => {
    try {
      await api.copyClip(id, plain);
      toast(plain ? "Copied as plain text" : "Copied to clipboard");
      return true;
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
      return false;
    }
  });

  const togglePin = useEvent((c: ClipSummary) => {
    if (c.masked && !c.pinned) return;
    const pinned = !c.pinned;
    clips.patch(c.id, { pinned });
    api
      .setPinned(c.id, pinned)
      .then(() => {
        toast(pinned ? "Added to favorites" : "Removed from favorites");
      })
      .catch((e) => {
        clips.patch(c.id, { pinned: !pinned });
        toast({ message: errorMessage(e), tone: "error" });
      });
  });

  const undoDelete = useEvent(async (id: string) => {
    if (lastDeleted.current?.id === id) {
      dismiss(lastDeleted.current.toast);
      lastDeleted.current = null;
    }
    try {
      if (await api.restoreClip(id)) {
        setSelectedId(id);
        toast("Restored");
      } else toast("This clip is no longer in Trash");
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
    }
  });

  // Commit before reporting success. Undo is a durable restore, so quitting
  // while the toast is visible can no longer silently cancel the deletion.
  const remove = useEvent(async (c: ClipSummary) => {
    if (deleting.current.has(c.id)) return;
    deleting.current.add(c.id);
    selectNeighbour(c);
    try {
      const note = deletionNote(await api.deleteClip(c.id));
      if (note.undo) {
        const tid = toast({ message: note.message, action: { label: "Undo", run: () => void undoDelete(c.id) }, duration: UNDO_MS });
        lastDeleted.current = { id: c.id, toast: tid, until: Date.now() + UNDO_MS };
      } else {
        toast(note.message);
      }
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
    } finally {
      deleting.current.delete(c.id);
    }
  });

  // ---------- trash ----------
  const selectNeighbour = (c: ClipSummary) => {
    const idx = visible.findIndex((x) => x.id === c.id);
    setSelectedId((visible[idx + 1] ?? visible[idx - 1] ?? null)?.id ?? null);
  };

  const restore = useEvent((c: ClipSummary) => {
    selectNeighbour(c);
    api
      .restoreClip(c.id)
      .then((restored) => {
        toast(restored ? "Restored" : "This clip is no longer in Trash");
      })
      .catch((e) => toast({ message: errorMessage(e), tone: "error" }));
  });

  const purge = useEvent((c: ClipSummary) => {
    selectNeighbour(c);
    api
      .purgeClip(c.id)
      .then(() => {
        toast("Deleted forever");
      })
      .catch((e) => toast({ message: errorMessage(e), tone: "error" }));
  });

  const [confirmEmpty, setConfirmEmpty] = useState(false);
  const emptyTrash = useEvent(() => {
    setConfirmEmpty(false);
    api
      .emptyTrash()
      .then((n) => {
        toast(n === 1 ? "Deleted 1 clip forever" : `Deleted ${n} clips forever`);
      })
      .catch((e) => toast({ message: errorMessage(e), tone: "error" }));
  });
  useEffect(() => setConfirmEmpty(false), [view]);

  const select = useCallback((id: string) => setSelectedId(id), []);
  const copyById = useCallback((id: string) => copy(id, false), [copy]);

  const move = (delta: number) => {
    if (!visible.length) return;
    const i = selected ? visible.findIndex((c) => c.id === selected.id) : -1;
    const n = visible[Math.max(0, Math.min(visible.length - 1, i + delta))];
    setSelectedId(n.id);
    timeline.current?.scrollToId(n.id);
    if (i + delta >= visible.length - 3) void clips.loadMore();
  };

  const filtered =
    !["dashboard", "trash"].includes(view.type) || !!app || !!device || !!debounced || range !== "any" || !!jump;
  const clearFilters = () => {
    setView({ type: "dashboard" });
    setApp(null);
    setDevice(null);
    setRange("any");
    setJump(null);
    setSearch("");
  };

  /** A clip dragged onto a collection in the sidebar. */
  const dropClip = useEvent((clipId: string, c: Collection) => {
    const clip = visible.find((x) => x.id === clipId);
    if (clip && !clip.masked) moveClip(clip, c, collections);
  });

  // ---------- keyboard ----------
  const onKey = useEvent((e: KeyboardEvent) => {
    if (compactPane !== "list" && window.matchMedia("(max-width: 1023px)").matches) {
      if (e.key === "Escape" && !e.defaultPrevented && !e.isComposing && !document.querySelector('[aria-modal="true"]')) {
        setCompactPane("list");
        searchRef.current?.focus();
      }
      return;
    }
    const typing = isTypingTarget(e.target);
    const inSearch = e.target === searchRef.current;
    const control = typing || (e.target instanceof Element && !!e.target.closest(
      "button, input, select, textarea, a, [role=menu], [role=switch], [role=slider], [role=dialog]",
    ));
    const dialog = !!modal || collectionDialog !== undefined || !!document.querySelector('[aria-modal="true"]');
    if (!dashboardKey(e, dialog, inSearch, control)) return;
    const settled = !clips.loading && !clips.error && debounced === search.trim();
    const mod = e.ctrlKey || e.metaKey;

    if ((e.key === "/" && !typing) || (mod && e.key.toLowerCase() === "f")) {
      e.preventDefault();
      searchRef.current?.focus();
      searchRef.current?.select();
    } else if (e.key === "?" && !typing) {
      e.preventDefault();
      setModal("shortcuts");
    } else if (mod && e.key === ",") {
      e.preventDefault();
      setModal("settings");
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && (!typing || inSearch)) {
      e.preventDefault();
      move(e.key === "ArrowDown" ? 1 : -1);
    } else if (e.key === "Enter" && (!typing || inSearch) && selected && !inTrash && settled) {
      e.preventDefault();
      copy(selected.id, e.shiftKey);
    } else if (mod && e.key.toLowerCase() === "p" && !inTrash) {
      e.preventDefault();
      if (selected && settled) togglePin(selected);
    } else if (e.key === "Delete" && !typing && selected && !inTrash && settled) {
      e.preventDefault();
      remove(selected);
    } else if (mod && e.key.toLowerCase() === "z" && !typing && lastDeleted.current && Date.now() < lastDeleted.current.until) {
      e.preventDefault();
      void undoDelete(lastDeleted.current.id);
    } else if (e.key === "Escape") {
      if (search) setSearch("");
      else if (filtered) clearFilters();
      else (document.activeElement as HTMLElement | null)?.blur();
    }
  });

  useEffect(() => {
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onKey]);

  // ---------- derived ----------
  const TITLES: Record<Exclude<View["type"], "kind" | "collection">, string> = {
    dashboard: "Dashboard",
    favorites: "Favorites",
    recent: "Recent",
    trash: "Trash",
  };
  const SUBTITLES: Partial<Record<View["type"], string>> = {
    dashboard: "Everything you've copied",
    recent: `Copied in the last ${RECENT_DAYS} days`,
    favorites: "Starred clips are kept until you remove them",
    trash: "Deleted clips are removed for good after 30 days",
    collection: "Clips here are kept until you remove them",
  };
  const title =
    view.type === "kind"
      ? KIND_META[view.kind].plural
      : view.type === "collection"
        ? (collection?.name ?? "Collection")
        : TITLES[view.type];
  const subtitle = SUBTITLES[view.type];
  const byKind = new Map(stats?.by_kind ?? []);
  const titleCount =
    view.type === "dashboard"
      ? stats?.total
      : view.type === "favorites"
        ? stats?.pinned
        : view.type === "trash"
          ? stats?.trashed
          : view.type === "kind"
            ? byKind.get(view.kind)
            : view.type === "collection"
              ? collection?.count
              : undefined;
  const showRange =
    view.type === "dashboard" || view.type === "kind" || view.type === "favorites" || view.type === "collection";

  const heat = useMemo(() => {
    if (!dayCounts) return null;
    let total = 0;
    let best: [string, number] | null = null;
    dayCounts.forEach((n, k) => {
      total += n;
      if (!best || n > best[1]) best = [k, n];
    });
    return { total, best: best as [string, number] | null, today: dayCounts.get(dayKey(Date.now())) ?? 0 };
  }, [dayCounts]);

  const pickDay = (ms: number) => {
    setJump({ start: "", end: dayKey(ms) });
    setRange("any");
    timeline.current?.scrollToTop();
  };

  const top = (
    <div className="px-1 pt-3">
      <div className="flex flex-wrap items-stretch gap-6 rounded-xl border border-line bg-panel-2 px-4 py-3.5">
        <Heatmap counts={dayCounts ?? new Map()} selected={jump?.end ?? null} onPick={pickDay} />
        <div className="flex min-w-[130px] flex-1 flex-col justify-between gap-3 border-l border-line pl-5">
          <div className="grid grid-cols-[repeat(auto-fit,minmax(104px,1fr))] gap-x-4 gap-y-3">
            <Stat label="Today" value={heat ? plural(heat.today, "clip") : "—"} />
            <Stat label="Last 16 weeks" value={heat ? plural(heat.total, "clip") : "—"} />
            {heat?.best && (
              <Stat
                label="Busiest day"
                icon={<Flame size={12} className="text-[#f97316]" />}
                value={`${format(new Date(heat.best[0] + "T00:00"), "MMM d")} · ${heat.best[1]}`}
              />
            )}
          </div>
          <HeatLegend />
        </div>
      </div>
    </div>
  );

  if (lock?.state === "locked") {
    return (
      <LockScreen
        onUnlocked={() => {
          setLock({ ...lock, state: "unlocked" });
          refreshAll();
        }}
      />
    );
  }

  return (
    <div className="flex h-full flex-col">
      <TitleBar
        ref={searchRef}
        search={search}
        option={activeOption === selected?.id && compactPane === "list" && !clips.loading && debounced === search.trim() ? activeOption : null}
        onMenu={() => setCompactPane(compactPane === "menu" ? "list" : "menu")}
        onSearch={(text) => { setCompactPane("list"); setSearch(text); }}
        onSearchKey={(e) => {
          if (e.key === "Escape" && search && !e.nativeEvent.isComposing) {
            e.stopPropagation();
            setSearch("");
          }
        }}
      />
      <div className="flex min-h-0 flex-1">
        <div className={compactPane === "menu" ? "shrink-0 max-lg:w-full" : "hidden shrink-0 lg:block"}>
        <Sidebar
          view={view}
          onView={(v) => {
            if (v.type === "recent" || v.type === "trash") {
              setRange("any");
              setJump(null);
            }
            setView(v);
            setCompactPane("list");
            timeline.current?.scrollToTop();
          }}
          stats={stats}
          app={app}
          onApp={(value) => { setApp(value); setCompactPane("list"); }}
          device={device}
          onDevice={(value) => { setDevice(value); setCompactPane("list"); }}
          capture={capture}
          onToggleCapture={() => void (capture.paused ? api.resumeCapture() : api.pauseCapture(null))}
          onSettings={() => setModal("settings")}
          onShortcuts={() => setModal("shortcuts")}
          onNewCollection={() => setCollectionDialog(null)}
          onEditCollection={(c) => setCollectionDialog(c)}
          onDropClip={dropClip}
        />

        </div>
        <main className={`min-w-0 flex-1 overflow-hidden rounded-tl-[14px] border-t border-l border-line bg-panel shadow-card ${compactPane === "menu" ? "hidden lg:flex" : "flex"}`}>
          {/* Timeline column */}
          <section className={`min-w-0 flex-1 flex-col ${compactPane === "preview" ? "hidden lg:flex" : "flex"}`}>
            <div className="flex flex-wrap items-center gap-2 px-4 pt-3 pb-2">
              <div className="min-w-28 flex-1">
                <div className="flex items-baseline gap-2">
                  {collection && (
                    <span className="grid h-5 w-5 shrink-0 place-items-center self-center">
                      <CollectionIcon collection={collection} size={17} />
                    </span>
                  )}
                  <h1 className="truncate text-[17px] font-semibold tracking-[-0.02em] text-fg">{title}</h1>
                  {titleCount != null && (
                    <span className="text-[12.5px] text-fg-3 tabular-nums">{titleCount.toLocaleString()}</span>
                  )}
                </div>
                {subtitle && <div className="truncate text-[12px] text-fg-3">{subtitle}</div>}
              </div>
              {collection && (
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setCollectionDialog(collection)}>
                  Edit
                </Button>
              )}
              {inTrash &&
                visible.length > 0 &&
                (confirmEmpty ? (
                  <div className="anim-fade flex items-center gap-1.5">
                    <span className="text-[12px] text-fg-2">Delete all forever?</span>
                    <Button size="sm" variant="danger" onClick={emptyTrash}>
                      Empty trash
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setConfirmEmpty(false)}>
                      Cancel
                    </Button>
                  </div>
                ) : (
                  <Button size="sm" variant="ghost" onClick={() => setConfirmEmpty(true)}>
                    Empty trash
                  </Button>
                ))}
              {filing ? <>
                <Button size="sm" disabled={!filing.length} onClick={() => setReview(filing)}>Review · {filing.length}</Button>
                <Button size="sm" variant="ghost" onClick={() => setFiling(null)}>Cancel selection</Button>
              </> : !inTrash && collections.length > 0 && (
                <Button size="sm" variant="ghost" icon={FolderInput} onClick={() => setFiling([])}>Select to file</Button>
              )}
              {!filing && queue.length > 0 && (
                <Button size="sm" onClick={() => setReviewQueue(true)}>Paste queue · {queue.length}</Button>
              )}
              <Button size="sm" icon={PanelRight} className="lg:hidden" disabled={!selected}
                onClick={() => setCompactPane("preview")}>Preview</Button>
              {showRange && (
                <DateFilterButton value={jump} onChange={(next) => {
                  setJump(next);
                  setRange("any");
                  timeline.current?.scrollToTop();
                }} />
              )}
              {showRange && !jump && (
              <Segmented<Range>
                size="sm"
                value={range}
                onChange={(r) => {
                  setRange(r);
                  setJump(null);
                }}
                options={[
                  { value: "any", label: "All time" },
                  { value: "today", label: "Today" },
                  { value: "7d", label: "7 days" },
                  { value: "30d", label: "30 days" },
                ]}
              />
              )}
            </div>
            {!inTrash && isTauri && <SavedSearches stats={stats} search={search} onOpen={expr => { clearFilters(); setSearch(expr); }} />}
            {(app || device || debounced) && (
              <div className="anim-drop flex flex-wrap items-center gap-1.5 px-6 pb-2">
                {debounced && <Chip active onRemove={() => setSearch("")}>“{debounced}”</Chip>}
                {app && (
                  <Chip active onRemove={() => setApp(null)}>
                    {appName(app)}
                  </Chip>
                )}
                {device && (
                  <Chip active onRemove={() => setDevice(null)}>
                    {deviceInfo(device).name}
                  </Chip>
                )}
                <button onClick={clearFilters} className="ml-1 text-[12px] font-medium text-fg-3 hover:text-fg">
                  Clear all
                </button>
              </div>
            )}
            {backendError && (
              <div className="mx-6 mb-2 flex items-start gap-2.5 rounded-xl border border-[color-mix(in_oklab,var(--danger)_30%,transparent)] bg-[color-mix(in_oklab,var(--danger)_7%,transparent)] px-3.5 py-2.5 text-[12.5px] text-fg-2">
                <AlertTriangle size={15} className="mt-0.5 shrink-0 text-danger" />
                <span>
                  {backendError === "Clipboard watcher stopped" ? <>
                    Capture stopped. Your saved clips are still available.{" "}
                    <button className="underline" onClick={() => void api.retryWatcher().catch((e) => toast({ message: errorMessage(e), tone: "error" }))}>Retry capture</button>
                  </> : <><span className="font-medium text-fg">The clip store couldn't be opened.</span> {backendError}</>}
                </span>
              </div>
            )}
            {hotkeyError && !backendError && (
              <div className="anim-drop mx-6 mb-2 flex items-center gap-2.5 rounded-xl border border-[color-mix(in_oklab,#f59e0b_35%,transparent)] bg-[color-mix(in_oklab,#f59e0b_8%,transparent)] px-3.5 py-2.5 text-[12.5px] text-fg-2">
                <Keyboard size={15} className="shrink-0 text-[#b45309] dark:text-[#fbbf24]" />
                <span className="min-w-0 flex-1">
                  <span className="font-medium text-fg">A keyboard shortcut isn't working.</span> {hotkeyError}. Pick
                  another combination in Settings.
                </span>
                <Button size="sm" onClick={() => setModal("settings")}>
                  Change shortcut
                </Button>
              </div>
            )}
            {clips.error && !backendError && (
              <div role="alert" className="mx-6 mb-2 flex items-center justify-between gap-3 text-sm text-danger">
                {clips.error}
                <Button size="sm" onClick={() => void clips.refresh()}>Retry</Button>
              </div>
            )}
            <UpdateNotices />
            <div className="min-h-0 flex-1 px-3">
              <Timeline
                ref={timeline}
                onActiveOption={setActiveOption}
                filing={!!filing}
                queue={filing ? filing.map(item => item.id) : queue}
                onToggleQueue={filing ? toggleFilingItem : toggleQueue}
                items={visible}
                loading={!shown || clips.loading || !!clips.error}
                hasMore={clips.hasMore}
                filtered={filtered}
                shortcut={pickerKey}
                selectedId={selected?.id ?? null}
                dayCounts={filtered || inTrash ? null : dayCounts}
                top={view.type === "dashboard" && !debounced ? top : null}
                trash={inTrash}
                emptyState={
                  collection && !debounced && !app && !device && range === "any" && !jump ? (
                    <CollectionEmpty name={collection.name} />
                  ) : undefined
                }
                onLoadMore={clips.loadMore}
                onSelect={select}
                onCopy={copyById}
                onTogglePin={togglePin}
              />
            </div>
          </section>

          {/* Preview column */}
          <aside className={`w-full shrink-0 flex-col border-l border-line bg-panel lg:w-[340px] xl:w-[400px] 2xl:w-[440px] ${compactPane === "preview" ? "flex" : "hidden lg:flex"}`}>
            <Button variant="ghost" icon={ArrowLeft} className="m-1 shrink-0 self-start lg:hidden"
              onClick={() => setCompactPane("list")}>Back to results</Button>
            <div className="min-h-0 flex-1">
            <Preview
              summary={selected}
              trash={inTrash}
              onCopy={copy}
              onTogglePin={togglePin}
              onDelete={remove}
              onRestore={restore}
              onPurge={purge}
              toast={(m) => toast(m)}
            />
            </div>
          </aside>
        </main>
      </div>

      <Welcome />
      {reviewQueue && queue.length > 0 && (
        <QueueDialog ids={queue} onChange={setQueue} shortcut={pickerKey} onClose={() => setReviewQueue(false)}
          onFile={() => { setReviewQueue(false); setReview(queue.map(id => ({ id }))); }} />
      )}
      {review && (
        <FilingDialog selection={review} onClose={filed => {
          setReview(null);
          if (filing) {
            const remaining = filing.filter(item => !filed.includes(item.id));
            setFiling(remaining.length ? remaining : null);
          }
        }} />
      )}
      {modal === "settings" && <SettingsDialog onClose={() => setModal(null)} />}
      {modal === "shortcuts" && <ShortcutsSheet onClose={() => setModal(null)} />}
      {collectionDialog !== undefined && (
        <CollectionDialog
          collection={collectionDialog ?? undefined}
          onClose={() => setCollectionDialog(undefined)}
          onSaved={(c) => {
            if (!collectionDialog) setView({ type: "collection", id: c.id });
          }}
          onDeleted={(c) => {
            if (view.type === "collection" && view.id === c.id) setView({ type: "dashboard" });
          }}
        />
      )}
      <Toasts />
    </div>
  );
}

function CollectionEmpty({ name }: { name: string }) {
  return (
    <div className="anim-fade flex flex-col items-center px-8 pt-16 pb-10 text-center">
      <div className="mb-3 grid h-12 w-12 place-items-center rounded-2xl bg-hover text-fg-3">
        <FolderInput size={22} strokeWidth={1.8} />
      </div>
      <div className="text-[14px] font-semibold text-fg">Nothing in “{name}” yet</div>
      <div className="mt-1 max-w-[320px] text-[12.5px] leading-[1.55] text-fg-3">
        Open any clip and use <span className="font-medium text-fg-2">Save to collection</span>, or drag clips onto
        “{name}” in the sidebar. Clips saved here are never cleaned up.
      </div>
    </div>
  );
}

function Stat({ label, value, icon }: { label: string; value: string; icon?: React.ReactNode }) {
  return (
    <div>
      <div className="text-[11px] font-medium text-fg-3">{label}</div>
      <div className="flex items-center gap-1.5 text-[13px] font-semibold text-fg tabular-nums">
        {icon}
        {value}
      </div>
    </div>
  );
}

function SavedSearches({stats,search, onOpen}: {stats:Stats|null;search:string; onOpen:(expression:string)=>void}) {
  const [saved,setSaved] = useState<[string,string][]>([]);
  const [name,setName] = useState("");
  const [open,setOpen] = useState(false);
  const fail = (e: unknown) => toast({ message:errorMessage(e),tone:"error" });
  useEffect(() => {
    if (open) void api.savedSearches().then(setSaved,fail);
  }, [open]);
  return <div className="px-6 pb-2 text-xs text-fg-2">
    <button aria-expanded={open} className="hover:text-fg" onClick={() => setOpen(!open)}>{open ? "Hide searches" : "Saved searches and syntax"}</button>
    {open && <div className="mt-2 max-h-40 space-y-2 overflow-y-auto">
      <p>Suggested local views · Preview before saving. No records are changed.</p>
      <div className="flex flex-wrap gap-2">
        {stats?.by_kind.filter(([k,count])=>k !== "sensitive" && count > 0).slice(0,3).map(([kind,count])=>
          <Button size="sm" key={kind} onClick={()=>{setName(KIND_META[kind].label);onOpen("? kind:"+kind);}}>{KIND_META[kind].label} · {count}</Button>)}
        {stats?.top_apps.filter(([app])=>!app.includes('"') && app.trim()).slice(0,2).map(([app])=>
          <Button size="sm" key={app} onClick={()=>{setName(appName(app));onOpen('? source:"'+app+'"');}}>{appName(app)}</Button>)}
      </div>
      <Button size="sm" onClick={() => {onOpen("? expires:scheduled"); setOpen(false);}}>Review scheduled deletions</Button>
      <p>Combine local labels with <code>? label:work label:"field notes"</code>.</p>
      <p>Search is literal. Try <code>? notes "weekly report" ext:pdf -draft</code> for filters or <code>= ? notes</code> for exact text. Only the search box is saved locally.</p>
      <div className="flex items-center gap-2">
        <input className="min-w-0 border-b border-line" placeholder="Search name" aria-label="Search name" value={name} onChange={e => setName(e.target.value)} />
        <Button size="sm" disabled={!search.trim() || !name.trim()} onClick={() => void api.savedSearches(name,search).then(rows => {setSaved(rows); setName("");},fail)}>Save search</Button>
      </div>
      {saved.map(([label,expr]) => <div key={label} className="flex items-center gap-2">
        <button className="min-w-0 flex-1 truncate text-left" title={expr} onClick={() => {onOpen(expr); setOpen(false);}}>{label} · {expr}</button>
        <button aria-label={"Forget search " + label} onClick={() => void api.savedSearches(label).then(setSaved,fail)}>Forget</button>
      </div>)}
    </div>}
  </div>;
}
