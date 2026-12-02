import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, FileSpreadsheet } from "lucide-react";
import { api, errorText, type ImportPreview, type ImportResult, type User } from "@/lib/api";
import { fmtInstant, SOURCE_LABEL } from "@/lib/format";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Select } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";

const FIELD_LABELS: Record<string, string> = {
  employee_id: "Employee ID *", employee_name: "Employee name", workplace: "Workplace", attendance_date: "Date *",
  weekday: "Weekday", shift: "Shift", check_in: "Check-in *", check_out: "Check-out *",
  check_in_location: "Check-in location", check_out_location: "Check-out location", record_type: "Record type *", reason: "Reason",
};

export default function ImportPage({ user }: { user: User }) {
  const [path, setPath] = useState<string | null>(null);
  const [mapping, setMapping] = useState<Record<string, string>>({});
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const doPreview = async (p: string, m: Record<string, string>) => {
    setBusy(true); setError(null); setResult(null);
    try { setPreview(await api.importPreview(p, m)); } catch (e) { setError(errorText(e)); setPreview(null); } finally { setBusy(false); }
  };
  const pick = async () => {
    const p = await open({ multiple: false, filters: [{ name: "Excel", extensions: ["xlsx", "xls"] }] });
    if (typeof p === "string") { setPath(p); setMapping({}); await doPreview(p, {}); }
  };
  const commit = async () => {
    if (!path) return;
    setBusy(true); setError(null);
    try { setResult(await api.importCommit(path, user.id, mapping)); setPreview(null); } catch (e) { setError(errorText(e)); } finally { setBusy(false); }
  };
  const cancel = () => { setPreview(null); setPath(null); setMapping({}); };

  const headers = Array.from(new Set(preview?.sheets.flatMap((s) => s.headers).filter(Boolean) ?? []));
  const blocked = preview?.sheets.every((s) => s.missing_required.length > 0);

  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">Import Excel attendance log</h1>
      <div className="flex items-center gap-3">
        <Button onClick={pick} disabled={busy}><FileSpreadsheet className="h-4 w-4" />Choose .xlsx / .xls file</Button>
        {path && <span className="text-sm text-muted-foreground">{path}</span>}
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}

      {result && (
        <Card className="border-emerald-300"><CardContent className="pt-4 text-sm">
          Imported {result.raw_records} raw records ({result.error_rows} with errors, kept for audit).
          Candidates: {result.candidates_created} new, {result.candidates_updated} updated, {result.candidates_unchanged} unchanged.
          {result.approved_flagged > 0 && <span className="font-medium text-red-700"> {result.approved_flagged} approved session(s) have changed source data and were flagged for review; their approvals were not changed.</span>}
        </CardContent></Card>
      )}

      {preview && (
        <>
          {preview.previously_imported_at && (
            <div className="flex items-center gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">
              <AlertTriangle className="h-4 w-4" />This exact file was already imported on {fmtInstant(preview.previously_imported_at)}. Importing again keeps both copies; unchanged sessions are not touched.
            </div>
          )}
          <Card>
            <CardHeader><CardTitle>Worksheets and column mapping</CardTitle></CardHeader>
            <CardContent className="space-y-3 text-sm">
              {preview.sheets.map((s) => (
                <div key={s.name}>
                  <span className="font-medium">{s.name}</span>: header row {s.header_row ?? "not found"}
                  {s.missing_required.length > 0 && <Badge tone="red" className="ml-2">missing {s.missing_required.join(", ")} (sheet skipped)</Badge>}
                </div>
              ))}
              <div className="grid grid-cols-4 gap-2">
                {Object.keys(FIELD_LABELS).map((f) => {
                  const auto = preview.sheets.find((s) => s.mapping[f])?.mapping[f] ?? "";
                  return (
                    <label key={f} className="space-y-1 text-xs">
                      <span className="text-muted-foreground">{FIELD_LABELS[f]}</span>
                      <Select value={mapping[f] ?? auto} onChange={(e) => setMapping({ ...mapping, [f]: e.target.value })}>
                        <option value="">— not mapped —</option>
                        {headers.map((h) => <option key={h} value={h}>{h}</option>)}
                      </Select>
                    </label>
                  );
                })}
              </div>
              <Button size="sm" variant="outline" disabled={busy} onClick={() => path && doPreview(path, mapping)}>Re-check with this mapping</Button>
            </CardContent>
          </Card>

          <div className="grid grid-cols-6 gap-3">
            <Card><CardContent className="pt-4"><div className="text-xs text-muted-foreground">Rows</div><div className="text-2xl font-semibold">{preview.total_rows}</div></CardContent></Card>
            {Object.entries(preview.counts_by_type).map(([k, v]) => (
              <Card key={k}><CardContent className="pt-4"><div className="text-xs text-muted-foreground">{SOURCE_LABEL[k] ?? k}</div><div className="text-2xl font-semibold">{v}</div></CardContent></Card>
            ))}
            <Card><CardContent className="pt-4"><div className="text-xs text-muted-foreground">Candidates to review</div><div className="text-2xl font-semibold">{preview.candidate_count}</div></CardContent></Card>
          </div>

          {(preview.error_rows.length > 0 || preview.warning_rows.length > 0) && (
            <Card>
              <CardHeader><CardTitle>Import issues ({preview.error_rows.length} errors, {preview.warning_rows.length} warnings)</CardTitle></CardHeader>
              <Table>
                <THead><TR><TH>Sheet</TH><TH>Row</TH><TH>Employee</TH><TH>Issue</TH></TR></THead>
                <TBody>
                  {[...preview.error_rows.map((r) => ({ ...r, err: true })), ...preview.warning_rows.map((r) => ({ ...r, err: false }))].slice(0, 300).map((r, n) => (
                    <TR key={n}><TD>{r.worksheet}</TD><TD>{r.row_number}</TD><TD>{r.employee_id ?? "—"}</TD>
                      <TD>{r.messages.map((m) => <Badge key={m} tone={r.err ? "red" : "amber"} className="mr-1">{m}</Badge>)}</TD></TR>
                  ))}
                </TBody>
              </Table>
            </Card>
          )}

          <Card>
            <CardHeader><CardTitle>Preview (first {preview.sample_rows.length} rows with data)</CardTitle></CardHeader>
            <Table>
              <THead><TR><TH>Row</TH><TH>Employee</TH><TH>Date</TH><TH>Shift</TH><TH>Check-in</TH><TH>Check-out</TH><TH>Locations</TH><TH>Type</TH></TR></THead>
              <TBody>
                {preview.sample_rows.map((r) => (
                  <TR key={`${r.worksheet}-${r.row_number}`}>
                    <TD className="text-xs">{r.worksheet} #{r.row_number}</TD>
                    <TD>{r.employee_id} {r.employee_name}</TD><TD>{r.attendance_date_raw}</TD><TD>{r.shift_raw}</TD>
                    <TD>{r.check_in_raw ?? "—"}</TD><TD>{r.check_out_raw ?? "—"}</TD>
                    <TD className="text-xs">{r.check_in_location ?? "—"} / {r.check_out_location ?? "—"}</TD>
                    <TD><Badge>{r.record_type_raw ?? r.record_type}</Badge></TD>
                  </TR>
                ))}
              </TBody>
            </Table>
          </Card>

          <div className="flex gap-2">
            <Button onClick={commit} disabled={busy || blocked}>{busy ? "Importing…" : "Confirm import"}</Button>
            <Button variant="outline" onClick={cancel} disabled={busy}>Cancel</Button>
          </div>
        </>
      )}
    </div>
  );
}
