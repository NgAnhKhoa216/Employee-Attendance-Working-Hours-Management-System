import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { api, errorText, type Dashboard } from "@/lib/api";
import { currentMonth, fmtMinutes, SOURCE_LABEL } from "@/lib/format";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input, Label } from "@/components/ui/input";

export default function DashboardPage({ onOpenReconciliation }: { onOpenReconciliation: () => void }) {
  const [month, setMonth] = useState(currentMonth());
  const [d, setD] = useState<Dashboard | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.dashboard({ month }).then((x) => { setD(x); setError(null); }).catch((e) => setError(errorText(e)));
  }, [month]);

  const r = d?.reconciliation;
  const chart = r
    ? [
        { name: "Matched pairs", value: r.matched_pairs },
        { name: "QR only", value: r.qr_only },
        { name: "CHECKIN only", value: r.checkin_only },
        { name: "Ambiguous", value: r.ambiguous },
        { name: "Approved", value: r.approved },
        { name: "Rejected/unresolved", value: r.rejected_or_unresolved },
      ]
    : [];

  return (
    <div className="space-y-4">
      <div className="flex items-end justify-between">
        <h1 className="text-xl font-semibold">Dashboard</h1>
        <div className="space-y-1"><Label>Reporting month</Label><Input type="month" value={month} onChange={(e) => setMonth(e.target.value)} /></div>
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {d && (
        <>
          {d.has_unapproved && (
            <div className="flex items-center justify-between rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">
              <span className="flex items-center gap-2">
                <AlertTriangle className="h-4 w-4" />
                This period still has {d.pending_approvals.toLocaleString()} unapproved session(s)
                {r!.approved_with_changed_sources > 0 && ` and ${r!.approved_with_changed_sources} approved session(s) whose source data changed`}.
                Working-hour totals below are not final.
              </span>
              <Button size="sm" variant="outline" onClick={onOpenReconciliation}>Review now</Button>
            </div>
          )}
          <div className="grid grid-cols-4 gap-3">
            <Big label="Total imported records" value={d.total_imported_records.toLocaleString()} hint={Object.entries(d.imported_by_type).map(([k, v]) => `${SOURCE_LABEL[k] ?? k}: ${v}`).join(" · ")} />
            <Big label="Total matched candidates" value={d.total_candidates.toLocaleString()} hint="Sessions built from QR / CHECKIN/OUT / work confirmations" />
            <Big label="Total approved sessions" value={d.total_approved_sessions.toLocaleString()} hint="Manager-approved, official" />
            <Big label="Total approved working hours" value={fmtMinutes(d.total_approved_minutes)} hint={d.has_unapproved ? "Partial: approvals outstanding" : "Final for this period"} />
          </div>
          <div className="grid grid-cols-5 gap-3">
            <Small label="Pending approvals" value={d.pending_approvals} />
            <Small label="Approved sessions" value={r!.approved} />
            <Small label="Ambiguous matches" value={r!.ambiguous} />
            <Small label="Records with missing times" value={r!.with_missing_times} />
            <Small label="QR/CHECKIN discrepancies (>15m or location)" value={r!.with_discrepancies} />
          </div>
          <Card>
            <CardHeader><CardTitle>Reconciliation status</CardTitle></CardHeader>
            <CardContent className="h-72">
              <ResponsiveContainer width="100%" height="100%">
                <BarChart data={chart}>
                  <CartesianGrid strokeDasharray="3 3" vertical={false} />
                  <XAxis dataKey="name" fontSize={12} />
                  <YAxis fontSize={12} allowDecimals={false} />
                  <Tooltip />
                  <Bar dataKey="value" fill="hsl(221.2 83.2% 53.3%)" radius={[4, 4, 0, 0]} />
                </BarChart>
              </ResponsiveContainer>
            </CardContent>
          </Card>
        </>
      )}
    </div>
  );
}

function Big({ label, value, hint }: { label: string; value: string; hint: string }) {
  return (
    <Card><CardContent className="pt-4">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="text-3xl font-semibold">{value}</div>
      <div className="mt-1 text-xs text-muted-foreground">{hint}</div>
    </CardContent></Card>
  );
}

function Small({ label, value }: { label: string; value: number }) {
  return (
    <Card><CardContent className="pt-4">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="text-xl font-semibold">{value.toLocaleString()}</div>
    </CardContent></Card>
  );
}
