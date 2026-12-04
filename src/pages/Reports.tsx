import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { api, errorText, type ReconFilter, type WorkingHoursReport } from "@/lib/api";
import { fmtMinutes, STATUS_LABEL, STATUS_TONE } from "@/lib/format";
import { usePersisted, useMonth } from "@/lib/persist";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input, Label } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";
import type { ReconStatus } from "@/lib/api";

/** Official working hours: approved_attendance only. Unapproved candidates are listed by status, never summed. */
export default function ReportsPage() {
  const [month, setMonth] = useMonth();
  const [saved, setSaved] = usePersisted<ReconFilter>("reports.filter", {});
  const [filter, setFilter] = useState<ReconFilter>({ ...saved, month });
  const [r, setR] = useState<WorkingHoursReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = () => {
    setSaved(filter);
    if (filter.month) setMonth(filter.month);
    return api.workingHours(filter).then((x) => { setR(x); setError(null); }).catch((e) => setError(errorText(e)));
  };
  useEffect(() => { load(); }, []);

  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">Giờ công (chỉ tính phiên đã duyệt)</h1>
      <Card><CardContent className="flex items-end gap-3 pt-4">
        <div className="space-y-1"><Label>Tháng</Label><Input type="month" value={filter.month ?? ""} onChange={(e) => setFilter({ ...filter, month: e.target.value })} /></div>
        <div className="space-y-1"><Label>Bộ phận</Label><Input value={filter.department ?? ""} onChange={(e) => setFilter({ ...filter, department: e.target.value })} /></div>
        <div className="space-y-1"><Label>Nơi làm việc</Label><Input value={filter.workplace ?? ""} onChange={(e) => setFilter({ ...filter, workplace: e.target.value })} /></div>
        <Button onClick={load}>Áp dụng</Button>
      </CardContent></Card>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {r && (
        <>
          {r.has_unapproved && (
            <div className="flex items-center gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">
              <AlertTriangle className="h-4 w-4" />
              {r.unapproved_count.toLocaleString()} phiên trong kỳ này chưa được duyệt. Giờ của các phiên này chưa được tính; tổng giờ chưa phải số cuối cùng.
            </div>
          )}
          <Card>
            <Table>
              <THead><TR><TH>Nhân viên</TH><TH>Bộ phận / nơi làm việc</TH><TH className="text-right">Phiên đã duyệt</TH><TH className="text-right">Giờ đã duyệt</TH><TH>Chưa chính thức</TH></TR></THead>
              <TBody>
                {r.employees.map((e) => (
                  <TR key={e.employee_id}>
                    <TD><div className="font-medium">{e.employee_name}</div><div className="text-xs text-muted-foreground">{e.employee_id}</div></TD>
                    <TD className="text-xs">{e.department ?? e.workplace ?? "—"}</TD>
                    <TD className="text-right">{e.approved_sessions}</TD>
                    <TD className="text-right font-medium">{fmtMinutes(e.approved_minutes)}</TD>
                    <TD className="space-x-1">
                      {Object.entries(e.status_counts).filter(([s]) => s !== "APPROVED").map(([s, n]) => (
                        <Badge key={s} tone={STATUS_TONE[s as ReconStatus]}>{STATUS_LABEL[s] ?? s} {n}</Badge>
                      ))}
                    </TD>
                  </TR>
                ))}
                <TR className="bg-muted/50 font-semibold">
                  <TD colSpan={2}>Tổng (đã duyệt)</TD>
                  <TD className="text-right">{r.total_approved_sessions}</TD>
                  <TD className="text-right">{fmtMinutes(r.total_approved_minutes)}</TD>
                  <TD>{r.has_unapproved ? "Chưa đủ" : "Đã chốt"}</TD>
                </TR>
              </TBody>
            </Table>
          </Card>
        </>
      )}
    </div>
  );
}
