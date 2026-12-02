import { useEffect, useState } from "react";
import { AlertTriangle, Download } from "lucide-react";
import { save } from "@tauri-apps/plugin-dialog";
import { api, errorText, violations, type MonitorCounts, type MonitorDay, type MonitorReport, type User } from "@/lib/api";
import { fmtDate, fmtMinutes, fmtTs } from "@/lib/format";
import { usePersisted, useMonth } from "@/lib/persist";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input, Label, Select } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";

const problem = (d: MonitorDay) => d.late_minutes != null || d.missing_check_in || d.missing_check_out || d.absent;
const counted = (d: MonitorDay) => !d.excuse_note;
const ISSUES = {
  any: { label: "Any problem (not excused)", test: (d: MonitorDay) => problem(d) && counted(d) },
  late: { label: "Late", test: (d: MonitorDay) => d.late_minutes != null && counted(d) },
  missing_check_in: { label: "Forgot check-in", test: (d: MonitorDay) => d.missing_check_in && counted(d) },
  missing_check_out: { label: "Forgot check-out", test: (d: MonitorDay) => d.missing_check_out && counted(d) },
  absent: { label: "No attendance on a scheduled day", test: (d: MonitorDay) => d.absent && counted(d) },
  excused: { label: "Excused (reason accepted)", test: (d: MonitorDay) => problem(d) && !counted(d) },
  no_shift: { label: "Worked without a shift assigned", test: (d: MonitorDay) => d.no_shift },
  all: { label: "All days", test: () => true },
} as const;
export type Issue = keyof typeof ISSUES;

const hm = (ts: string | null) => (ts ? fmtTs(ts).slice(-5) : "—");

export function useMonitor(month: string) {
  const [r, setR] = useState<MonitorReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const reload = () => api.monitor({ month }).then((x) => { setR(x); setError(null); }).catch((e) => setError(errorText(e)));
  useEffect(() => { reload(); }, [month]);
  return { r, error, setError, reload };
}

/** Violations per month at which an employee is flagged as a repeat offender (saved on this PC). */
export const useThreshold = () => usePersisted("monitor.threshold", 3);

