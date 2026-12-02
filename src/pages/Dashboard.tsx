import { fmtMinutes } from "@/lib/format";
import { useMonth } from "@/lib/persist";
import { Button } from "@/components/ui/button";
import { Card, CardHeader, CardTitle } from "@/components/ui/card";
import { Input, Label } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";
import { MonitorCards, useMonitor, type Issue } from "@/pages/Monitoring";

/** Check-ins, late arrivals and forgotten check-in/out for the month, plus who needs attention. */
export default function DashboardPage({ onOpenMonitoring }: { onOpenMonitoring: () => void }) {
  const open = (i: Issue = "any") => {
    try { localStorage.setItem("monitor.issue", JSON.stringify(i)); } catch { /* ignore */ }
    onOpenMonitoring();
  };
  const [month, setMonth] = useMonth();
  const { r, error } = useMonitor(month);
  const top = (r?.employees ?? []).filter((e) => e.late + e.missing_check_in + e.missing_check_out > 0).slice(0, 10);

  return (
    <div className="space-y-4">
      <div className="flex items-end justify-between">
        <h1 className="text-xl font-semibold">Dashboard</h1>
        <div className="space-y-1"><Label>Month</Label><Input type="month" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} /></div>
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {r && <MonitorCards t={r.totals} onPick={open} />}
      {r && (
        <Card>
          <CardHeader className="flex-row items-center justify-between">
            <CardTitle>Needs attention</CardTitle>
            <Button size="sm" variant="outline" onClick={() => open()}>See all</Button>
          </CardHeader>
          <Table>
            <THead><TR><TH>Employee</TH><TH className="text-right">Late</TH><TH className="text-right">Late time</TH><TH className="text-right">Forgot check-in</TH><TH className="text-right">Forgot check-out</TH></TR></THead>
            <TBody>
              {top.map((e) => (
                <TR key={e.employee_id}>
                  <TD><div className="font-medium">{e.employee_name}</div><div className="text-xs text-muted-foreground">{e.employee_id}{e.department && ` · ${e.department}`}</div></TD>
                  <TD className="text-right">{e.late}</TD>
                  <TD className="text-right">{e.late_minutes ? fmtMinutes(e.late_minutes) : "—"}</TD>
                  <TD className="text-right">{e.missing_check_in}</TD>
                  <TD className="text-right">{e.missing_check_out}</TD>
                </TR>
              ))}
              {top.length === 0 && <TR><TD colSpan={5} className="text-muted-foreground">No late arrivals or missing check-ins this month.</TD></TR>}
            </TBody>
          </Table>
        </Card>
      )}
    </div>
  );
}
