import { useEffect, useState } from "react";
import { IconArrowDown as ArrowDown, IconArrowUp as ArrowUp, IconX as X } from "@tabler/icons-react";
import { Modal } from "../components/Modal";
import { Button, IconButton } from "../components/ui";
import { api, errorMessage } from "../lib/api";
import { canQueue, moveInQueue } from "../lib/queue";
import { useCollections } from "../lib/collections";
import { toast } from "../lib/toast";

interface Props {
  ids: string[];
  onChange: (ids: string[]) => void;
  shortcut: string;
  onClose: () => void;
}

export function QueueDialog({ ids, onChange, shortcut, onClose }: Props) {
  const [separator, setSeparator] = useState("\n");
  const [busy, setBusy] = useState(false);
  const collections = useCollections();
  const [collection, setCollection] = useState("");
  const [versions, setVersions] = useState<[string,number,number][]>([]);
  const [labels, setLabels] = useState(new Map<string, string>());
  useEffect(() => {
    let active = true;
    setVersions([]);
    void Promise.all(ids.map(async (id) => {
      const clip = await api.getClip(id).catch(() => null);
      return [id, clip && canQueue(clip) ? clip : null] as const;
    })).then((items) => { if (active) {
      setLabels(new Map(items.map(([id,c]) => [id,c ? c.preview.slice(0,80) : "Unavailable"])));
      setVersions(items.flatMap(([id,c]) => c && !c.collection_id && !c.pinned ? [[id,c.last_seen_at,c.copy_count] as [string,number,number]] : []));
    } });
    return () => { active = false; };
  }, [ids]);

  const file = async () => {
    setBusy(true);
    try {
      const filed = new Set(await api.fileQueue(versions,collection));
      toast(`Filed ${filed.size} · Skipped ${ids.length-filed.size}. Reopen the queue to review changes.`);
    } catch(e) { toast({message:errorMessage(e),tone:"error"}); }
    finally { setBusy(false); }
  };
  const join = async () => {
    setBusy(true);
    try {
      await api.copyJoined(ids, separator);
      toast("Copied joined text");
      onClose();
    } catch (e) {
      toast({ message: errorMessage(e), tone: "error" });
    } finally {
      setBusy(false);
    }
  };
  const remove = (id: string) => {
    onChange(ids.filter((entry) => entry !== id));
    if (ids.length === 1) onClose();
  };
  return (
    <Modal title="Paste queue" onClose={onClose}
      subtitle={`Focus a destination, open the picker with ${shortcut}, then choose Paste next. If only copied, paste manually and remove that item here.`}>
      <div className="space-y-4 p-5 text-sm text-fg-2">
        <ol>
          {ids.map((id, i) => (
            <li key={id} className="flex items-center gap-1 border-b border-line py-2">
              <span className="w-6 shrink-0 tabular-nums text-fg-3">{i + 1}</span>
              <span className="min-w-0 flex-1 truncate">{labels.get(id) ?? "Loading…"}</span>
              <IconButton label={`Move item ${i + 1} up`} icon={ArrowUp} disabled={busy || i === 0}
                onClick={() => onChange(moveInQueue(ids, i, -1))} />
              <IconButton label={`Move item ${i + 1} down`} icon={ArrowDown} disabled={busy || i + 1 === ids.length}
                onClick={() => onChange(moveInQueue(ids, i, 1))} />
              <IconButton label={`Remove item ${i + 1}`} icon={X} disabled={busy} onClick={() => remove(id)} />
            </li>
          ))}
        </ol>
        {collections.length > 0 && <div className="space-y-2">
          <p>File unassigned items in a collection. This keeps them past normal cleanup and can share them with approved assistants. Changed, protected and previously filed items are skipped.</p>
          <select aria-label="Queue collection" value={collection} onChange={e => setCollection(e.target.value)} disabled={busy}>
            <option value="">Choose collection</option>
            {collections.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
          <Button size="sm" disabled={busy || !collection || !versions.length} onClick={() => void file()}>File up to {versions.length} items</Button>
        </div>}
        <p>Joined text can appear in clipboard history under your normal capture settings. The queue clears on lock or quit.</p>
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="danger" disabled={busy} onClick={() => { onChange([]); onClose(); }}>Clear queue</Button>
          <label className="ml-auto">Separator
            <select className="ml-2 h-8 rounded-lg border border-line bg-panel px-2" value={separator}
              onChange={(e) => setSeparator(e.target.value)}>
              <option value={"\n"}>New line</option>
              <option value={"\n\n"}>Blank line</option>
              <option value=" ">Space</option>
              <option value=", ">Comma</option>
              <option value="">None</option>
            </select>
          </label>
          <Button variant="primary" disabled={busy || !ids.length} onClick={() => void join()}>Copy joined</Button>
        </div>
      </div>
    </Modal>
  );
}
