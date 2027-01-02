import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  IconClipboardCheck as ClipboardCheck,
  IconCornerDownLeft as CornerDownLeft,
  IconStack2 as Layers,
  IconLayoutDashboard as LayoutDashboard,
  IconSearch as Search,
  IconAdjustmentsHorizontal as SlidersHorizontal,
  IconStar as Star,
} from "@tabler/icons-react";
import { api, assetUrl, errorMessage, isTauri, listen, onClipsChanged } from "../lib/api";
import { ACTION_META } from "../lib/actions";
import { appName } from "../lib/apps";
import { cx } from "../lib/cx";
import { parseColor, parseUrl, shortTime, splitPath } from "../lib/format";
import { isMac, MOD, useDebounced, useEvent, useTick } from "../lib/hooks";
import { KIND_META, subkindLabel } from "../lib/kinds";
import { toast } from "../lib/toast";
import type { ClipSummary, Kind, Transform } from "../lib/types";
import { useCollections } from "../lib/collections";
import { syncApi } from "../lib/sync";
import { pasteQueueHead, useQueueHead } from "../lib/queueEvents";
import { excerptFor, favoriteName } from "../lib/preview";
import { canQueue } from "../lib/queue";
import { useClips } from "../lib/useClips";
import { useScrollAnchor } from "../lib/useScrollAnchor";
import { Kbd, KindTile } from "../components/ui";
import { Toasts } from "../components/Toasts";
import { MatchExcerpt } from "../components/MatchExcerpt";
import { createPasteSession, nearEnd, pasteTarget, pickerQuery, pickerCommand, type Scope } from "./intent";

/** The action list opened with Ctrl+Enter / right arrow on the selected clip. */
interface ActionMenuState {
  clip: ClipSummary;
  actions: Transform[];
  /** Transformed text per action, filled in as it arrives. */
  previews: Partial<Record<Transform, string>>;
  sel: number;
}

type Tab = { id: string; label: string; kind?: Kind; pinned?: boolean };

const TABS: Tab[] = [
  { id: "all", label: "All" },
  { id: "pinned", label: "Favorites", pinned: true },
  { id: "link", label: "Links", kind: "link" },
  { id: "code", label: "Code", kind: "code" },
  { id: "text", label: "Text", kind: "text" },
  { id: "image", label: "Images", kind: "image" },
  { id: "file", label: "Files", kind: "file" },
  { id: "color", label: "Colors", kind: "color" },
  { id: "contact", label: "Contacts", kind: "contact" },
  { id: "sensitive", label: "Sensitive", kind: "sensitive" },
];

const ROW_H = 46;
const ALL: Scope = { collection: "", device: "" };

/** A real pointer move, not the synthetic mousemove the webview fires when
 *  the window opens (or the list scrolls) under a cursor that stayed put;
 *  hovering must not steal the keyboard selection then. */
function pointerMoved(e: React.MouseEvent): boolean {
  return e.movementX !== 0 || e.movementY !== 0;
}

type Mode = "center" | "flyout" | "hint";

export function Picker() {
  const [session, setSession] = useState({ mode: "center" as Mode, visible: !isTauri, number: 0 });
  useEffect(() => {
    if (!isTauri) return;
    let changed = false;
    const shown = listen<{ mode: Mode }>("picker-shown", ({ mode }) => {
      changed = true;
      setSession((s) => ({ mode, visible: true, number: s.number + 1 }));
    });
    const hidden = listen("picker-hidden", () => {
      changed = true;
      setSession((s) => ({ ...s, visible: false }));
    });
    const hint = listen("picker-copy-hint", () => {
      changed = true;
      setSession((s) => ({ mode: "hint", visible: true, number: s.number + 1 }));
    });
    // A cold launch with --picker can show the window before React mounts.
    void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
      getCurrentWindow().isVisible().then((visible) => {
        if (!changed && visible) setSession((s) => ({ ...s, visible }));
      }),
    ).catch(() => undefined);
    return () => {
      changed = true;
      shown();
      hidden();
      hint();
    };
  }, []);
  if (!session.visible) return null;
  if (session.mode === "hint") return <CopyHint key={session.number} />;
  return <PickerPanel key={session.number} mode={session.mode} />;
}

