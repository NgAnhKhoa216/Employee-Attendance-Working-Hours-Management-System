import { useEffect, useMemo, useRef, useState } from "react";
import { api, errorText, type Roster, type ShiftTemplate, type User } from "@/lib/api";
import { useMonth } from "@/lib/persist";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input, Label, Select } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";

const COLORS = [
  "bg-sky-100 text-sky-900", "bg-amber-100 text-amber-900", "bg-violet-100 text-violet-900",
  "bg-emerald-100 text-emerald-900", "bg-rose-100 text-rose-900", "bg-lime-100 text-lime-900", "bg-orange-100 text-orange-900",
];
const WEEKDAYS = ["CN", "T2", "T3", "T4", "T5", "T6", "T7"];
const CLEAR = "";
const EMPTY: ShiftTemplate = { id: null, name: "", start_time: "07:00", end_time: "15:00", grace_minutes: 5, is_active: true };

const hhmm = (t: string) => t.slice(0, 5);
const monthDays = (month: string) => {
  const [y, m] = month.split("-").map(Number);
  const n = new Date(y, m, 0).getDate();
  return Array.from({ length: n }, (_, i) => {
    const d = i + 1;
    return { date: `${month}-${String(d).padStart(2, "0")}`, day: d, weekday: new Date(y, m - 1, d).getDay() };
  });
};

/** Shift templates and the monthly roster: who works which shift on which day. */
export default function SchedulePage({ user }: { user: User }) {
  const [templates, setTemplates] = useState<ShiftTemplate[]>([]);
  const [error, setError] = useState<string | null>(null);
  const loadTemplates = () => api.shiftTemplates().then(setTemplates).catch((e) => setError(errorText(e)));
  useEffect(() => { loadTemplates(); }, []);

  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">Shift Schedule</h1>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      <Templates user={user} templates={templates} onSaved={loadTemplates} onError={setError} />
      <RosterGrid user={user} templates={templates} onError={setError} />
    </div>
  );
}

function Templates({ user, templates, onSaved, onError }: {
  user: User; templates: ShiftTemplate[]; onSaved: () => void; onError: (e: string | null) => void;
}) {
  const [form, setForm] = useState<ShiftTemplate>(EMPTY);
  const set = (k: keyof ShiftTemplate, v: string | number | boolean) => setForm({ ...form, [k]: v });
  const save = () =>
    api.saveShiftTemplate(user.id, form).then(() => { setForm(EMPTY); onError(null); onSaved(); }).catch((e) => onError(errorText(e)));
  const overnight = form.end_time <= form.start_time;

  return (
    <Card>
      <CardHeader><CardTitle>Shifts</CardTitle></CardHeader>
      <CardContent className="space-y-3">
        <Table>
          <THead><TR><TH>Shift</TH><TH>Start</TH><TH>End</TH><TH>Allowed lateness</TH><TH>Status</TH><TH /></TR></THead>
          <TBody>
            {templates.length === 0 && <TR><TD colSpan={6} className="text-muted-foreground">No shifts yet. Add one below (for example Ca sáng 07:00 to 15:00).</TD></TR>}
            {templates.map((t, i) => (
              <TR key={t.id}>
                <TD><span className={cn("rounded px-2 py-0.5 text-xs font-medium", COLORS[i % COLORS.length])}>{t.name}</span></TD>
                <TD>{hhmm(t.start_time)}</TD>
                <TD>{hhmm(t.end_time)}{t.end_time <= t.start_time && <span className="text-xs text-muted-foreground"> (next day)</span>}</TD>
                <TD>{t.grace_minutes} min</TD>
                <TD className="text-xs">{t.is_active ? "Active" : "Inactive"}</TD>
                <TD><Button size="sm" variant="outline" onClick={() => setForm({ ...t, start_time: hhmm(t.start_time), end_time: hhmm(t.end_time) })}>Edit</Button></TD>
              </TR>
            ))}
          </TBody>
        </Table>
        <div className="flex flex-wrap items-end gap-3 rounded-md border p-3">
          <div className="space-y-1"><Label>Shift name</Label><Input value={form.name} placeholder="Ca sáng" onChange={(e) => set("name", e.target.value)} /></div>
          <div className="space-y-1"><Label>Start</Label><Input type="time" value={form.start_time} onChange={(e) => set("start_time", e.target.value)} /></div>
          <div className="space-y-1"><Label>End{overnight && " (next day)"}</Label><Input type="time" value={form.end_time} onChange={(e) => set("end_time", e.target.value)} /></div>
          <div className="w-36 space-y-1"><Label>Allowed lateness (min)</Label><Input type="number" min={0} max={240} value={form.grace_minutes} onChange={(e) => set("grace_minutes", Number(e.target.value))} /></div>
          <label className="flex items-center gap-2 pb-2 text-sm"><input type="checkbox" checked={form.is_active} onChange={(e) => set("is_active", e.target.checked)} /> Active</label>
          <Button onClick={save} disabled={!form.name.trim()}>{form.id ? "Save changes" : "Add shift"}</Button>
          {form.id && <Button variant="outline" onClick={() => setForm(EMPTY)}>Cancel</Button>}
        </div>
      </CardContent>
    </Card>
  );
}

