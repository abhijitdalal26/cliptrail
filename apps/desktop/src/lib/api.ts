// Thin API over the Tauri commands in src-tauri/src/commands.rs.
// Outside Tauri (plain `pnpm dev` in a browser) every call is served by an
// in-memory mock so the UI can be developed without the backend.

import type {
  CaptureState,
  ClearPreview,
  Clip,
  ClipSummary,
  Collection,
  DayCount,
  IngestOutcome,
  ListQuery,
  Settings,
  SettingsView,
  Stats,
  Transform,
} from "./types";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type MockModule = typeof import("./mock");
let mockPromise: Promise<MockModule> | null = null;
function mock(): Promise<MockModule> {
  mockPromise ??= import("./mock");
  return mockPromise;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(cmd, args);
  }
  const m = await mock();
  return m.handle(cmd, args ?? {}) as Promise<T>;
}

export interface AiGrant {
  code: string;
  collection: string;
  expires: number;
  save: boolean;
  pin: boolean;
  copy: boolean;
  live: boolean;
}

/** An AI app ClipTrail can connect its MCP server to (src-tauri/src/assistants.rs). */
export interface AiClient {
  id: string;
  name: string;
  installed: boolean;
  connected: boolean;
  /** Last time this app actually started ClipTrail's server (ms). */
  last_used: number | null;
  config_path: string | null;
}

/** Passphrase-lock state of the local key store. */
export interface LockView {
  /** "off" | "locked" | "unlocked" */
  state: string;
  /** Where the keys live (OS keychain, key file, ...). */
  keystore: string;
}