/** Check-ins, late arrivals and forgotten check-in/out for the period. */
export function MonitorCards({ t, onPick }: { t: MonitorCounts; onPick?: (i: Issue) => void }) {
  const card = (label: string, value: number, hint: string, tone: string, issue?: Issue) => (
    <Card className={cn(onPick && issue && "cursor-pointer hover:border-primary")} onClick={() => issue && onPick?.(issue)}>
      <CardContent className="pt-4">
        <div className="text-xs text-muted-foreground">{label}</div>
        <div className={cn("text-3xl font-semibold", tone)}>{value.toLocaleString()}</div>
        <div className="mt-1 text-xs text-muted-foreground">{hint}</div>
      </CardContent>
    </Card>
  );
  return (
    <div className="space-y-3">
      <div className="grid grid-cols-4 gap-3">
        {card("Days checked in", t.check_in_days, `${t.scheduled_days.toLocaleString()} scheduled shift-days`, "", "all")}
        {card("Late arrivals", t.late, `${fmtMinutes(t.late_minutes)} late in total`, "text-amber-700", "late")}
        {card("Forgot check-in", t.missing_check_in, "Has a check-out but no check-in", "text-red-700", "missing_check_in")}
        {card("Forgot check-out", t.missing_check_out, "Has a check-in but no check-out", "text-red-700", "missing_check_out")}
      </div>
      {(t.no_shift > 0 || t.absent > 0) && (
        <div className="flex items-center gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">
          <AlertTriangle className="h-4 w-4 shrink-0" />
          <span>
            {t.no_shift > 0 && <>{t.no_shift.toLocaleString()} worked day(s) have no shift assigned, so lateness can't be checked for them. Assign shifts in Shift Schedule. </>}
            {t.absent > 0 && <>{t.absent.toLocaleString()} scheduled day(s) have no attendance and no leave.</>}
          </span>
        </div>
      )}
    </div>
  );
}

export default function MonitoringPage({ user }: { user: User }) {
  const [month, setMonth] = useMonth();
  const { r, error, setError, reload } = useMonitor(month);
  const [threshold, setThreshold] = useThreshold();
  const [repeatOnly, setRepeatOnly] = useState(false);
  const [editing, setEditing] = useState<{ key: string; note: string } | null>(null);
  const isRepeat = (c: MonitorCounts) => threshold > 0 && violations(c) >= threshold;
  const repeatCount = (r?.employees ?? []).filter(isRepeat).length;

  const excuse = (d: MonitorDay, note: string | null) =>
    api.excuseDay(user.id, d.employee_id, d.date, note).then(() => { setEditing(null); reload(); }).catch((e) => setError(errorText(e)));
  const exportXlsx = async () => {
    const path = await save({ defaultPath: `vi-pham-cham-cong-${month}.xlsx`, filters: [{ name: "Excel", extensions: ["xlsx"] }] });
    if (path) api.exportMonitor({ month }, path).then(() => setError(null)).catch((e) => setError(errorText(e)));
  };
  const [issue, setIssue] = usePersisted<Issue>("monitor.issue", "any");
  const [search, setSearch] = useState("");
  const [employee, setEmployee] = useState<string | null>(null);

  const q = search.trim().toLowerCase();
  const match = (e: { employee_id: string; employee_name: string; department: string | null }) =>
    !q || `${e.employee_id} ${e.employee_name} ${e.department ?? ""}`.toLowerCase().includes(q);
  const days = (r?.days ?? []).filter((d) => ISSUES[issue].test(d) && match(d) && (!employee || d.employee_id === employee));
  const people = (r?.employees ?? []).filter((e) => match(e) && (!repeatOnly || isRepeat(e)));

  return (
    <div className="space-y-4">
      <div className="flex items-end justify-between">
        <h1 className="text-xl font-semibold">Late &amp; Missing Check-ins</h1>
        <div className="flex items-end gap-3">
          <div className="w-44 space-y-1"><Label>Warn at (times/month)</Label>
            <Input type="number" min={0} value={threshold} onChange={(e) => setThreshold(Math.max(0, Number(e.target.value)))} /></div>
          <div className="space-y-1"><Label>Month</Label><Input type="month" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} /></div>
          <Button variant="outline" onClick={exportXlsx} disabled={!r}><Download className="mr-1 h-4 w-4" /> Export Excel</Button>
        </div>
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {r && <MonitorCards t={r.totals} onPick={(i) => { setIssue(i); setEmployee(null); }} />}
      {r && repeatCount > 0 && (
        <button className="flex w-full items-center gap-2 rounded-md border border-red-300 bg-red-50 p-3 text-left text-sm text-red-900" onClick={() => setRepeatOnly(!repeatOnly)}>
          <AlertTriangle className="h-4 w-4 shrink-0" />
          {repeatCount} employee(s) have {threshold} or more violations this month (late, forgot check-in/out, no attendance; excused days not counted).
          <span className="ml-auto underline">{repeatOnly ? "Show everyone" : "Show only them"}</span>
        </button>
      )}
      {r && (
        <div className="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-4">
          <Card>
            <div className="p-3"><Input value={search} placeholder="Find employee" onChange={(e) => setSearch(e.target.value)} /></div>
            <Table>
              <THead><TR><TH>Employee</TH><TH className="text-right">Late</TH><TH className="text-right">Late time</TH><TH className="text-right">No in</TH><TH className="text-right">No out</TH><TH className="text-right">Absent</TH></TR></THead>
              <TBody>
                {people.map((e) => (
                  <TR key={e.employee_id} className={cn("cursor-pointer", isRepeat(e) && "bg-red-50", employee === e.employee_id && "bg-accent")}
                    onClick={() => setEmployee(employee === e.employee_id ? null : e.employee_id)}>
                    <TD>
                      <div className="font-medium">{e.employee_name} {isRepeat(e) && <Badge tone="red">Repeat {violations(e)}</Badge>}</div>
                      <div className="text-xs text-muted-foreground">{e.employee_id}{e.department && ` · ${e.department}`}{e.excused > 0 && ` · ${e.excused} excused`}</div>
                    </TD>
                    <TD className={cn("text-right", e.late > 0 && "font-semibold text-amber-700")}>{e.late}</TD>
                    <TD className="text-right text-xs">{e.late_minutes ? fmtMinutes(e.late_minutes) : "—"}</TD>
                    <TD className={cn("text-right", e.missing_check_in > 0 && "font-semibold text-red-700")}>{e.missing_check_in}</TD>
                    <TD className={cn("text-right", e.missing_check_out > 0 && "font-semibold text-red-700")}>{e.missing_check_out}</TD>
                    <TD className="text-right">{e.absent}</TD>
                  </TR>
                ))}
              </TBody>
            </Table>
          </Card>
          <Card>
            <div className="flex items-center gap-3 p-3">
              <Select className="w-72" value={issue} onChange={(e) => setIssue(e.target.value as Issue)}>
                {Object.entries(ISSUES).map(([k, v]) => <option key={k} value={k}>{v.label}</option>)}
              </Select>
              {employee && <Button size="sm" variant="outline" onClick={() => setEmployee(null)}>Show all employees</Button>}
              <span className="ml-auto text-xs text-muted-foreground">{days.length.toLocaleString()} day(s) · {r.totals.excused} excused this month</span>
            </div>
            <Table>
              <THead><TR><TH>Date</TH><TH>Employee</TH><TH>Shift</TH><TH>Check-in</TH><TH>Check-out</TH><TH>Problem</TH></TR></THead>
              <TBody>
                {days.map((d) => { const key = `${d.employee_id}|${d.date}`; return (
                  <TR key={key} className={cn(d.excuse_note && "opacity-70")}>
                    <TD className="whitespace-nowrap">{fmtDate(d.date)}</TD>
                    <TD><div className="font-medium">{d.employee_name}</div><div className="text-xs text-muted-foreground">{d.employee_id}</div></TD>
                    <TD className="whitespace-nowrap">{d.shift_name ? <>{d.shift_name} <span className="text-xs text-muted-foreground">{hm(d.shift_start)}-{hm(d.shift_end)}</span></> : <span className="text-muted-foreground">—</span>}</TD>
                    <TD className={cn(d.late_minutes != null && "font-semibold text-amber-700")}>{hm(d.check_in)}</TD>
                    <TD>{hm(d.check_out)}</TD>
                    <TD className="space-x-1">
                      {d.late_minutes != null && <Badge tone="amber">Late {fmtMinutes(d.late_minutes).replace(/^0h /, "")}</Badge>}
                      {d.missing_check_in && <Badge tone="red">Forgot check-in</Badge>}
                      {d.missing_check_out && <Badge tone="red">Forgot check-out</Badge>}
                      {d.absent && <Badge tone="purple">No attendance</Badge>}
                      {d.on_leave && <Badge tone="blue">Leave</Badge>}
                      {d.no_shift && <Badge tone="gray">No shift</Badge>}
                      {d.excuse_note && <Badge tone="green" title={`Accepted by ${d.excused_by ?? ""}`}>Excused: {d.excuse_note}</Badge>}
                      {problem(d) && (editing?.key === key ? (
                        <div className="mt-1 flex gap-1">
                          <Input className="h-8" autoFocus placeholder="Reason, e.g. traffic, approved by manager" value={editing.note}
                            onChange={(e) => setEditing({ key, note: e.target.value })}
                            onKeyDown={(e) => e.key === "Enter" && editing.note.trim() && excuse(d, editing.note)} />
                          <Button size="sm" disabled={!editing.note.trim()} onClick={() => excuse(d, editing.note)}>Save</Button>
                          <Button size="sm" variant="outline" onClick={() => setEditing(null)}>Cancel</Button>
                        </div>
                      ) : d.excuse_note ? (
                        <button className="text-xs text-muted-foreground underline" onClick={() => excuse(d, null)}>Undo</button>
                      ) : (
                        <button className="text-xs text-primary underline" onClick={() => setEditing({ key, note: "" })}>Excuse</button>
                      ))}
                    </TD>
                  </TR>
                ); })}
                {days.length === 0 && <TR><TD colSpan={6} className="text-muted-foreground">Nothing to show for this filter.</TD></TR>}
              </TBody>
            </Table>
          </Card>
        </div>
      )}
    </div>
  );
}
