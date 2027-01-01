import { useCallback, useEffect, useRef, useState } from "react";
import { api, errorMessage } from "../lib/api";
import { Button } from "../components/ui";

let nextToken = 0;

/** Explicit, local Windows OCR for one image. Drop results when the preview leaves. */
export function ImageSearch({ id, available }: { id: string; available: boolean }) {
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const active = useRef(0);
  const cancel = useCallback(() => {
    const token = active.current;
    active.current = 0;
    if (token) void api.cancelImageSearch(token).catch(() => undefined);
  }, []);
  const clear = useCallback(() => {
    cancel();
    setBusy(false);
    setText("");
    setQuery("");
    setError("");
  }, [cancel]);

  useEffect(() => {
    const hide = () => { if (document.hidden) clear(); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      cancel();
    };
  }, [cancel, clear]);

  const start = async () => {
    if (active.current) return;
    const token = ++nextToken;
    active.current = token;
    setBusy(true);
    setError("");
    try {
      const result = await api.searchImageText(id, token);
      if (active.current === token) setText(result);
    } catch (e) {
      if (active.current === token) setError(errorMessage(e));
    } finally {
      if (active.current === token) {
        active.current = 0;
        setBusy(false);
      }
    }
  };

  const term = query.trim().toLowerCase();
  const lines = text.split("\n").filter((line) => line.toLowerCase().includes(term));
  return (
    <section className="mx-5 mt-3 rounded-lg border border-line p-3 text-xs text-fg-2">
      <div className="flex items-center justify-between gap-2">
        <span>Windows OCR · {available ? "Local to this preview" : "Full image required"}</span>
        {busy || text ? <Button size="sm" onClick={clear}>{busy ? "Cancel" : "Clear"}</Button>
          : <Button size="sm" disabled={!available} onClick={() => void start()}>Find text in image</Button>}
      </div>
      {error && <p role="alert" className="mt-2 text-danger">{error}</p>}
      {text && <>
        <input aria-label="Find recognized text" type="search" placeholder="Filter recognized lines" value={query}
          className="my-2 w-full rounded border border-line bg-panel p-2" onChange={(e) => setQuery(e.target.value)} />
        <div className="max-h-44 overflow-auto whitespace-pre-wrap break-words select-text">
          {lines.length ? lines.join("\n") : "No matching lines"}
        </div>
      </>}
    </section>
  );
}