export const api = {
  listClips: (query: ListQuery) => call<ClipSummary[]>("list_clips", { query }),
  favoriteChoices: () => call<ClipSummary[]>("list_clips", {
    query: { pinned_only: true, limit: 50 }, favoriteChoices: true,
  }),
  getClip: (id: string) => call<Clip | null>("get_clip", { id }),
  stats: () => call<Stats>("stats"),
  dayCounts: (from: number, to: number) => call<DayCount[]>("day_counts", { from, to }),
  sourceApps: () => call<string[]>("source_apps"),
  setAlias: (id: string, alias: string | null) => call<void>("set_alias", { id, alias }),
  setPinned: (id: string, pinned: boolean) => call<void>("set_pinned", { id, pinned }),
  listCollections: () => call<Collection[]>("list_collections"),
  createCollection: (name: string, icon: string | null, color: string | null) =>
    call<Collection>("create_collection", { name, icon, color }),
  updateCollection: (id: string, name: string, icon: string | null, color: string | null) =>
    call<Collection>("update_collection", { id, name, icon, color }),
  reorderCollections: (ids: string[]) => call<void>("reorder_collections", { ids }),
  /** Deletes the collection; its clips stay in the history. Returns how many it held. */
  deleteCollection: (id: string) => call<number>("delete_collection", { id }),
  /** Save a clip to a collection (null: take it out). */
  setClipCollection: (id: string, collectionId: string | null) =>
    call<void>("set_clip_collection", { id, collectionId }),
  /** Desktop: moves the clip to the trash. Android: deletes it. */
  deleteClip: (id: string) => call<"trashed" | "deleted" | "missing">("delete_clip", { id }),
  /** Trashed clips, most recently deleted first (desktop). */
  listTrash: (limit: number, before: number | null, beforeId: string | null = null) => call<ClipSummary[]>("list_trash", { limit, before, beforeId }),
  restoreClip: (id: string) => call<boolean>("restore_clip", { id }),
  /** Delete a trashed clip for good. */
  purgeClip: (id: string) => call<void>("purge_clip", { id }),
  emptyTrash: () => call<number>("empty_trash"),
  /** "Save as…" for an image clip (decrypted PNG). Returns the path, or null if cancelled. */
  saveImage: (id: string) => call<string | null>("save_image", { id }),
  clearPreview: (keepPinned: boolean, everywhere: boolean) =>
    call<ClearPreview>("clear_count", { keepPinned, everywhere }),
  clearHistory: (preview: ClearPreview) => call<number>("clear_history", { preview }),
  /** With `transform`, the transformed text is written as plain text. */
  copyJoined: (ids: string[], separator: string) => call<void>("copy_joined", { ids, separator }),
  copyClip: (id: string, plain: boolean, transform?: Transform, previewOnly = false) =>
    call<void>("copy_clip", { id, plain, transform: transform ?? null, previewOnly }),
  pickerFormat: (change?: [string,boolean]) => call<[string,boolean] | null>("picker_format",{change}),
  pasteClip: (id: string, plain: boolean, transform?: Transform, originalFormat = false) =>
    call<"pasted" | "copiedOnly">("paste_clip", { id, plain, originalFormat, transform: transform ?? null }),
  /** The clip's text run through a transform (for previews). */
  transformClip: (id: string, transform: Transform) => call<string>("transform_clip", { id, transform }),
  /** Transforms that make sense for this clip and would change it. */
  clipActions: (id: string) => call<Transform[]>("clip_actions", { id }),
  hidePicker: () => call<void>("hide_picker"),
  showDashboard: () => call<void>("show_dashboard"),
  openUrl: (url: string) => call<void>("open_url", { url }),
  revealPath: (path: string) => call<void>("reveal_path", { path }),
  openDataDir: () => call<void>("open_data_dir"),
  getAutostart: () => call<boolean>("get_autostart"),
  /** Settings → AI assistants (desktop). */
  aiSession: () => call<AiGrant | null>("ai_session"),
  aiAuthorize: (grant: AiGrant | null) => call<AiGrant | null>("ai_authorize", { grant }),
  aiClients: () => call<AiClient[]>("ai_clients"),
  aiConnect: (id: string) => call<AiClient[]>("ai_connect", { id }),
  aiDisconnect: (id: string) => call<AiClient[]>("ai_disconnect", { id }),
  aiConnectAll: () => call<AiClient[]>("ai_connect_all"),
  aiDisconnectAll: () => call<AiClient[]>("ai_disconnect_all"),
  aiConfigSnippet: () => call<string>("ai_config_snippet"),
  setAutostart: (enabled: boolean) => call<void>("set_autostart", { enabled }),
  /** Quit the app (desktop); the way out when the tray icon is hidden. */
  quitApp: () => call<void>("quit_app"),
  reviewFiling: (ids: string[]) => call<ClipSummary[]>("review_filing", { ids }),
  fileQueue: (items: [string, number, number][], collection: string) => call<string[]>("file_queue", { items, collection }),
  localDeadline: (id:string,seen:number,deadline:number|null) => call<void>("local_deadline",{id,seen,deadline}),
  privateSession: (enabled?:boolean) => call<boolean>("private_session",{enabled}),
  sessionActivity: () => call<void>("session_activity"),
  inbox: (expanded:boolean,enabled?:boolean,action?:[string,boolean]) => call<[boolean,[string,string][]]>("phone_inbox",{expanded,enabled,action}),
  storageUsage: () => call<[number,number,number,number,number]>("storage_usage"),
  copyDates: (id:string) => call<number[]>("copy_dates",{id}),
  previewCapture: (source: string, format: string) => call<string>("preview_capture", {source, format}),
  copyTable: (id: string, revision: number) => call<void>("copy_table", { id, revision }),
  localLabels: (id: string, seen: number, edit?: [string, boolean]) =>
    call<string[]>("local_labels", { id, seen, edit }),
  savedSearches: (name?: string, expression?: string) => call<[string,string][]>("saved_searches", { name, expression }),
  copyDraft: (id: string, original: string, revision: number, draft: string) => call<void>("copy_draft", { id, original, revision, draft }),
  saveDraft: (id: string, original: string, revision: number, draft: string) => call<void>("save_draft", { id, original, revision, draft }),
  skipNext: (armed: boolean) => call<void>("skip_next_copy", { armed }),
  captureState: () => call<CaptureState>("capture_state"),
  /** minutes = null: until resumed. */
  pauseCapture: (minutes: number | null) => call<void>("pause_capture", { minutes }),
  resumeCapture: () => call<void>("resume_capture"),
  /** macOS: whether paste-back may post synthetic input (Accessibility). */
  accessibilityState: () => call<boolean>("accessibility_state"),
  /** macOS: deep-link to System Settings → Privacy & Security → Accessibility. */
  openAccessibilitySettings: () => call<void>("open_accessibility_settings"),
  /** True when a native backdrop (Mica/acrylic) is applied to this window. */
  windowEffects: () => call<boolean>("window_effects"),
  /** `panel` (Android): the bars sit over a panel-coloured screen (the clip view). Ignored on desktop. */
  setWindowTheme: (dark: boolean, panel = false) => call<void>("set_window_theme", { dark, panel }),
  /** Release the global hotkeys while Settings records a new one (desktop). */
  suspendHotkeys: (suspended: boolean) => call<void>("suspend_hotkeys", { suspended }),
  searchImageText: (id: string, token: number) => call<string>("search_image_text", { id, token }),
  cancelImageSearch: (token: number) => call<void>("cancel_image_search", { token }),
  retryWatcher: () => call<void>("retry_watcher"),
  backendStatus: () => call<string | null>("backend_status"),
  /** Passphrase lock on the local keys (desktop). */
  lockStatus: () => call<LockView>("lock_status"),
  lockUnlock: (passphrase: string) => call<void>("lock_unlock", { passphrase }),
  lockEnable: (passphrase: string) => call<void>("lock_enable", { passphrase }),
  lockChange: (current: string, newPassphrase: string) =>
    call<void>("lock_change", { current, new: newPassphrase }),
  lockDisable: (passphrase: string) => call<void>("lock_disable", { passphrase }),
  getSettings: () => call<SettingsView>("get_settings"),
  updateSettings: (settings: Partial<Settings>) => call<SettingsView>("update_settings", { settings }),
};

