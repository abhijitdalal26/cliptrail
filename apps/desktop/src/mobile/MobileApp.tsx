import { syncProgress } from "../lib/syncProgress";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  IconAlertTriangle as AlertTriangle,
  IconArrowLeft as ArrowLeft,
  IconBell as Bell,
  IconChevronRight as ChevronRight,
  IconClipboardPlus as ClipboardPlus,
  IconStack2 as Layers,
  IconPlus as Plus,
  IconRefresh as RefreshCw,
  IconSearch as Search,
  IconSettings as Settings,
  IconStar as Star,
  IconX as X,
} from "@tabler/icons-react";
import { api, errorMessage, isTauri, onClipsChanged } from "../lib/api";
import { androidApi, type AndroidStatus } from "../lib/android";
import { cx } from "../lib/cx";
import { useDebounced, useEvent, useTick } from "../lib/hooks";
import { KIND_META } from "../lib/kinds";
import { isAndroid } from "../lib/platform";
import { platformIcon, reconnectNow, syncApi, useDeviceInfo, useSyncView } from "../lib/sync";
import { remoteImageFile } from "../lib/media";
import { useTheme } from "../lib/theme";
import { dismiss, toast } from "../lib/toast";
import { ALL_KINDS, type ClipSummary, type Collection, type ListQuery, type Stats } from "../lib/types";
import { collectionsLoaded, useCollections } from "../lib/collections";
import { CollectionDialog, CollectionIcon } from "../components/Collections";
import { useClips } from "../lib/useClips";
import { Toasts } from "../components/Toasts";
import { Preview } from "../dashboard/Preview";
import { Timeline, type TimelineHandle } from "../dashboard/Timeline";
import { MobileSettings } from "./MobileSettings";

import { dateBounds } from "../dashboard/navigation";
import { DateFilterButton, type DateFilter } from "../components/DateFilter";
import { useWindowVisible, windowVisibility } from "../lib/windowVisibility";
import { emptyFilters, toggleFilter, isActive, type Filter } from "./filters";