function RosterGrid({ user, templates, onError }: { user: User; templates: ShiftTemplate[]; onError: (e: string | null) => void }) {
  const [month, setMonth] = useMonth();
  const [roster, setRoster] = useState<Roster | null>(null);
  const [brush, setBrush] = useState<string>(CLEAR);
  const [search, setSearch] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [bulk, setBulk] = useState({ from: "", to: "", weekdays: [1, 2, 3, 4, 5, 6, 0] });
  const painting = useRef<Map<string, Set<string>> | null>(null);

  const load = () => api.shiftRoster(month).then(setRoster).catch((e) => onError(errorText(e)));
  useEffect(() => { load(); }, [month]);
  useEffect(() => { if (!brush && templates.some((t) => t.is_active)) setBrush(templates.find((t) => t.is_active)!.id!); }, [templates]);

  const days = useMemo(() => monthDays(month), [month]);
  const color = useMemo(() => new Map(templates.map((t, i) => [t.id!, { t, cls: COLORS[i % COLORS.length] }])), [templates]);
  const cells = useMemo(() => new Map(roster?.assignments.map((a) => [`${a.employee_id}|${a.work_date}`, a.template_id])), [roster]);
  const employees = (roster?.employees ?? []).filter((e) => {
    const q = search.trim().toLowerCase();
    return !q || `${e.employee_id} ${e.full_name} ${e.department ?? ""} ${e.workplace ?? ""}`.toLowerCase().includes(q);
  });

  const send = (byEmployee: Map<string, Set<string>>) => {
    const tpl = brush || null;
    Promise.all([...byEmployee].map(([emp, dates]) => api.assignShifts(user.id, [emp], [...dates], tpl)))
      .then(() => onError(null))
      .catch((e) => onError(errorText(e)))
      .finally(load);
  };
  // Paint locally while dragging, save once on mouse-up.
  const paint = (emp: string, date: string) => {
    const p = painting.current;
    if (!p || !roster) return;
    if (!p.has(emp)) p.set(emp, new Set());
    p.get(emp)!.add(date);
    const others = roster.assignments.filter((a) => !(a.employee_id === emp && a.work_date === date));
    setRoster({ ...roster, assignments: brush ? [...others, { employee_id: emp, work_date: date, template_id: brush }] : others });
  };
  useEffect(() => {
    const up = () => { if (painting.current?.size) send(painting.current); painting.current = null; };
    window.addEventListener("mouseup", up);
    return () => window.removeEventListener("mouseup", up);
  });

  const applyBulk = () => {
    const dates = days
      .filter((d) => (!bulk.from || d.date >= bulk.from) && (!bulk.to || d.date <= bulk.to) && bulk.weekdays.includes(d.weekday))
      .map((d) => d.date);
    if (!picked.size || !dates.length) return onError("Pick at least one employee (tick the boxes) and one day.");
    api.assignShifts(user.id, [...picked], dates, brush || null).then(() => onError(null)).catch((e) => onError(errorText(e))).finally(load);
  };
  const [weekStart, setWeekStart] = useState("");
  const copyWeek = () => {
    if (!weekStart) return onError("Pick the first day of the week to fill.");
    api.copyPreviousWeek(user.id, weekStart, picked.size ? [...picked] : null)
      .then(() => onError(null)).catch((e) => onError(errorText(e))).finally(load);
  };
  const toggle = (id: string) => setPicked((s) => { const n = new Set(s); n.has(id) ? n.delete(id) : n.add(id); return n; });

  return (
    <Card>
      <CardHeader><CardTitle>Monthly roster</CardTitle></CardHeader>
      <CardContent className="space-y-3">
        <div className="flex flex-wrap items-end gap-3">
          <div className="space-y-1"><Label>Month</Label><Input type="month" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} /></div>
          <div className="space-y-1"><Label>Shift to paint</Label>
            <Select value={brush} onChange={(e) => setBrush(e.target.value)}>
              {templates.filter((t) => t.is_active).map((t) => <option key={t.id} value={t.id!}>{t.name} ({hhmm(t.start_time)}-{hhmm(t.end_time)})</option>)}
              <option value={CLEAR}>Clear (no shift)</option>
            </Select>
          </div>
          <div className="space-y-1"><Label>Find employee</Label><Input value={search} placeholder="Name, ID, department" onChange={(e) => setSearch(e.target.value)} /></div>
          <p className="pb-2 text-xs text-muted-foreground">Click or drag across cells to set the shift. Use the boxes plus "Apply to ticked" to fill many days at once.</p>
        </div>
        <div className="flex flex-wrap items-end gap-3 rounded-md border p-3">
          <div className="space-y-1"><Label>From</Label><Input type="date" value={bulk.from} min={days[0]?.date} max={days.at(-1)?.date} onChange={(e) => setBulk({ ...bulk, from: e.target.value })} /></div>
          <div className="space-y-1"><Label>To</Label><Input type="date" value={bulk.to} min={days[0]?.date} max={days.at(-1)?.date} onChange={(e) => setBulk({ ...bulk, to: e.target.value })} /></div>
          <div className="flex gap-2 pb-2 text-sm">
            {[1, 2, 3, 4, 5, 6, 0].map((w) => (
              <label key={w} className="flex items-center gap-1">
                <input type="checkbox" checked={bulk.weekdays.includes(w)}
                  onChange={(e) => setBulk({ ...bulk, weekdays: e.target.checked ? [...bulk.weekdays, w] : bulk.weekdays.filter((x) => x !== w) })} />
                {WEEKDAYS[w]}
              </label>
            ))}
          </div>
          <Button onClick={applyBulk}>Apply to ticked ({picked.size})</Button>
          <div className="ml-auto flex items-end gap-2 border-l pl-3">
            <div className="space-y-1"><Label>Week starting</Label><Input type="date" value={weekStart} onChange={(e) => setWeekStart(e.target.value)} /></div>
            <Button variant="outline" onClick={copyWeek} title="Copies the shifts of the 7 days before onto this week (ticked employees, or everyone if none ticked)">
              Copy previous week here ({picked.size || "everyone"})
            </Button>
          </div>
        </div>
        <div className="overflow-auto rounded-md border select-none">
          <table className="text-xs">
            <thead className="bg-muted/50">
              <tr>
                <th className="sticky left-0 z-10 bg-muted p-1">
                  <input type="checkbox" title="Tick all shown" checked={employees.length > 0 && employees.every((e) => picked.has(e.employee_id))}
                    onChange={(e) => setPicked(e.target.checked ? new Set(employees.map((x) => x.employee_id)) : new Set())} />
                </th>
                <th className="sticky left-7 z-10 min-w-48 bg-muted p-1 text-left">Employee</th>
                {days.map((d) => (
                  <th key={d.date} className={cn("w-11 min-w-11 p-1 text-center font-normal", d.weekday === 0 && "bg-rose-50")}>
                    <div className="font-medium">{d.day}</div><div className="text-muted-foreground">{WEEKDAYS[d.weekday]}</div>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {employees.map((e) => (
                <tr key={e.employee_id} className="border-t">
                  <td className="sticky left-0 bg-background p-1"><input type="checkbox" checked={picked.has(e.employee_id)} onChange={() => toggle(e.employee_id)} /></td>
                  <td className="sticky left-7 bg-background p-1">
                    <div className="font-medium">{e.full_name}</div>
                    <div className="text-muted-foreground">{e.employee_id}{(e.department ?? e.workplace) && ` · ${e.department ?? e.workplace}`}</div>
                  </td>
                  {days.map((d) => {
                    const c = color.get(cells.get(`${e.employee_id}|${d.date}`) ?? "");
                    return (
                      <td key={d.date}
                        title={c ? `${c.t.name} ${hhmm(c.t.start_time)}-${hhmm(c.t.end_time)}` : "No shift"}
                        className={cn("h-9 cursor-pointer border-l p-0.5 text-center", d.weekday === 0 && !c && "bg-rose-50/60")}
                        onMouseDown={() => { painting.current = new Map(); paint(e.employee_id, d.date); }}
                        onMouseEnter={() => paint(e.employee_id, d.date)}>
                        {c && <div className={cn("truncate rounded px-0.5 py-1", c.cls)}>{c.t.name}</div>}
                      </td>
                    );
                  })}
                </tr>
              ))}
              {roster && employees.length === 0 && (
                <tr><td colSpan={days.length + 2} className="p-3 text-muted-foreground">No employees yet. They appear here after the first Excel import.</td></tr>
              )}
            </tbody>
          </table>
        </div>
      </CardContent>
    </Card>
  );
}
