import { useState } from "react";
import { IconCalendarWeek as CalendarDays } from "@tabler/icons-react";
import { dayKey } from "../lib/format";
import { dateBounds } from "../dashboard/navigation";
import { Modal } from "./Modal";
import { Button } from "./ui";

export interface DateFilter {
  start: string;
  end: string;
}

function label({ start, end }: DateFilter) {
  return start === end ? end : start ? `${start} – ${end}` : `${end} and earlier`;
}

interface Props {
  value: DateFilter | null;
  onChange: (value: DateFilter | null) => void;
}

export function DateFilterButton({ value, onChange }: Props) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" icon={CalendarDays} aria-label="Filter by date last copied" aria-pressed={!!value}
        title={value ? label(value) : "Filter by date last copied"}
        className={value ? "shrink-0 text-accent-text" : "shrink-0"} onClick={() => setOpen(true)}>
        {value ? label(value) : "Date"}
      </Button>
      {open && <DateDialog value={value} onChange={onChange} close={() => setOpen(false)} />}
    </>
  );
}

function DateDialog({ value, onChange, close }: Props & { close: () => void }) {
  const [mode, setMode] = useState(!value || value.start === value.end ? "day" : value.start ? "range" : "earlier");
  const [end, setEnd] = useState(value?.end ?? dayKey(Date.now()));
  const [start, setStart] = useState(value?.start || end);
  const next = { start: mode === "day" ? end : mode === "earlier" ? "" : start, end };
  const valid = (mode !== "range" || !!start) && !!dateBounds(next.start, end);
  const field = "mt-1 h-10 w-full rounded-lg border border-line bg-panel px-3 text-sm text-fg";
  return (
    <Modal width={400} title="Last copied" subtitle="Dates use local time, including both ends of a range." onClose={close}>
      <form className="grid gap-4 p-5 text-sm text-fg-2" onSubmit={(event) => {
        event.preventDefault();
        if (valid) { onChange(next); close(); }
      }}>
        <label>Show clips from
          <select value={mode} onChange={(e) => setMode(e.target.value)} className={field}>
            <option value="day">One day</option>
            <option value="earlier">A day and earlier</option>
            <option value="range">A date range</option>
          </select>
        </label>
        {mode === "range" && <label>First day
          <input type="date" required className={field} value={start} onChange={(e) => setStart(e.target.value)} />
        </label>}
        <label>{mode === "range" ? "Last day" : "Day"}
          <input type="date" required className={field} value={end} onChange={(e) => setEnd(e.target.value)} />
        </label>
        {!valid && <p role="alert">Enter valid dates in chronological order.</p>}
        <div className="flex justify-between">
          <Button type="button" onClick={() => { onChange(null); close(); }}>Clear dates</Button>
          <Button variant="primary" type="submit" disabled={!valid}>Apply</Button>
        </div>
      </form>
    </Modal>
  );
}