/** Phone layout: search on top, kind chips, day-grouped list, full-screen clip sheet, settings sheet. */
export function MobileApp() {
  useTick(60_000);
  const [filter, setFilter] = useState(emptyFilters);
  const [dates, setDates] = useState<DateFilter | null>(null);
  const shown = useWindowVisible();
  const collections = useCollections();
  /** New (null) or edit (a collection) dialog; undefined = closed. */
  const [collectionDialog, setCollectionDialog] = useState<Collection | null | undefined>(undefined);
  const deviceInfo = useDeviceInfo();
  const [search, setSearch] = useState("");
  const debounced = useDebounced(search.trim(), 160);
  const [openId, setOpenId] = useState<string | null>(null);
  const [settings, setSettings] = useState(false);
  const [pairLink, setPairLink] = useState<string | null>(null);
  const [stats, setStats] = useState<Stats | null>(null);
  const [status, setStatus] = useState<AndroidStatus | null>(null);
  const [backendError, setBackendError] = useState<string | null>(null);
  const timeline = useRef<TimelineHandle>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const { dark } = useTheme();

  useEffect(() => {
    document.documentElement.classList.add("mobile");
  }, []);

  // Status / navigation bars follow the theme, and the surface under them: the clip view is a
  // full-screen panel, so the bars take the panel colour while it is open.
  const sheetOpen = openId !== null;
  useEffect(() => {
    if (isTauri && isAndroid) void api.setWindowTheme(dark, sheetOpen).catch(() => undefined);
  }, [dark, sheetOpen]);

  const query = useMemo<ListQuery>(
    () => ({
      ...filter,
      ...(dates && dateBounds(dates.start, dates.end)),
      search: debounced || null,
    }),
    [filter, dates, debounced],
  );
  const clips = useClips(query, 80, false, shown);

  // The chosen collection was deleted (here or on another device).
  useEffect(() => {
    if (filter.collection_id && collectionsLoaded() && !collections.some((c) => c.id === filter.collection_id)) {
      setFilter((prev) => ({ ...prev, collection_id: null }));
    }
  }, [filter, collections]);

  // ---------- pending deletes ----------
  const [pending, setPending] = useState<Set<string>>(new Set());
  const visible = useMemo(() => clips.items.filter((c) => !pending.has(c.id)), [clips.items, pending]);
  const open = clips.items.find((c) => c.id === openId) ?? null;

  const metadataRequest = useRef(0);
  const invalidateMetadata = useCallback(() => { metadataRequest.current++; }, []);
  const refreshMeta = useCallback(() => {
    if (!windowVisibility.snapshot()) return;
    const request = ++metadataRequest.current;
    void api.stats().then((next) => {
      if (request === metadataRequest.current && windowVisibility.snapshot()) setStats(next);
    }).catch(() => undefined);
  }, []);

  const refreshStatus = useCallback(() => {
    if (!isAndroid) return;
    void androidApi.status().then(setStatus).catch(() => undefined);
  }, []);

  const checkPairLink = useCallback(() => {
    if (!isAndroid) return;
    void androidApi
      .takePairLink()
      .then((r) => {
        if (r.link) {
          setOpenId(null);
          setPairLink(r.link);
          setSettings(true);
        }
      })
      .catch(() => undefined);
  }, []);

  const refreshAll = useEvent(() => {
    void clips.refresh();
    refreshMeta();
  });

  useEffect(() => {
    if (!shown) return;
    refreshMeta();
    refreshStatus();
    checkPairLink();
    void api.backendStatus().then(setBackendError).catch(() => undefined);
    let t: ReturnType<typeof setTimeout> | undefined;
    const un = onClipsChanged(() => {
      clearTimeout(t);
      t = setTimeout(refreshAll, 120);
    });
    // Coming back from Android settings (or from another app): re-check everything.
    const onVisible = () => {
      if (document.visibilityState !== "visible") return;
      refreshStatus();
      checkPairLink();
      refreshAll();
    };

    window.addEventListener("focus", onVisible);
    return () => {
      clearTimeout(t);
      un();
      invalidateMetadata();
      window.removeEventListener("focus", onVisible);
    };
  }, [refreshMeta, refreshStatus, checkPairLink, refreshAll, shown, invalidateMetadata]);

  // ---------- back gesture / Escape ----------
  const back = useEvent((): boolean => {
    // An open dialog closes first: Modal handles Escape (and marks it handled).
    const esc = new KeyboardEvent("keydown", { key: "Escape", cancelable: true });
    if (!window.dispatchEvent(esc)) return true;
    if (openId) {
      setOpenId(null);
      return true;
    }
    if (settings) {
      setSettings(false);
      setPairLink(null);
      refreshStatus();
      return true;
    }
    if (search) {
      setSearch("");
      searchRef.current?.blur();
      return true;
    }
    if (!isActive(filter, "all") || dates) {
      setFilter(emptyFilters);
      setDates(null);
      return true;
    }
    return false;
  });

  useEffect(() => {
    let un: (() => void) | undefined;
    let cancelled = false;
    if (isTauri && isAndroid) {
      void import("@tauri-apps/api/app").then(({ onBackButtonPress }) =>
        onBackButtonPress(() => {
          if (!back()) void androidApi.minimize().catch(() => undefined);
        }).then((l) => {
          if (cancelled) void l.unregister();
          else un = () => void l.unregister();
        }),
      );
    }
    const onKey = (e: KeyboardEvent) => {
      // Synthetic Escapes come from back() itself; ones a dialog handled are done.
      if (e.key === "Escape" && e.isTrusted && !e.defaultPrevented && back()) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      cancelled = true;
      un?.();
      window.removeEventListener("keydown", onKey);
    };
  }, [back]);

  // ---------- actions ----------
  const copy = useEvent(async (id: string, plain: boolean, index: number = 0): Promise<boolean> => {
    const c = clips.items.find((x) => x.id === id);
    const remote = isAndroid && !!c && remoteImageFile(c.kind, c.files.slice(index, index + 1));
    const busy = remote ? toast({ message: "Getting the image…", tone: "busy", duration: 30_000 }) : 0;
    try {
      if (remote) {
        await syncApi.copyFile(id, index);
      } else if (isAndroid && c?.kind === "image" && !(await api.getClip(id))?.image_path &&
          !(await syncApi.fetchImage(id).catch(() => false))) {
        if (!c.thumb_path) throw new Error("Full image unavailable. Reconnect the source device and try again.");
        toast({ message: "Full image unavailable", action: { label: "Copy preview", run: () => {
          void api.copyClip(id, false, undefined, true).then(() => toast("Preview copied"))
            .catch((e) => toast({ message: errorMessage(e), tone: "error" }));
        } } });
        return false;
      } else {
        await api.copyClip(id, plain);
      }
      if (!(isAndroid && (status?.sdk ?? 0) >= 33)) toast(plain ? "Copied as plain text" : "Copied");
      return true;
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
      return false;
    } finally {
      if (busy) dismiss(busy);
    }
  });

  const togglePin = useEvent((c: ClipSummary) => {
    const pinned = !c.pinned;
    clips.patch(c.id, { pinned });
    api
      .setPinned(c.id, pinned)
      .then(() => {
        toast(pinned ? "Added to favorites" : "Removed from favorites");
        refreshMeta();
        if (filter.pinned_only) void clips.refresh();
      })
      .catch((e) => {
        clips.patch(c.id, { pinned: !pinned });
        toast({ message: errorMessage(e), tone: "error" });
      });
  });

  const remove = useEvent(async (c: ClipSummary) => {
    if (pending.has(c.id)) return;
    setPending((p) => new Set(p).add(c.id));
    try {
      const outcome = await api.deleteClip(c.id);
      setOpenId(null);
      toast(outcome === "missing" ? "Clip already removed" : outcome === "trashed" ? "Moved to Trash" : "Clip deleted");
      refreshMeta();
      await clips.refresh();
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
    } finally {
      setPending((p) => {
        const remaining = new Set(p);
        remaining.delete(c.id);
        return remaining;
      });
    }
  });

  const saveNow = () => {
    androidApi
      .saveClipboard()
      .then((r) => r.message && toast(r.message))
      .catch((e) => toast({ message: errorMessage(e), tone: "error" }));
  };

  const pick = (f: Filter) => {
    setFilter((prev) => toggleFilter(prev, f));
    if (f === "all") setDates(null);
    timeline.current?.scrollToTop();
  };

  const select = useCallback((id: string) => setOpenId(id), []);
  const copyById = useCallback((id: string) => copy(id, false), [copy]);

  // ---------- derived ----------
  const byKind = new Map(stats?.by_kind ?? []);
  const byDevice = stats?.by_device ?? [];
  const chips: { f: Filter; label: string; count?: number; icon: React.ReactNode; collection?: Collection }[] = [
    { f: "all", label: "All", count: stats?.total, icon: <Layers size={14} strokeWidth={2} /> },
    { f: "pinned", label: "Favorites", count: stats?.pinned, icon: <Star size={14} strokeWidth={2} /> },
    ...collections.map((c) => ({
      f: `col:${c.id}` as Filter,
      label: c.name,
      count: c.count,
      icon: <CollectionIcon collection={c} size={14} />,
      collection: c,
    })),
    ...byDevice.map(([id, n]) => {
      const d = deviceInfo(id);
      const Icon = platformIcon(d.platform);
      return { f: `dev:${id}` as Filter, label: d.name, count: n, icon: <Icon size={14} strokeWidth={2} /> };
    }),
    ...ALL_KINDS.filter((k) => (byKind.get(k) ?? 0) > 0 || filter.kind === k).map((k) => {
      const Icon = KIND_META[k].icon;
      return {
        f: k as Filter,
        label: KIND_META[k].plural,
        count: byKind.get(k) ?? 0,
        icon: (
          <span className={`k-${k} k-fg`}>
            <Icon size={14} strokeWidth={2} />
          </span>
        ),
      };
    }),
  ];
  // The Save clipboard button lives on the notification, so nudge until notifications are allowed.
  const setupNeeded = !!status && status.keepAlive && !status.notificationsAllowed;
  const filtered = !isActive(filter, "all") || !!debounced || !!dates;

  const top = (
    <div className="space-y-2 px-1 pt-1">
      {backendError && (
        <div className="flex items-start gap-2.5 rounded-2xl border border-[color-mix(in_oklab,var(--danger)_30%,transparent)] bg-[color-mix(in_oklab,var(--danger)_7%,transparent)] px-3.5 py-3 text-[13px] text-fg-2">
          <AlertTriangle size={16} className="mt-0.5 shrink-0 text-danger" />
          <span>
            <span className="font-medium text-fg">The clip store couldn't be opened.</span> {backendError}
          </span>
        </div>
      )}
      {setupNeeded && !filtered && (
        <button
          onClick={() => setSettings(true)}
          className="flex w-full items-center gap-3 rounded-2xl border border-line bg-panel px-3.5 py-3 text-left shadow-soft active:scale-[0.99]"
        >
          <span className="grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-accent-soft text-accent-text">
            <Bell size={19} strokeWidth={2} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="block text-[14px] font-semibold text-fg">Get a Save clipboard button</span>
            <span className="block text-[12.5px] leading-[1.4] text-fg-3">
              Allow notifications to save what you copy without opening ClipTrail.
            </span>
          </span>
          <ChevronRight size={18} className="shrink-0 text-fg-3" />
        </button>
      )}
    </div>
  );

  return (
    <div className="flex h-full flex-col bg-bg">
      <header className="shrink-0 px-4 pt-3">
        {isAndroid && isTauri && <PhoneInbox />}
        <div className="flex h-10 items-center gap-2.5">
          <img src="/logo.svg" alt="" className="h-[26px] w-[26px]" draggable={false} />
          <span className="text-[18px] font-semibold tracking-[-0.02em] text-fg">ClipTrail</span>
          <span className="flex-1" />
          <SyncChip onOpen={() => setSettings(true)} />
          <button
            aria-label="Settings"
            onClick={() => setSettings(true)}
            className="relative grid h-10 w-10 place-items-center rounded-xl text-fg-2 active:bg-active"
          >
            <Settings size={21} strokeWidth={1.9} />
            {setupNeeded && <span className="absolute top-2 right-2 h-2 w-2 rounded-full bg-accent" />}
          </button>
        </div>
        <label className="mt-2.5 flex h-11 items-center gap-2.5 rounded-xl border border-line bg-panel px-3.5 shadow-soft focus-within:border-[color-mix(in_oklab,var(--accent)_55%,transparent)] focus-within:shadow-[0_0_0_3px_var(--accent-soft)]">
          <Search size={17} strokeWidth={2} className="shrink-0 text-fg-3" />
          <input
            ref={searchRef}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && searchRef.current?.blur()}
            placeholder="Search your clips"
            enterKeyHint="search"
            spellCheck={false}
            autoComplete="off"
            className="h-full min-w-0 flex-1 bg-transparent text-[15px] text-fg outline-none"
          />
          {search && (
            <button
              aria-label="Clear search"
              onClick={() => setSearch("")}
              className="-mr-1.5 grid h-8 w-8 place-items-center rounded-full text-fg-3 active:bg-active"
            >
              <X size={16} strokeWidth={2.2} />
            </button>
          )}
        </label>
      </header>

      <nav className="no-scrollbar flex shrink-0 items-center gap-2 overflow-x-auto px-4 pt-3 pb-2">
        <DateFilterButton value={dates} onChange={(next) => { setDates(next); timeline.current?.scrollToTop(); }} />
        {chips.map((c) => {
          const on = isActive(filter, c.f) && !(dates && c.f === "all");
          return (
            <button
              key={c.f}
              aria-pressed={on}
              onClick={() => pick(c.f)}
              // Long-press a collection to rename, recolor or delete it.
              onContextMenu={(e) => {
                e.preventDefault();
                if (c.collection) setCollectionDialog(c.collection);
              }}
              className={cx(
                "inline-flex h-9 shrink-0 items-center gap-1.5 rounded-full border px-3.5 text-[13px] font-medium transition-colors",
                on ? "border-transparent bg-accent text-accent-fg" : "border-line bg-panel text-fg-2 active:bg-hover",
              )}
            >
              {!on && c.icon}
              {c.label}
              {c.count != null && c.count > 0 && (
                <span className={cx("tabular-nums", on ? "text-white/75" : "text-fg-3")}>{c.count.toLocaleString()}</span>
              )}
            </button>
          );
        })}
        <button
          onClick={() => setCollectionDialog(null)}
          className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-full border border-dashed border-line-strong px-3.5 text-[13px] font-medium text-fg-3 active:bg-hover"
        >
          <Plus size={14} strokeWidth={2} />
          Collection
        </button>
      </nav>
      {collectionDialog !== undefined && (
        <CollectionDialog
          collection={collectionDialog ?? undefined}
          onClose={() => setCollectionDialog(undefined)}
          onSaved={(c) => {
            if (!collectionDialog) pick(`col:${c.id}`);
          }}
        />
      )}

      <main className="min-h-0 flex-1">
        {clips.error && <button className="w-full p-3 text-sm text-accent-text" onClick={() => void clips.refresh()}>
          Could not load history. Tap to retry.
        </button>}
        <div inert={!!clips.error || !shown || debounced !== search.trim()} className="h-full">
        <Timeline
          ref={timeline}
          items={visible}
          loading={clips.loading || !!clips.error || !shown}
          hasMore={clips.hasMore}
          filtered={filtered}
          shortcut=""
          mobile
          selectedId={openId}
          dayCounts={null}
          top={top}
          onLoadMore={clips.loadMore}
          onSelect={select}
          onCopy={copyById}
          onTogglePin={togglePin}
        />
        </div>
      </main>

      {isAndroid && !openId && !settings && (
        <button
          aria-label="Save what's on the clipboard"
          onClick={saveNow}
          className="fixed right-5 bottom-5 z-30 grid h-14 w-14 place-items-center rounded-2xl bg-accent text-accent-fg shadow-[0_8px_24px_-6px_color-mix(in_oklab,var(--accent)_70%,transparent),inset_0_1px_0_rgb(255_255_255/0.18)] active:scale-95"
        >
          <ClipboardPlus size={23} strokeWidth={2} />
        </button>
      )}

      {open && <ClipSheet clip={open} onClose={() => setOpenId(null)} onCopy={copy} onTogglePin={togglePin} onDelete={remove} />}
      {settings && (
        <MobileSettings
          status={status}
          onStatus={setStatus}
          pairLink={pairLink}
          onPairLinkUsed={() => setPairLink(null)}
          onClose={() => {
            setSettings(false);
            setPairLink(null);
            refreshStatus();
          }}
        />
      )}
      <Toasts compact raised={isAndroid} />
    </div>
  );
}