export type Unlisten = () => void;

/** Subscribe to a backend event. Works in mock mode too. */
export function listen<T>(event: string, cb: (payload: T) => void): Unlisten {
  let un: Unlisten | null = null;
  let cancelled = false;
  if (isTauri) {
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<T>(event, (e) => cb(e.payload)).then((u) => {
        if (cancelled) u();
        else un = u;
      }),
    );
  } else {
    void mock().then((m) => {
      if (!cancelled) un = m.subscribe(event, cb as (p: unknown) => void);
    });
  }
  return () => {
    cancelled = true;
    un?.();
  };
}

/** Any change to the clip set: new copy, bump, pin, delete, prune. */
export function onClipsChanged(cb: (o: IngestOutcome | null) => void): Unlisten {
  const a = listen<IngestOutcome>("clips-changed", cb);
  const b = listen<null>("clips-updated", () => cb(null));
  return () => {
    a();
    b();
  };
}

/** Broadcast to every window (e.g. theme sync between dashboard and picker). */
export async function emitAll(event: string, payload: unknown): Promise<void> {
  if (isTauri) {
    const { emit } = await import("@tauri-apps/api/event");
    await emit(event, payload);
  } else {
    (await mock()).publish(event, payload);
  }
}

/** Stored images are encrypted on disk; the app's `clipimg` protocol
 * (src-tauri/src/imageproto.rs) decrypts them for the webview. */
const IMAGE_SCHEME = "clipimg";

/** Copied files (images, videos) are previewed from where they live through
 * the `clipfile` protocol (src-tauri/src/fileproto.rs). */
const FILE_SCHEME = "clipfile";

let convertFileSrc: ((p: string, scheme: string) => string) | null = null;
let convert: ((p: string) => string) | null = null;
if (isTauri) {
  void import("@tauri-apps/api/core").then((m) => {
    convertFileSrc = m.convertFileSrc;
    convert = (p) => m.convertFileSrc(p, IMAGE_SCHEME);
  });
}

function schemeUrl(path: string, scheme: string): string {
  if (convertFileSrc) return convertFileSrc(path, scheme);
  const enc = encodeURIComponent(path);
  return /Windows|Android/.test(navigator.userAgent)
    ? `http://${scheme}.localhost/${enc}`
    : `${scheme}://localhost/${enc}`;
}

/** URL to preview a copied file from its real location. */
export function fileUrl(path: string): string {
  return schemeUrl(path, FILE_SCHEME);
}

/** URL for a stored image or thumbnail path, or a mock data URL. */
export function assetUrl(path: string | null | undefined): string | undefined {
  if (!path) return undefined;
  if (path.startsWith("data:") || path.startsWith("http")) return path;
  if (convert) return convert(path);
  // Before the dynamic import settles; build the URL the way Tauri does.
  const enc = encodeURIComponent(path);
  return /Windows|Android/.test(navigator.userAgent)
    ? `http://${IMAGE_SCHEME}.localhost/${enc}`
    : `${IMAGE_SCHEME}://localhost/${enc}`;
}

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return "Something went wrong";
}
