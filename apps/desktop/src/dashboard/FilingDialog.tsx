import { useEffect, useState } from "react";
import { Modal } from "../components/Modal";
import { Button } from "../components/ui";
import { api, errorMessage } from "../lib/api";
import { useCollections } from "../lib/collections";
import { filingResult, retrySelection, reviewFiling, type FilingRow, type Selection } from "../lib/filing";

export function FilingDialog({ selection, onClose }: {
  selection: Selection[];
  onClose: (filed: string[]) => void;
}) {
  const collections = useCollections();
  const [collection, setCollection] = useState("");
  const [pending, setPending] = useState(selection);
  const [rows, setRows] = useState<FilingRow[]>([]);
  const [filed, setFiled] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    void api.reviewFiling(pending.map(item => item.id)).then(clips => {
      if (active) setRows(reviewFiling(pending, clips));
    }).catch(e => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, [pending]);
  const versions = rows.flatMap(row => row.version ? [row.version] : []);
  const skipped = retrySelection(rows);
  const file = async () => {
    setSaving(true);
    setError("");
    try {
      const done = await api.fileQueue(versions, collection);
      setFiled([...filed, ...done]);
      setRows(filingResult(rows, done));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };
  const close = () => { if (!saving) onClose(filed); };
  return (
    <Modal title="File in a collection" onClose={close}
      subtitle="Collections keep clips past normal cleanup and may share them with approved assistants. Changed, protected and previously filed clips are skipped.">
      <div className="space-y-4 p-5 text-sm text-fg-2">
        <p role="status">{rows.length ? `Filed ${filed.length} · Ready ${versions.length} · Skipped ${skipped.length}` : !error && "Checking clips…"}</p>
        {error && <p role="alert">{error}</p>}
        <ol>
          {rows.map(row => <li key={row.id} className="flex gap-3 border-b border-line py-2">
            <span className="min-w-0 flex-1 truncate">{row.label}</span>
            <span>{row.reason}</span>
          </li>)}
        </ol>
        <div className="flex flex-wrap items-center gap-2">
          {versions.length > 0 && <>
            <select aria-label="Destination collection" className="max-w-full rounded-lg border border-line bg-panel p-2"
              value={collection} onChange={e => setCollection(e.target.value)} disabled={saving}>
              <option value="">Choose collection</option>
              {collections.map(c => <option key={c.id} value={c.id}>{c.name}</option>)}
            </select>
            <Button disabled={saving || !collections.some(c => c.id === collection)} onClick={() => void file()}>
              File {versions.length}
            </Button>
          </>}
          {!versions.length && (skipped.length > 0 || error) && <Button disabled={saving} onClick={() => {
            setError("");
            setRows([]);
            setPending(skipped.length ? skipped : [...pending]);
          }}>Review again</Button>}
          <Button variant="ghost" disabled={saving} onClick={close}>Done</Button>
        </div>
      </div>
    </Modal>
  );
}