/** Header pill: sync state once the phone is paired. Offline: tap to try
 *  reaching the computer now; connected or off: tap for the settings. */
function SyncChip({ onOpen }: { onOpen: () => void }) {
  const v = useSyncView();
  const [trying, setTrying] = useState(false);
  if (!v || !v.status.configured || v.status.role !== "client") return null;
  const ok = v.enabled && v.status.connected;
  const offline = v.enabled && !ok;
  const { pending } = syncProgress(v.status);
  const hub = v.status.hub_name ?? "your computer";

  const tryNow = () => {
    if (trying) return;
    setTrying(true);
    void reconnectNow()
      .then((connected) =>
        toast(
          connected
            ? `Connected to ${hub}`
            : {
                message: `Can't reach ${hub}. Is it on, on the same Wi-Fi?`,
                tone: "error",
                action: { label: "Details", run: onOpen },
              },
        ),
      )
      .catch((e) => toast({ message: errorMessage(e), tone: "error" }))
      .finally(() => setTrying(false));
  };

  return (
    <button
      onClick={offline ? tryNow : onOpen}
      aria-label={offline ? `${hub} is offline. Tap to reconnect` : undefined}
      className="inline-flex h-8 max-w-[160px] items-center gap-1.5 rounded-full border border-line bg-panel px-2.5 text-[12px] font-medium text-fg-2 active:bg-hover"
    >
      {trying ? (
        <RefreshCw size={12} strokeWidth={2.4} className="shrink-0 animate-spin text-fg-3" />
      ) : (
        <span className={cx("h-[7px] w-[7px] shrink-0 rounded-full", ok && !pending ? "bg-success" : "bg-[#f59e0b]")} />
      )}
      <span className="truncate">
        {!v.enabled ? "Sync off" : ok ? (pending ? "Work pending" : v.status.hub_name ?? "Connected") : trying ? "Connecting…" : "Offline · tap to retry"}
      </span>
    </button>
  );
}

