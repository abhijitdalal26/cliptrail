import type { ClipSummary } from "../lib/types";
import { excerptFor } from "../lib/preview";

export function MatchExcerpt({ clip }: { clip: ClipSummary }) {
  const match = excerptFor(clip);
  if (!match) return null;
  const label = match.field === "alias" ? "Favorite name" : match.field === "files" ? "File path" : match.field === "source_app" ? "App"
    : match.line ? `Line ${match.line}` : "Text";
  return (
    <div className="truncate text-[12.5px] text-fg-2">
      <span className="mr-2 text-[11px] font-medium text-fg-3">{label}</span>
      {match.before}
      <mark className="rounded-sm bg-accent-soft text-accent-text">{match.hit}</mark>
      {match.after}
    </div>
  );
}