function CopyHint() {
  useLayoutEffect(() => {
    const timer = window.setTimeout(() => void api.hidePicker(), 1600);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <div className="grid h-full place-content-center gap-3 bg-panel text-center" role="status">
      <ClipboardCheck className="mx-auto text-success" />
      Copied. Press {MOD}+V in the destination app.
      <button autoFocus onClick={() => void api.hidePicker()} onKeyDown={(e) => e.key === "Escape" && void api.hidePicker()}>
        Close
      </button>
    </div>
  );
}

function PickerPanel({ mode }: { mode: Mode }) {
  useTick(60_000);
  const [search, setSearch] = useState("");
  const debounced = useDebounced(search.trim(), 90);
  const [tab, setTab] = useState(0);
  const [scope, setScope] = useState(ALL);
  const [filters, setFilters] = useState(false);
  const [devices, setDevices] = useState<{ id: string; name: string }[]>([]);
  const collections = useCollections();
  const folder = collections.find((c) => c.id === scope.collection);
  const device = devices.find((d) => d.id === scope.device);
  const scoped = !!(scope.collection || scope.device);
  const folderRef = useRef<HTMLSelectElement>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const session = useRef(createPasteSession());
  const [destination,setDestination]=useState<[string,boolean] | null>(null);
  useEffect(() => {
    if (isTauri) void api.pickerFormat().then(setDestination).catch(()=>{});
  },[]);
  const [hint, setHint] = useState<string | null>(null);
  const [menuState, setMenu] = useState<ActionMenuState | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const tabsRef = useRef<HTMLDivElement>(null);

  const t = TABS[tab];
  const query = useMemo(() => pickerQuery(t, debounced, scope), [t, debounced, scope]);
  const clips = useClips(query, 60);
  const items = clips.items;
  const waiting = search.trim() !== debounced || clips.loading;
  const ready = !waiting && !clips.error;
  const selIndex = items.findIndex((c) => c.id === selectedId);
  const selected = pasteTarget(clips, search, debounced, selectedId);
  const menu = menuState && selected === menuState.clip ? menuState : null;
  const menuClip = menu?.clip;
  useEffect(() => {
    if (!menuClip) return;
    let active = true;
    void api.clipActions(menuClip.id).then((actions) => {
      if (!active) return;
      if (!actions.length) {
        setMenu(null);
        toast("No actions for this clip");
        return;
      }
      setMenu((m) => m?.clip === menuClip ? { ...m, actions } : m);
      for (const t of actions) {
        void api.transformClip(menuClip.id, t).then((text) => {
          if (active) setMenu((m) => m?.clip === menuClip ? { ...m, previews: { ...m.previews, [t]: text } } : m);
        }).catch(() => undefined);
      }
    }).catch((e) => {
      if (!active) return;
      setMenu(null);
      toast({ message: errorMessage(e), tone: "error" });
    });
    return () => { active = false; };
  }, [menuClip]);

  useEffect(() => {
    if (!filters) return;
    folderRef.current?.focus();
    let active = true;
    void syncApi.status().then(({ status }) => {
      if (active) setDevices(status.devices.filter((d) => !d.revoked_at).map((d) => ({
        id: d.id, name: d.is_self ? "This computer" : d.name,
      })));
    }).catch(() => {
      if (active) toast({ message: "Couldn’t load devices", tone: "error" });
    });
    return () => { active = false; };
  }, [filters]);

  useLayoutEffect(() => {
    const current = createPasteSession();
    session.current = current;
    return current.close;
  }, []);

  useLayoutEffect(() => {
    if (ready && selectedId == null && items.length) setSelectedId(items[0].id);
  }, [ready, selectedId, items]);

  useEffect(() => {
    if (isTauri) {
      void api
        .windowEffects()
        .then((on) => document.documentElement.classList.toggle("vibrant", on))
        .catch(() => undefined);
    }
    inputRef.current?.focus();
  }, []);

  const refresh = useEvent(() => { setMenu(null); void clips.refresh(); });
  useEffect(() => {
    const b = onClipsChanged(refresh);
    const focus = () => inputRef.current?.focus();
    window.addEventListener("focus", focus);
    return () => {
      b();
      window.removeEventListener("focus", focus);
    };
  }, [refresh]);

  const v = useVirtualizer({
    count: items.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => ROW_H,
    getItemKey: (i) => items[i].id,
    overscan: 6,
  });

  const visibleRows = v.getVirtualItems();
  useScrollAnchor(v, items, (clip) => clip.id);
  const lastVisible = visibleRows.at(-1)?.index ?? -1;
  const loadMore = clips.loadMore;
  const chooseScope = (next: Scope) => {
    setScope(next);
    setSelectedId(null);
    setMenu(null);
    v.scrollToOffset(0);
  };
  const toggleFilters = () => {
    setMenu(null);
    if (filters) inputRef.current?.focus();
    setFilters(!filters);
  };
  useEffect(() => {
    if (ready && nearEnd(items.length, lastVisible)) void loadMore();
  }, [items.length, lastVisible, ready, loadMore]);

  const go = (i: number) => {
    if (!ready || !items.length) return;
    setMenu(null);
    const n = Math.max(0, Math.min(items.length - 1, i));
    setSelectedId(items[n].id);
    v.scrollToIndex(n, { align: "auto" });
  };

  const switchTab = (i: number) => {
    const n = (i + TABS.length) % TABS.length;
    setTab(n);
    setSelectedId(null);
    setMenu(null);
    v.scrollToOffset(0);
    tabsRef.current?.children[n]?.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  };

  const paste = useEvent(async (c: ClipSummary | null, plain: boolean, transform?: Transform, original: boolean = false) => {
    if (!c || !pasteTarget(clips, search, debounced, c.id)) return;
    setMenu(null);
    try {
      await session.current.paste(
        () => api.pasteClip(c.id, plain, transform, original),
        () => setHint(`${transform ? ACTION_META[transform].done : "Copied"} — press ${MOD}+V to paste`),
        () => void api.hidePicker(),
      );
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
    }
  });

  const head = useQueueHead();
  const latestHead = useRef(head);
  useLayoutEffect(() => {
    latestHead.current = head;
    return () => { latestHead.current = null; };
  }, [head]);
  const pasteNext = useEvent(async () => {
    if (!head) return;
    try {
      await session.current.paste(
        async () => {
          const clip = await api.getClip(head.id);
          if (!clip || !canQueue(clip)) throw new Error("Remove this unavailable item in the dashboard.");
          if (head !== latestHead.current) throw new Error("Queue changed. Try again.");
          return pasteQueueHead(head, () => api.pasteClip(head.id, true));
        },
        () => setHint(`Copied only. Press ${MOD}+V to paste. Queue unchanged.`),
        () => void api.hidePicker(),
      );
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
    }
  });

  const onKey = (e: React.KeyboardEvent) => {
    const input = inputRef.current;
    const caretAtEnd = !!input && input.selectionStart === input.value.length && input.selectionEnd === input.value.length;
    const command = pickerCommand(e.nativeEvent, menu ? menu.actions.length ? "open" : "loading" : "closed", caretAtEnd);
    if (command === "filters" || (filters && command === "escape")) {
      e.preventDefault();
      return toggleFilters();
    }
    if (e.target !== input || command == null) return;
    e.preventDefault();
    if (typeof command === "number") {
      return void paste(pasteTarget(clips, search, debounced, selectedId, command), e.shiftKey);
    }
    switch (command) {
      case "previousKind": return switchTab(tab - 1);
      case "nextKind": return switchTab(tab + 1);
      case "back": return setMenu(null);
      case "previousAction":
      case "nextAction":
        if (menu) {
          const n = menu.actions.length;
          const delta = command === "nextAction" ? 1 : -1;
          setMenu({ ...menu, sel: (menu.sel + delta + n) % n });
        }
        return;
      case "apply":
        if (menu) void paste(selected, false, menu.actions[menu.sel]);
        return;
      case "queue": return void pasteNext();
      case "actions":
        if (!selected) return;
        if (selected.masked || ["sensitive", "image", "file"].includes(selected.kind)) {
          toast("No actions for this clip");
          return;
        }
        setMenu({ clip: selected, actions: [], previews: {}, sel: 0 });
        return;
      case "ArrowDown": return go(selIndex + 1);
      case "ArrowUp": return go(selIndex - 1);
      case "PageDown": return go(selIndex + 7);
      case "PageUp": return go(selIndex - 7);
      case "paste":
      case "plain":
      case "original": return void paste(selected, command === "plain", undefined, command === "original");
      case "escape":
        if (search) {
          setSearch("");
          setSelectedId(null);
          v.scrollToOffset(0);
        } else void api.hidePicker();
        return;
      case "pin": {
        if (!selected || (selected.masked && !selected.pinned)) return;
        const pinned = !selected.pinned;
        clips.patch(selected.id, { pinned });
        void api.setPinned(selected.id, pinned).catch(() => clips.patch(selected.id, { pinned: !pinned }));
        return;
      }
      case "dashboard": return void api.showDashboard();
    }
  };

  const body = (
    <div
      onKeyDown={onKey}
      className={cx(
        "flex h-full w-full flex-col overflow-hidden bg-panel",
        mode === "flyout" ? "anim-slide-up" : "anim-pop",
        !isTauri && "rounded-[14px] border border-line shadow-pop",
      )}
    >
      {/* Search */}
      <div data-tauri-drag-region className="flex h-[54px] shrink-0 items-center gap-3 px-4">
        <Search size={17} strokeWidth={2} className="shrink-0 text-fg-3" />
        <input
          ref={inputRef}
          role="combobox"
          aria-label="Search clipboard"
          aria-controls="picker-results"
          aria-expanded
          aria-keyshortcuts="Control+f Meta+f Tab Shift+Tab Control+Tab Control+Shift+Tab"
          aria-autocomplete="list"
          aria-activedescendant={selected && visibleRows.some((r) => r.index === selIndex) ? `picker-${selected.id}` : undefined}
          value={search}
          onChange={(e) => {
            setSearch(e.target.value);
            setSelectedId(null);
            setMenu(null);
            v.scrollToOffset(0);
          }}
          autoFocus
          spellCheck={false}
          autoComplete="off"
          placeholder="Search your clipboard…"
          className="h-full min-w-0 flex-1 bg-transparent text-[15px] text-fg outline-none placeholder:text-fg-3"
        />
        <button
          type="button"
          title={`Filter by collection and device (${MOD}+F)`}
          aria-label="Filter by collection and device"
          aria-expanded={filters}
          onClick={toggleFilters}
          className={cx("inline-flex h-7 max-w-[170px] items-center gap-1.5 rounded-lg px-2 text-xs",
            scoped || filters ? "bg-accent-soft text-accent-text" : "text-fg-3 hover:bg-hover")}
        >
          <SlidersHorizontal size={15} className="shrink-0" />
          <span className="truncate">{[
            scope.collection && (folder?.name ?? "Removed collection"),
            scope.device && (device?.name ?? "Unknown device"),
          ].filter(Boolean).join(" · ") || "Filters"}</span>
        </button>
        <button
          onClick={() => void api.showDashboard()}
          title={`Open dashboard (${MOD}+D)`}
          className="grid h-7 w-7 place-items-center rounded-lg text-fg-3 transition-colors hover:bg-hover hover:text-fg"
        >
          <LayoutDashboard size={15} strokeWidth={1.9} />
        </button>
      </div>

      {filters && (
        <div className="flex shrink-0 items-center gap-2 px-4 pb-2 text-xs">
          <select ref={folderRef} value={scope.collection} aria-label="Collection"
            className="h-8 min-w-0 flex-1 rounded-lg border border-line bg-panel px-2"
            onChange={(e) => chooseScope({ ...scope, collection: e.target.value })}>
            <option value="">All collections</option>
            {scope.collection && !folder && <option disabled value={scope.collection}>Removed collection</option>}
            {collections.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
          <select value={scope.device} aria-label="Last copied on"
            className="h-8 min-w-0 flex-1 rounded-lg border border-line bg-panel px-2"
            onChange={(e) => chooseScope({ ...scope, device: e.target.value })}>
            <option value="">All devices</option>
            {scope.device && !device && <option disabled value={scope.device}>Unknown device</option>}
            {devices.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
          </select>
          <button className="px-2 text-fg-2" onClick={() => chooseScope(ALL)}>Clear</button>
          <button className="px-2 text-accent-text" onClick={toggleFilters}>Done</button>
        </div>
      )}

      {/* Kind chips */}
      <div
        ref={tabsRef}
        className="no-scrollbar flex shrink-0 gap-1 overflow-x-auto border-b border-line px-3 pb-2.5 [mask-image:linear-gradient(to_right,#000_92%,transparent)]"
      >
        {TABS.map((tb, i) => {
          const Icon = tb.kind ? KIND_META[tb.kind].icon : tb.pinned ? Star : Layers;
          const on = i === tab;
          return (
            <button
              key={tb.id}
              aria-pressed={on}
              title={`${tb.label} · Ctrl+Tab for next kind, Ctrl+Shift+Tab for previous`}
              tabIndex={-1}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => switchTab(i)}
              className={cx(
                "inline-flex h-[26px] shrink-0 items-center gap-1.5 rounded-full px-2.5 text-[12px] font-medium transition-colors duration-150",
                on ? "bg-accent text-accent-fg shadow-soft" : "text-fg-2 hover:bg-hover hover:text-fg",
              )}
            >
              <Icon size={12.5} strokeWidth={2.1} className={cx(!on && tb.kind && `k-${tb.kind} k-fg`)} />
              {tb.label}
            </button>
          );
        })}
      </div>

      {head && (
        <button className="flex items-center justify-between bg-accent-soft px-4 py-2 text-xs text-accent-text"
          onClick={() => void pasteNext()}>
          <span>Paste next · {head.count} in queue</span>
          <Kbd>{MOD}+Shift+Enter</Kbd>
        </button>
      )}

      {/* List */}
      <div ref={listRef} id="picker-results" className="scroll-y min-h-0 flex-1 px-2 py-1.5" role="listbox" aria-label="Clipboard results" aria-busy={waiting}>
        {clips.error ? (
          <div role="alert" className="grid h-full place-content-center gap-2 text-center text-sm">
            {clips.error}
            <button className="text-accent-text" onClick={() => { refresh(); inputRef.current?.focus(); }}>Retry</button>
          </div>
        ) : items.length === 0 && !waiting ? (
          <div className="grid h-full place-items-center pb-6 text-center">
            <div>
              <div className="text-[13px] font-medium text-fg-2">
                {debounced ? "No matches" : t.id === "all" ? "Nothing copied yet" : `No ${t.label.toLowerCase()} yet`}
              </div>
              <div className="mt-1 text-[12px] text-fg-3">
                {debounced ? "Try fewer letters, or press Tab to switch kind." : "Copy something and it shows up here."}
              </div>
            </div>
          </div>
        ) : (
          <div className="relative" style={{ height: v.getTotalSize() }}>
            {visibleRows.map((vi) => {
              const c = items[vi.index];
              return (
                <div
                  key={c.id}
                  className="absolute top-0 left-0 w-full"
                  style={{ height: ROW_H, transform: `translateY(${vi.start}px)` }}
                >
                  <PickerRow
                    clip={c}
                    index={vi.index}
                    selected={vi.index === selIndex}
                    onHover={(i) => { if (ready) { setMenu(null); setSelectedId(items[i].id); } }}
                    onPick={(i, plain) => void paste(items[i], plain)}
                  />
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Footer */}
      <div className="flex h-[36px] shrink-0 items-center gap-3.5 border-t border-line px-4 text-[11.5px] text-fg-3">
        {hint ? (
          <span className="anim-fade flex items-center gap-1.5 font-medium text-success">
            <ClipboardCheck size={14} />
            {hint}
          </span>
        ) : waiting ? <span role="status">Finding clips…</span> : (
          <>
            {destination ? <button type="button" className="max-w-44 truncate text-accent-text"
              title={`Toggle plain text for ${destination[0]}. Saves the application name locally. Alt+Enter uses the original format once.`}
              onClick={() => void api.pickerFormat([destination[0], !destination[1]]).then(setDestination).catch(e=>toast({message:errorMessage(e),tone:"error"}))}>
              ↵ {destination[1] ? "Plain" : "Original"} · {destination[0]}
            </button> : <Hint keys={["↵"]} label="Paste" />}
            <Hint keys={["⇧", "↵"]} label="Plain text" />
            <Hint keys={[isMac ? "⌘" : "Ctrl", "↵"]} label="Actions" />
            <span className="flex shrink-0 items-center gap-1" title="Tab or Ctrl+Tab for next kind · Shift+Tab or Ctrl+Shift+Tab for previous">
              Kind <Kbd>Ctrl+Tab →</Kbd><Kbd>Ctrl+Shift+Tab ←</Kbd>
            </span>
            <span className="flex-1" />
            <Hint keys={["Esc"]} label="Close" />
          </>
        )}
      </div>
      {menu && selected && (
        <ActionMenu
          menu={menu}
          clip={selected}
          onHover={(i) => setMenu({ ...menu, sel: i })}
          onPick={(t) => void paste(selected, false, t)}
        />
      )}
      <Toasts compact />
    </div>
  );

  if (isTauri) return body;
  // Browser preview: show the panel floating over a wallpaper.
  return (
    <div className="picker-wallpaper grid h-full place-items-center">
      <div className="h-[460px] w-[640px]">{body}</div>
    </div>
  );
}

function ActionMenu({
  menu,
  clip,
  onHover,
  onPick,
}: {
  menu: ActionMenuState;
  clip: ClipSummary;
  onHover: (i: number) => void;
  onPick: (t: Transform) => void;
}) {
  return (
    <div
      role="menu"
      aria-label="Paste as"
      onMouseDown={(e) => e.preventDefault()}
      className="anim-pop absolute right-3 bottom-[44px] z-20 w-[360px] overflow-hidden rounded-xl border border-line bg-elevated p-1 shadow-pop"
    >
      <div className="flex items-center justify-between px-2.5 pt-1.5 pb-1 text-[11px] font-semibold tracking-[0.05em] text-fg-3 uppercase">
        <span>Paste {KIND_META[clip.kind].label.toLowerCase()} as</span>
        <span className="flex items-center gap-1 font-normal tracking-normal normal-case">
          <Kbd>←</Kbd> back
        </span>
      </div>
      {!menu.actions.length && <div role="status" className="px-2.5 py-2 text-xs">Loading actions…</div>}
      {menu.actions.map((t, i) => {
        const m = ACTION_META[t];
        const Icon = m.icon;
        const on = i === menu.sel;
        const preview = menu.previews[t];
        return (
          <div
            key={t}
            role="menuitem"
            aria-selected={on}
            onMouseMove={(e) => !on && pointerMoved(e) && onHover(i)}
            onClick={() => onPick(t)}
            className={cx("flex h-[34px] items-center gap-2.5 rounded-lg px-2.5", on && "bg-accent-soft")}
          >
            <Icon size={14} strokeWidth={2} className={cx("shrink-0", on ? "text-accent-text" : "text-fg-3")} />
            <span className="shrink-0 text-[12.5px] font-medium text-fg">{m.label}</span>
            <span className="code min-w-0 flex-1 truncate text-right text-[11px] text-fg-3">
              {preview === undefined ? "" : preview.replace(/\s+/g, " ").trim()}
            </span>
            {on && <CornerDownLeft size={12} className="shrink-0 text-accent-text" />}
          </div>
        );
      })}
    </div>
  );
}

function Hint({ keys, label }: { keys: string[]; label: string }) {
  return (
    <span className="flex items-center gap-1.5">
      <span className="flex gap-0.5">
        {keys.map((k) => (
          <Kbd key={k}>{k}</Kbd>
        ))}
      </span>
      {label}
    </span>
  );
}

const PickerRow = memo(function PickerRow({
  clip,
  index,
  selected,
  onHover,
  onPick,
}: {
  clip: ClipSummary;
  index: number;
  selected: boolean;
  onHover: (i: number) => void;
  onPick: (i: number, plain: boolean) => void;
}) {
  return (
    <div
      role="option"
      id={`picker-${clip.id}`}
      aria-posinset={index + 1}
      aria-label={clip.masked ? "Sensitive clip, masked" : undefined}
      aria-selected={selected}
      onMouseMove={(e) => !selected && pointerMoved(e) && onHover(index)}
      onMouseDown={(e) => e.preventDefault()}
      onClick={(e) => onPick(index, e.shiftKey)}
      className={cx(
        "flex h-[44px] items-center gap-3 rounded-[10px] px-2.5 transition-colors duration-100",
        selected ? "bg-accent-soft" : "",
      )}
    >
      <RowLead clip={clip} />
      <div className="min-w-0 flex-1">
        {favoriteName(clip) && clip.match?.field !== "alias" && (
          <div className="truncate text-[11px] font-semibold text-accent-text">{favoriteName(clip)}</div>
        )}
        {excerptFor(clip) ? <MatchExcerpt clip={clip} /> : <RowText clip={clip} />}
      </div>
      <div className="flex shrink-0 items-center gap-2 text-[11.5px] text-fg-3">
        {clip.pinned && <Star size={11} strokeWidth={2.4} className="fill-current text-[#f5b301]" />}
        <span className="max-w-[110px] truncate">{appName(clip.source_app)}</span>
        <span className="w-[60px] text-right whitespace-nowrap tabular-nums">{shortTime(clip.last_seen_at)}</span>
        {index < 9 ? (
          <Kbd className={cx("w-[38px] transition-opacity", selected ? "opacity-100" : "opacity-60")}>
            {MOD === "Ctrl" ? `Ctrl ${index + 1}` : `⌘${index + 1}`}
          </Kbd>
        ) : (
          <span className="w-[38px]" />
        )}
      </div>
    </div>
  );
});

function RowLead({ clip }: { clip: ClipSummary }) {
  if (clip.kind === "image" && clip.thumb_path) {
    return (
      <img
        src={assetUrl(clip.thumb_path)}
        alt=""
        draggable={false}
        className="checker h-[28px] w-[40px] shrink-0 rounded-md object-cover shadow-[0_0_0_1px_var(--border)]"
      />
    );
  }
  if (clip.kind === "color") {
    const c = parseColor(clip.preview);
    return (
      <span
        className="h-[26px] w-[26px] shrink-0 rounded-[8px] shadow-[inset_0_0_0_1px_var(--border)]"
        style={{ background: c?.css }}
      />
    );
  }
  return <KindTile kind={clip.kind} size={26} />;
}

function RowText({ clip }: { clip: ClipSummary }) {
  const base = "truncate text-[13px] text-fg";
  switch (clip.kind) {
    case "link": {
      const u = parseUrl(clip.preview);
      return (
        <div className={base}>
          <span className="font-medium">{u?.host ?? clip.preview}</span>
          {u?.path && <span className="text-fg-3">{u.path}</span>}
        </div>
      );
    }
    case "code": {
      // First line that says something (skip lone braces / brackets).
      const lines = clip.preview.split("\n").map((l) => l.trim());
      const line = lines.find((l) => /[\p{L}\p{N}]/u.test(l)) ?? lines.find(Boolean) ?? "";
      return (
        <div className="flex min-w-0 items-center gap-2">
          <span className="code min-w-0 truncate text-[12.5px] text-fg">{line.trim()}</span>
          {clip.subkind && (
            <span className="k-code k-tile shrink-0 rounded px-1.5 text-[10px] leading-4 font-semibold">
              {subkindLabel("code", clip.subkind)}
            </span>
          )}
        </div>
      );
    }
    case "image":
      return (
        <div className={base}>
          {clip.subkind === "screenshot" ? "Screenshot" : "Image"}
          {clip.width && clip.height && <span className="text-fg-3"> · {clip.width}×{clip.height}</span>}
        </div>
      );
    case "file": {
      const { name, dir } = splitPath(clip.files[0] ?? clip.preview);
      return (
        <div className={base}>
          <span className="font-medium">{name}</span>
          {clip.files.length > 1 && <span className="text-fg-3"> +{clip.files.length - 1}</span>}
          <span className="text-fg-3"> · {dir}</span>
        </div>
      );
    }
    case "sensitive":
      return (
        <div className={base}>
          <span className="tracking-[0.15em] text-fg-2">••••••••</span>
          <span className="text-fg-3"> · {subkindLabel("sensitive", clip.subkind) ?? "Sensitive"}</span>
        </div>
      );
    case "color":
      return <div className={cx(base, "code text-[12.5px]")}>{clip.preview}</div>;
    default:
      return <div className={base}>{clip.preview.replace(/\s+/g, " ").trim()}</div>;
  }
}