/** Full-screen clip view: the desktop preview pane, with a back bar. */
function ClipSheet({
  clip,
  onClose,
  onCopy,
  onTogglePin,
  onDelete,
}: {
  clip: ClipSummary;
  onClose: () => void;
  onCopy: (id: string, plain: boolean, index?: number) => Promise<boolean>;
  onTogglePin: (c: ClipSummary) => void;
  onDelete: (c: ClipSummary) => void;
}) {
  // Synced images arrive as thumbnails; fetch the full image when opened.
  const [rev, setRev] = useState(0);
  useEffect(() => {
    if (clip.kind !== "image" || !isAndroid) return;
    let alive = true;
    void api
      .getClip(clip.id)
      .then((c) => {
        if (c && !c.image_path) {
          return syncApi.fetchImage(clip.id).then((ok) => alive && ok && setRev((r) => r + 1));
        }
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [clip.id, clip.kind]);

  return (
    <div className="anim-sheet fixed inset-0 z-40 flex flex-col bg-panel">
      <div className="flex h-12 shrink-0 items-center gap-1 border-b border-line px-1.5">
        <button
          aria-label="Back"
          onClick={onClose}
          className="grid h-10 w-10 place-items-center rounded-xl text-fg-2 active:bg-active"
        >
          <ArrowLeft size={21} strokeWidth={2} />
        </button>
        <span className="text-[15px] font-semibold text-fg">Clip</span>
      </div>
      <div className="min-h-0 flex-1">
        <Preview
          key={`${clip.id}:${rev}`}
          summary={clip}
          onCopy={onCopy}
          onTogglePin={onTogglePin}
          onDelete={onDelete}
          toast={(m) => toast(m)}
        />
      </div>
    </div>
  );
}

function PhoneInbox(){
  const [view,setView]=useState<[boolean,[string,string][]] | null>(null);
  const [open,setOpen]=useState(false);
  const visible=useWindowVisible();
  const request=useRef(0);
  const invalidate=useCallback(()=>{request.current++;},[]);
  const update=useEvent(async (enabled?:boolean,action?:[string,boolean])=>{
    const token=++request.current;
    try {
      const next=await api.inbox(open,enabled,action);
      if(request.current===token) setView(next);
    } catch { if(request.current===token) {setView(null); if(action || enabled != null) toast("Inbox unavailable");} }
  });
  useEffect(()=>{
    if(!visible) {setOpen(false);setView(null);return;}
    void update();
    const un=open ? onClipsChanged(()=>void update()) : () => {};
    return ()=>{invalidate();un();};
  },[visible,update,open,invalidate]);
  if(!view || !visible) return null;
  const [enabled,items]=view;
  return <div className="text-sm">
    <button className="py-2 text-accent-text" onClick={()=>{ if(open) setView([enabled,[]]); setOpen(!open); }} aria-expanded={open}>Selected sends · Inbox {open ? "(" + items.length + ")" : enabled ? "on" : "off"}</button>
    {open && <div className="scroll-y max-h-[40vh] space-y-3 pb-3">
      <label><input type="checkbox" checked={enabled} onChange={e=>void update(e.target.checked)} /> Review future selected sends before saving</label>
      <p className="text-xs">The newest 32 selections stay here for up to 24 hours. Save adds to history and can make a note eligible for future two-way sync. Dismiss removes the local inbox copy.</p>
      {items.map(([id,text])=><div key={id} className="border-t border-line">
        <p dir="auto" className="max-h-40 overflow-auto whitespace-pre-wrap break-words py-2">{text}</p>
        <button className="p-2 text-accent-text" onClick={()=>void update(undefined,[id,true])}>Save to history</button>
        <button className="p-2" onClick={()=>void update(undefined,[id,false])}>Dismiss</button>
      </div>)}
    </div>}
  </div>;
}
