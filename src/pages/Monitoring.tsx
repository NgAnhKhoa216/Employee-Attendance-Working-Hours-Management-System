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
  any: { label: "Mọi vi phạm (chưa có lý do)", test: (d: MonitorDay) => problem(d) && counted(d) },
  late: { label: "Đi trễ", test: (d: MonitorDay) => d.late_minutes != null && counted(d) },
  missing_check_in: { label: "Quên check-in", test: (d: MonitorDay) => d.missing_check_in && counted(d) },
  missing_check_out: { label: "Quên check-out", test: (d: MonitorDay) => d.missing_check_out && counted(d) },
  absent: { label: "Có ca nhưng không chấm công", test: (d: MonitorDay) => d.absent && counted(d) },
  excused: { label: "Đã chấp nhận lý do", test: (d: MonitorDay) => problem(d) && !counted(d) },
  no_shift: { label: "Đi làm nhưng chưa gán ca", test: (d: MonitorDay) => d.no_shift },
  all: { label: "Tất cả các ngày", test: () => true },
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
        {card("Ngày có check-in", t.check_in_days, `${t.scheduled_days.toLocaleString()} ngày có ca`, "", "all")}
        {card("Lượt đi trễ", t.late, `Tổng trễ ${fmtMinutes(t.late_minutes)}`, "text-amber-700", "late")}
        {card("Quên check-in", t.missing_check_in, "Có giờ ra nhưng không có giờ vào", "text-red-700", "missing_check_in")}
        {card("Quên check-out", t.missing_check_out, "Có giờ vào nhưng không có giờ ra", "text-red-700", "missing_check_out")}
      </div>
      {(t.no_shift > 0 || t.absent > 0) && (
        <div className="flex items-center gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">
          <AlertTriangle className="h-4 w-4 shrink-0" />
          <span>
            {t.no_shift > 0 && <>{t.no_shift.toLocaleString()} ngày đi làm chưa được gán ca nên chưa tính được đi trễ. Hãy gán ca ở trang Phân ca. </>}
            {t.absent > 0 && <>{t.absent.toLocaleString()} ngày có ca nhưng không chấm công và không có đơn phép.</>}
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
        <h1 className="text-xl font-semibold">Đi trễ &amp; quên chấm công</h1>
        <div className="flex items-end gap-3">
          <div className="w-44 space-y-1"><Label>Cảnh báo từ (lần/tháng)</Label>
            <Input type="number" min={0} value={threshold} onChange={(e) => setThreshold(Math.max(0, Number(e.target.value)))} /></div>
          <div className="space-y-1"><Label>Tháng</Label><Input type="month" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} /></div>
          <Button variant="outline" onClick={exportXlsx} disabled={!r}><Download className="mr-1 h-4 w-4" /> Xuất Excel</Button>
        </div>
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {r && <MonitorCards t={r.totals} onPick={(i) => { setIssue(i); setEmployee(null); }} />}
      {r && repeatCount > 0 && (
        <button className="flex w-full items-center gap-2 rounded-md border border-red-300 bg-red-50 p-3 text-left text-sm text-red-900" onClick={() => setRepeatOnly(!repeatOnly)}>
          <AlertTriangle className="h-4 w-4 shrink-0" />
          {repeatCount} nhân viên có từ {threshold} lần vi phạm trở lên trong tháng (trễ, quên check-in/out, có ca không chấm công; không tính ngày đã chấp nhận lý do).
          <span className="ml-auto underline">{repeatOnly ? "Hiện tất cả" : "Chỉ hiện những người này"}</span>
        </button>
      )}
      {r && (
        <div className="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-4">
          <Card>
            <div className="p-3"><Input value={search} placeholder="Tìm nhân viên" onChange={(e) => setSearch(e.target.value)} /></div>
            <Table>
              <THead><TR><TH>Nhân viên</TH><TH className="text-right">Trễ</TH><TH className="text-right">Thời gian trễ</TH><TH className="text-right">Quên vào</TH><TH className="text-right">Quên ra</TH><TH className="text-right">Không chấm</TH></TR></THead>
              <TBody>
                {people.map((e) => (
                  <TR key={e.employee_id} className={cn("cursor-pointer", isRepeat(e) && "bg-red-50", employee === e.employee_id && "bg-accent")}
                    onClick={() => setEmployee(employee === e.employee_id ? null : e.employee_id)}>
                    <TD>
                      <div className="font-medium">{e.employee_name} {isRepeat(e) && <Badge tone="red">Tái phạm {violations(e)}</Badge>}</div>
                      <div className="text-xs text-muted-foreground">{e.employee_id}{e.department && ` · ${e.department}`}{e.excused > 0 && ` · ${e.excused} có lý do`}</div>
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
              {employee && <Button size="sm" variant="outline" onClick={() => setEmployee(null)}>Hiện tất cả nhân viên</Button>}
              <span className="ml-auto text-xs text-muted-foreground">{days.length.toLocaleString()} ngày · {r.totals.excused} ngày đã chấp nhận lý do trong tháng</span>
            </div>
            <Table>
              <THead><TR><TH>Ngày</TH><TH>Nhân viên</TH><TH>Ca</TH><TH>Giờ vào</TH><TH>Giờ ra</TH><TH>Vấn đề</TH></TR></THead>
              <TBody>
                {days.map((d) => { const key = `${d.employee_id}|${d.date}`; return (
                  <TR key={key} className={cn(d.excuse_note && "opacity-70")}>
                    <TD className="whitespace-nowrap">{fmtDate(d.date)}</TD>
                    <TD><div className="font-medium">{d.employee_name}</div><div className="text-xs text-muted-foreground">{d.employee_id}</div></TD>
                    <TD className="whitespace-nowrap">{d.shift_name ? <>{d.shift_name} <span className="text-xs text-muted-foreground">{hm(d.shift_start)}-{hm(d.shift_end)}</span></> : <span className="text-muted-foreground">—</span>}</TD>
                    <TD className={cn(d.late_minutes != null && "font-semibold text-amber-700")}>{hm(d.check_in)}</TD>
                    <TD>{hm(d.check_out)}</TD>
                    <TD className="space-x-1">
                      {d.late_minutes != null && <Badge tone="amber">Trễ {fmtMinutes(d.late_minutes).replace(/^0h /, "")}</Badge>}
                      {d.missing_check_in && <Badge tone="red">Quên check-in</Badge>}
                      {d.missing_check_out && <Badge tone="red">Quên check-out</Badge>}
                      {d.absent && <Badge tone="purple">Không chấm công</Badge>}
                      {d.on_leave && <Badge tone="blue">Nghỉ phép</Badge>}
                      {d.no_shift && <Badge tone="gray">Chưa gán ca</Badge>}
                      {d.excuse_note && <Badge tone="green" title={`Người chấp nhận: ${d.excused_by ?? ""}`}>Có lý do: {d.excuse_note}</Badge>}
                      {problem(d) && (editing?.key === key ? (
                        <div className="mt-1 flex gap-1">
                          <Input className="h-8" autoFocus placeholder="Lý do, ví dụ: kẹt xe, quản lý đã xác nhận" value={editing.note}
                            onChange={(e) => setEditing({ key, note: e.target.value })}
                            onKeyDown={(e) => e.key === "Enter" && editing.note.trim() && excuse(d, editing.note)} />
                          <Button size="sm" disabled={!editing.note.trim()} onClick={() => excuse(d, editing.note)}>Lưu</Button>
                          <Button size="sm" variant="outline" onClick={() => setEditing(null)}>Hủy</Button>
                        </div>
                      ) : d.excuse_note ? (
                        <button className="text-xs text-muted-foreground underline" onClick={() => excuse(d, null)}>Bỏ chấp nhận</button>
                      ) : (
                        <button className="text-xs text-primary underline" onClick={() => setEditing({ key, note: "" })}>Chấp nhận lý do</button>
                      ))}
                    </TD>
                  </TR>
                ); })}
                {days.length === 0 && <TR><TD colSpan={6} className="text-muted-foreground">Không có dữ liệu cho bộ lọc này.</TD></TR>}
              </TBody>
            </Table>
          </Card>
        </div>
      )}
    </div>
  );
}
