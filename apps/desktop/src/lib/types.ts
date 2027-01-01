// TypeScript mirror of crates/clipd-core/src/model.rs (the JSON contract).
// Keep in sync with that file.

export type Millis = number;

export type Kind =
  | "link"
  | "code"
  | "text"
  | "contact"
  | "color"
  | "file"
  | "image"
  | "sensitive";

export const ALL_KINDS: Kind[] = [
  "link",
  "code",
  "text",
  "contact",
  "color",
  "file",
  "image",
  "sensitive",
];

export interface ClearPreview {
  clearable: number;
  protected: number;
  trashed: number;
  syncable: number;
  keep_pinned: boolean;
  scope: "local_only" | "all_devices";
  revision: string;
}

export interface ClipSummary {
  alias?: string | null;
  match?: { field: "text" | "files" | "source_app" | "alias"; before: string; hit: string; after: string; line?: number | null } | null;
  id: string;
  kind: Kind;
  subkind: string | null;
  /** First ~400 chars (masked clips: "••••••"). Empty for images. */
  preview: string;
  truncated: boolean;
  char_count: number;
  line_count: number;
  files: string[];
  /** Absolute path of the thumbnail PNG (images only). */
  thumb_path: string | null;
  width: number | null;
  height: number | null;
  source_app: string | null;
  device_id: string;
  created_at: Millis;
  last_seen_at: Millis;
  copy_count: number;
  pinned: boolean;
  masked: boolean;
  expires_at: Millis | null;
  /** The user's collection this clip is saved to (kept forever, like pinned). */
  collection_id?: string | null;
  /** Set on clips listed from the Trash (desktop). */
  deleted_at?: Millis;
}

export interface Clip extends ClipSummary {
  text: string | null;
  html: string | null;
  image_path: string | null;
}

export interface ListQuery {
  kind?: Kind | null;
  search?: string | null;
  pinned_only?: boolean;
  /** Only clips saved to this collection. */
  collection_id?: string | null;
  source_app?: string | null;
  /** Only clips first copied on this device. */
  device_id?: string | null;
  from?: Millis | null;
  to?: Millis | null;
  before?: Millis | null;
  /** Tie-breaker for `before`: pass the last row's id too (rows sort by
   *  last_seen_at DESC, id DESC). */
  before_id?: string | null;
  limit?: number | null;
}

export interface Stats {
  total: number;
  by_kind: [Kind, number][];
  pinned: number;
  top_apps: [string, number][];
  /** Clips in the trash. */
  trashed?: number;
  /** (device id, count), biggest first. */
  by_device?: [string, number][];
}

/** A folder the user made for clips. A clip is in at most one. */
export interface Collection {
  id: string;
  name: string;
  /** One emoji, or null. */
  icon: string | null;
  /** Palette key (see lib/collections.ts), or null for the default. */
  color: string | null;
  position: number;
  created_at: Millis;
  /** Clips in it now. */
  count: number;
}

export interface DayCount {
  /** "YYYY-MM-DD", local time. */
  day: string;
  count: number;
}

export type IngestOutcome =
  | { outcome: "stored"; id: string; kind: Kind }
  | { outcome: "bumped"; id: string; kind: Kind }
  | { outcome: "skipped"; reason: string };

// ---- desktop app (src-tauri) types ----

export type ThemePref = "system" | "light" | "dark";

export interface Settings {
  picker_location: "monitor" | "cursor" | "primary";
  favorite_slots?: (string | null)[];
  picker_shortcut: string;
  dashboard_shortcut: string | null;
  theme: ThemePref;
  retention_days: number | null;
  /** Images bigger than this (MB) keep only a thumbnail. 0 = no limit. */
  max_image_mb: number;
  storage_limit_mb:number;
  sensitive_ttl_minutes: number;
  excluded_apps: string[];
  mcp_live_clipboard: boolean;
  /** Strip tracking parameters from copied links before they are stored. */
  clean_links: boolean;
  text_only: boolean;
  ignore_images: boolean;
  ignore_files: boolean;
  text_only_apps: string[];
  keep_copy_dates:boolean;
  fixed_reuse_order: boolean;
  device_only: boolean;
  /** Run the LAN sync hub (changed through syncApi.setEnabled). */
  sync_enabled?: boolean;
  /** Sync hub port (changed through syncApi.setPort). */
  sync_port?: number;
  /** Check GitHub for new versions in the background (desktop). null = not asked yet. */
  auto_update_check?: boolean | null;
  /** Show the tray / menu-bar icon (desktop). Off: open with the hotkeys or by launching again. */
  show_tray_icon?: boolean;
  /** The first-launch welcome card was dismissed (desktop). */
  welcome_seen?: boolean;
  /** Sidebar category order (kind names); missing kinds follow in the default order. */
  kind_order?: string[];
}

export interface CaptureState {
  skip_next?: boolean;
  withheld?: boolean;
  paused: boolean;
  /** Unix ms when capture resumes automatically; null = until resumed. */
  until: Millis | null;
}

export interface SettingsView {
  settings: Settings;
  default_excluded_apps: string[];
  autostart: boolean;
  data_dir: string;
  version: string;
  capture: CaptureState;
  platform: string;
  session_support?: string;
  /** A global hotkey from the settings that couldn't be registered (desktop). */
  hotkey_error?: string | null;
}

// ---- type-aware actions (mirror of clipd_core::transform::Transform) ----

export type Transform =
  | "plain-text"
  | "trim"
  | "upper-case"
  | "lower-case"
  | "title-case"
  | "single-line"
  | "clean-url"
  | "markdown-link"
  | "url-decode"
  | "color-hex"
  | "color-rgb"
  | "color-hsl"
  | "json-pretty"
  | "json-minify"
  | "markdown-code-block"
  | "dedent"
  | "phone-digits"
  | "mailto-link";
