import { useEffect, useState } from "react";
import { emitTo, listen } from "@tauri-apps/api/event";
import { isTauri } from "./api";
import { completeNext } from "./queue";

// Only the first ID and a revision cross windows. The dashboard owns the
// list and rejects acknowledgements for an older order or cancelled queue.
type Head = { id: string; count: number; revision: string };
const HEAD = "queue-head";
const REQUEST = "queue-request";
const DONE = "queue-done";

export function useQueuePublisher(ids: string[], update: (f: (ids: string[]) => string[]) => void) {
  useEffect(() => {
    if (!isTauri) return;
    const head: Head | null = ids.length ? { id: ids[0], count: ids.length, revision: crypto.randomUUID() } : null;
    let active = true;
    const publish = () => {
      if (active) void emitTo("picker", HEAD, head).catch(() => undefined);
    };
    const requests = listen(REQUEST, publish);
    const confirmations = listen<Head>(DONE, ({ payload }) => {
      if (active && head && payload.revision === head.revision && payload.id === head.id) {
        update((latest) => latest === ids ? completeNext(latest, head.id, "pasted") : latest);
      }
    });
    void Promise.all([requests, confirmations]).then(publish);
    return () => {
      active = false;
      void requests.then((stop) => stop());
      void confirmations.then((stop) => stop());
    };
  }, [ids, update]);
}

export function useQueueHead() {
  const [head, setHead] = useState<Head | null>(null);
  useEffect(() => {
    if (!isTauri) return;
    let active = true;
    const updates = listen<Head | null>(HEAD, ({ payload }) => { if (active) setHead(payload); });
    void updates.then(() => { if (active) void emitTo("main", REQUEST, null); });
    return () => {
      active = false;
      void updates.then((stop) => stop());
    };
  }, []);
  return head;
}

/** Confirmation must reach the dashboard even if paste hid the picker. */
export async function pasteQueueHead(head: Head, paste: () => Promise<"pasted" | "copiedOnly">) {
  const result = await paste();
  if (result === "pasted") await emitTo("main", DONE, head);
  return result;
}
