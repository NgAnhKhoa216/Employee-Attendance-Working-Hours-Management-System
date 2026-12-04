import { fmtMinutes } from "@/lib/format";
import { useMonth } from "@/lib/persist";
import { Button } from "@/components/ui/button";
import { Card, CardHeader, CardTitle } from "@/components/ui/card";
import { Input, Label } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";
import { violations } from "@/lib/api";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { MonitorCards, useMonitor, useThreshold, type Issue } from "@/pages/Monitoring";

/** Check-ins, late arrivals and forgotten check-in/out for the month, plus who needs attention. */
export default function DashboardPage({ onOpenMonitoring }: { onOpenMonitoring: () => void }) {
  const open = (i: Issue = "any") => {
    try { localStorage.setItem("monitor.issue", JSON.stringify(i)); } catch { /* ignore */ }
    onOpenMonitoring();
  };
  const [month, setMonth] = useMonth();
  const { r, error } = useMonitor(month);
  const [threshold] = useThreshold();
  const repeat = (n: number) => threshold > 0 && n >= threshold;
  const top = (r?.employees ?? []).filter((e) => violations(e) > 0).slice(0, 10);

  return (
    <div className="space-y-4">
      <div className="flex items-end justify-between">
        <h1 className="text-xl font-semibold">Tổng quan</h1>
        <div className="space-y-1"><Label>Tháng</Label><Input type="month" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} /></div>
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {r && <MonitorCards t={r.totals} onPick={open} />}
      {r && (
        <Card>
          <CardHeader className="flex-row items-center justify-between">
            <CardTitle>Cần chú ý <span className="text-xs font-normal text-muted-foreground">· tô đỏ = từ {threshold} lần vi phạm trong tháng</span></CardTitle>
            <Button size="sm" variant="outline" onClick={() => open()}>Xem tất cả</Button>
          </CardHeader>
          <Table>
            <THead><TR><TH>Nhân viên</TH><TH className="text-right">Số lần trễ</TH><TH className="text-right">Tổng thời gian trễ</TH><TH className="text-right">Quên check-in</TH><TH className="text-right">Quên check-out</TH></TR></THead>
            <TBody>
              {top.map((e) => (
                <TR key={e.employee_id} className={cn(repeat(violations(e)) && "bg-red-50")}>
                  <TD><div className="font-medium">{e.employee_name} {repeat(violations(e)) && <Badge tone="red">Tái phạm {violations(e)}</Badge>}</div><div className="text-xs text-muted-foreground">{e.employee_id}{e.department && ` · ${e.department}`}</div></TD>
                  <TD className="text-right">{e.late}</TD>
                  <TD className="text-right">{e.late_minutes ? fmtMinutes(e.late_minutes) : "—"}</TD>
                  <TD className="text-right">{e.missing_check_in}</TD>
                  <TD className="text-right">{e.missing_check_out}</TD>
                </TR>
              ))}
              {top.length === 0 && <TR><TD colSpan={5} className="text-muted-foreground">Tháng này không có ai đi trễ hay quên chấm công.</TD></TR>}
            </TBody>
          </Table>
        </Card>
      )}
    </div>
  );
}
