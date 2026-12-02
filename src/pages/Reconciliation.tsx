import { useEffect, useMemo, useState } from "react";
import { AlertTriangle, CheckCircle2, History, X } from "lucide-react";
import {
  api, errorText, type ApprovalRequest, type Comparison, type FieldChoice, type ReconDetail, type ReconFilter,
  type ReconItem, type ReconSummary, type SourceView, type User,
} from "@/lib/api";
import {
  currentMonth, fmtDate, fmtInstant, fmtDiff, fmtMinutes, fmtTs, METHOD_LABEL, SOURCE_LABEL, STATUSES, STATUS_TONE, toLocalInput,
} from "@/lib/format";
import { usePersisted, useMonth } from "@/lib/persist";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input, Label, Select, Textarea } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";

const PAGE_SIZE = 100;
const WARN_MIN = 15;
const ALERT_MIN = 60;

export default function ReconciliationPage({ user }: { user: User }) {
  const [month, setMonth] = useMonth();
  const [saved, setSaved] = usePersisted<ReconFilter>("recon.filter", {});
  const [filter, setFilter] = useState<ReconFilter>({ ...saved, month });
  const [applied, setApplied] = useState<ReconFilter>(filter);
  useEffect(() => { setSaved(applied); if (applied.month) setMonth(applied.month); }, [applied]);
  const [items, setItems] = useState<ReconItem[]>([]);
  const [summary, setSummary] = useState<ReconSummary | null>(null);
  const [page, setPage] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const load = (f = applied) => {
    setLoading(true);
    api
      .reconList(f)
      .then((r) => { setItems(r.items); setSummary(r.summary); setError(null); })
      .catch((e) => setError(errorText(e)))
      .finally(() => setLoading(false));
  };
  useEffect(() => { load(applied); setPage(0); }, [applied]);

  const set = (k: keyof ReconFilter) => (e: { target: { value: string } }) =>
    setFilter((f) => ({ ...f, [k]: e.target.value || undefined }));
  const pageItems = items.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);

  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">Attendance Reconciliation</h1>

      <Card>
        <CardContent className="grid grid-cols-6 gap-3 pt-4">
          <Field label="Month"><Input type="month" value={filter.month ?? ""} onChange={set("month")} /></Field>
          <Field label="From"><Input type="date" value={filter.date_from ?? ""} onChange={set("date_from")} /></Field>
          <Field label="To"><Input type="date" value={filter.date_to ?? ""} onChange={set("date_to")} /></Field>
          <Field label="Employee ID"><Input value={filter.employee_id ?? ""} onChange={set("employee_id")} /></Field>
          <Field label="Employee name"><Input value={filter.employee_name ?? ""} onChange={set("employee_name")} /></Field>
          <Field label="Department"><Input value={filter.department ?? ""} onChange={set("department")} /></Field>
          <Field label="Workplace"><Input value={filter.workplace ?? ""} onChange={set("workplace")} /></Field>
          <Field label="Shift"><Input placeholder="Ca 1" value={filter.shift ?? ""} onChange={set("shift")} /></Field>
          <Field label="Status">
            <Select value={filter.status ?? ""} onChange={set("status")}>
              <option value="">All</option>
              {STATUSES.map((s) => <option key={s}>{s}</option>)}
            </Select>
          </Field>
          <Field label="Record type">
            <Select value={filter.record_type ?? ""} onChange={set("record_type")}>
              <option value="">All</option>
              {["QR", "CHECKIN_OUT", "WORK_CONFIRMATION", "UNCLASSIFIED"].map((s) => <option key={s} value={s}>{SOURCE_LABEL[s]}</option>)}
            </Select>
          </Field>
          <div className="col-span-2 flex items-end gap-2">
            <Button onClick={() => setApplied(filter)} disabled={loading}>{loading ? "Loading…" : "Apply"}</Button>
            <Button variant="outline" onClick={() => { const f = { month: currentMonth() }; setFilter(f); setApplied(f); }}>Reset</Button>
          </div>
        </CardContent>
      </Card>

      {error && <ErrorBox text={error} />}

      {summary && (
        <div className="grid grid-cols-4 gap-3 xl:grid-cols-8">
          <Stat label="Requiring review" value={summary.requiring_review} tone="amber" onClick={() => setApplied({ ...applied, status: undefined })} />
          <Stat label="Matched QR + CHECKIN" value={summary.matched_pairs} />
          <Stat label="QR only" value={summary.qr_only} />
          <Stat label="CHECKIN/OUT only" value={summary.checkin_only} />
          <Stat label="Ambiguous" value={summary.ambiguous} tone="purple" onClick={() => setApplied({ ...applied, status: "AMBIGUOUS" })} />
          <Stat label="Approved" value={summary.approved} tone="green" onClick={() => setApplied({ ...applied, status: "APPROVED" })} />
          <Stat label="Rejected / unresolved" value={summary.rejected_or_unresolved} tone="red" />
          <Stat label="Changed after approval" value={summary.approved_with_changed_sources} tone="red" />
        </div>
      )}

      <div className={cn("grid gap-4", selected ? "grid-cols-[minmax(0,1fr)_600px]" : "grid-cols-1")}>
        <Card className="min-w-0">
          <Table>
            <THead>
              <TR>
                <TH>Date</TH><TH>Employee</TH><TH>Shift</TH><TH>Sources</TH>
                <TH>QR in → out</TH><TH>CHECKIN/OUT in → out</TH><TH>Δ in</TH><TH>Δ out</TH><TH>Status</TH>
              </TR>
            </THead>
            <TBody>
              {pageItems.map((i) => {
                const q = i.sources.find((s) => s.is_active && s.source_type === "QR");
                const c = i.sources.find((s) => s.is_active && s.source_type === "CHECKIN_OUT");
                const cmp = i.comparisons[0];
                return (
                  <TR key={i.id} onClick={() => setSelected(i.id)} className={cn("cursor-pointer", selected === i.id && "bg-blue-50")}>
                    <TD className="whitespace-nowrap">{fmtDate(i.attendance_date)}</TD>
                    <TD className="whitespace-nowrap"><div className="font-medium">{i.employee_name}</div><div className="text-xs text-muted-foreground">{i.employee_id}</div></TD>
                    <TD className="whitespace-nowrap">{i.shift}</TD>
                    <TD className="whitespace-nowrap text-xs">{METHOD_LABEL[i.matching_method] ?? i.matching_method}</TD>
                    <TD className="whitespace-nowrap text-xs">{q ? `${fmtTs(q.check_in)} → ${fmtTs(q.check_out)}` : "—"}</TD>
                    <TD className="whitespace-nowrap text-xs">{c ? `${fmtTs(c.check_in)} → ${fmtTs(c.check_out)}` : "—"}</TD>
                    <TD><DiffCell v={cmp?.check_in_diff_minutes} /></TD>
                    <TD><DiffCell v={cmp?.check_out_diff_minutes} /></TD>
                    <TD className="whitespace-nowrap">
                      <Badge tone={STATUS_TONE[i.status]}>{i.status}</Badge>
                      {i.source_changed && <Badge tone="red" className="ml-1" title="Source data changed after approval">changed</Badge>}
                    </TD>
                  </TR>
                );
              })}
              {pageItems.length === 0 && <TR><TD colSpan={9} className="py-8 text-center text-muted-foreground">No records</TD></TR>}
            </TBody>
          </Table>
          {items.length > PAGE_SIZE && (
            <div className="flex items-center justify-end gap-2 p-3 text-xs">
              <Button size="sm" variant="outline" disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
              <span>{page + 1} / {Math.ceil(items.length / PAGE_SIZE)} ({items.length} records)</span>
              <Button size="sm" variant="outline" disabled={(page + 1) * PAGE_SIZE >= items.length} onClick={() => setPage(page + 1)}>Next</Button>
            </div>
          )}
        </Card>
        {selected && (
          <DetailPanel key={selected} id={selected} user={user} onClose={() => setSelected(null)} onChanged={() => load()} />
        )}
      </div>
    </div>
  );
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return <div className="space-y-1"><Label>{label}</Label>{children}</div>;
}

function Stat({ label, value, tone, onClick }: { label: string; value: number; tone?: "amber" | "green" | "red" | "purple"; onClick?: () => void }) {
  const color = { amber: "text-amber-600", green: "text-emerald-600", red: "text-red-600", purple: "text-violet-600" };
  return (
    <Card className={cn(onClick && "cursor-pointer hover:border-primary")} onClick={onClick}>
      <CardContent className="pt-4">
        <div className="text-xs text-muted-foreground">{label}</div>
        <div className={cn("text-2xl font-semibold", tone && color[tone])}>{value.toLocaleString()}</div>
      </CardContent>
    </Card>
  );
}

function ErrorBox({ text }: { text: string }) {
  return <div className="flex items-start gap-2 rounded-md border border-red-200 bg-red-50 p-3 text-sm text-red-800"><AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />{text}</div>;
}

function diffTone(v: number | null | undefined) {
  if (v == null) return "text-muted-foreground";
  const a = Math.abs(v);
  return a > ALERT_MIN ? "font-semibold text-red-600" : a > WARN_MIN ? "font-medium text-amber-600" : "text-emerald-700";
}

function DiffCell({ v }: { v: number | null | undefined }) {
  return <span className={cn("text-xs", diffTone(v))}>{fmtDiff(v)}</span>;
}

function LocCell({ m }: { m: Comparison["check_in_location"] }) {
  const tone = m === "SAME" ? "green" : m === "DIFFERENT" ? "red" : "gray";
  return <Badge tone={tone}>{m === "SAME" ? "Same" : m === "DIFFERENT" ? "Different" : "Missing"}</Badge>;
}

const srcLabel = (s: SourceView) =>
  `${SOURCE_LABEL[s.source_type]} · ${s.worksheet} row ${s.row_number}`;

// ------------------------------------------------------------------------------------------------

function DetailPanel({ id, user, onClose, onChanged }: { id: string; user: User; onClose: () => void; onChanged: () => void }) {
  const [d, setD] = useState<ReconDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [cmpIdx, setCmpIdx] = useState(0);
  const [merge, setMerge] = useState(false);
  const [reason, setReason] = useState("");
  const [note, setNote] = useState("");

  const reload = () => api.reconDetail(id).then(setD).catch((e) => setError(errorText(e)));
  useEffect(() => { reload(); }, [id]);

  if (!d) return <Card className="p-4 text-sm">{error ? <ErrorBox text={error} /> : "Loading…"}</Card>;
  const i = d.item;
  const active = i.sources.filter((s) => s.is_active);
  const count = (t: string) => active.filter((s) => s.source_type === t).length;
  const canReview = user.role === "ADMIN" || user.role === "MANAGER";
  const closed = i.status === "APPROVED" || i.status === "REJECTED";

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
      setMerge(false);
      setReason("");
      await reload();
      onChanged();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const approve = (request: ApprovalRequest) => run(() => api.approve(id, user.id, request));
  const approveSource = (source: "QR" | "CHECKIN_OUT" | "WORK_CONFIRMATION") =>
    approve({ decision: { kind: "APPROVE_SOURCE", source }, manager_note: note || null });

  const cmp = i.comparisons[Math.min(cmpIdx, Math.max(0, i.comparisons.length - 1))];
  const q = cmp ? active.find((s) => s.raw_record_id === cmp.qr_record_id) : active.find((s) => s.source_type === "QR");
  const c = cmp ? active.find((s) => s.raw_record_id === cmp.checkin_record_id) : active.find((s) => s.source_type !== "QR");

  return (
    <Card className="max-h-[calc(100vh-180px)] overflow-auto">
      <CardHeader className="sticky top-0 z-10 border-b bg-card">
        <div className="flex items-start justify-between">
          <div>
            <CardTitle className="text-base">{i.employee_name} <span className="text-muted-foreground">({i.employee_id})</span></CardTitle>
            <div className="mt-1 text-xs text-muted-foreground">
              {fmtDate(i.attendance_date)} · {i.shift} · {METHOD_LABEL[i.matching_method]} · {i.department ?? i.workplace ?? ""}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Badge tone={STATUS_TONE[i.status]}>{i.status}</Badge>
            <Button variant="ghost" size="sm" onClick={onClose}><X className="h-4 w-4" /></Button>
          </div>
        </div>
      </CardHeader>
      <CardContent className="space-y-4 pt-4">
        {i.source_changed && <ErrorBox text="Source data changed in a later import. The approved values below are still official; reopen and approve again to use the new data." />}
        {i.status === "AMBIGUOUS" && <div className="rounded-md bg-violet-50 p-3 text-sm text-violet-800">Several records of the same source exist. Compare the pairings and pick each field with Custom Merge.</div>}
        {i.rejection_reason && <div className="text-sm text-red-700">Rejected: {i.rejection_reason}</div>}
        {error && <ErrorBox text={error} />}

        {i.comparisons.length > 1 && (
          <Field label={`Possible pairings (${i.comparisons.length})`}>
            <Select value={cmpIdx} onChange={(e) => setCmpIdx(Number(e.target.value))}>
              {i.comparisons.map((x, n) => {
                const a = active.find((s) => s.raw_record_id === x.qr_record_id)!;
                const b = active.find((s) => s.raw_record_id === x.checkin_record_id)!;
                return <option key={n} value={n}>{srcLabel(a)} ↔ {srcLabel(b)}</option>;
              })}
            </Select>
          </Field>
        )}

        <Table className="border">
          <THead><TR><TH>Field</TH><TH>{q ? SOURCE_LABEL[q.source_type] : "QR"}</TH><TH>{c ? SOURCE_LABEL[c.source_type] : "CHECKIN/OUT"}</TH><TH>Difference</TH></TR></THead>
          <TBody>
            <TR><TD>Check-in</TD><TD>{fmtTs(q?.check_in)}</TD><TD>{fmtTs(c?.check_in)}</TD><TD><DiffCell v={cmp?.check_in_diff_minutes} /></TD></TR>
            <TR><TD>Check-out</TD><TD>{fmtTs(q?.check_out)}</TD><TD>{fmtTs(c?.check_out)}</TD><TD><DiffCell v={cmp?.check_out_diff_minutes} /></TD></TR>
            <TR><TD>Check-in location</TD><TD>{q?.check_in_location ?? "—"}</TD><TD>{c?.check_in_location ?? "—"}</TD><TD>{cmp ? <LocCell m={cmp.check_in_location} /> : "—"}</TD></TR>
            <TR><TD>Check-out location</TD><TD>{q?.check_out_location ?? "—"}</TD><TD>{c?.check_out_location ?? "—"}</TD><TD>{cmp ? <LocCell m={cmp.check_out_location} /> : "—"}</TD></TR>
            <TR><TD>Duration</TD><TD>{fmtMinutes(q?.duration_minutes)}</TD><TD>{fmtMinutes(c?.duration_minutes)}</TD><TD><DiffCell v={cmp?.duration_diff_minutes} /></TD></TR>
          </TBody>
        </Table>

        <section>
          <h4 className="mb-1 text-xs font-semibold uppercase text-muted-foreground">Source records (original, read-only)</h4>
          <div className="space-y-1">
            {i.sources.map((s) => (
              <div key={s.raw_record_id} className={cn("rounded border px-2 py-1 text-xs", !s.is_active && "bg-muted/60 text-muted-foreground line-through decoration-slate-300")}>
                <div className="flex justify-between">
                  <span className="font-medium">{srcLabel(s)}{s.record_type_raw && s.record_type_raw !== SOURCE_LABEL[s.source_type] ? ` (${s.record_type_raw})` : ""}</span>
                  <span>
                    {s.is_selected && <Badge tone="green">selected</Badge>}
                    {!s.is_active && <Badge tone="gray" className="no-underline">superseded by re-import</Badge>}
                  </span>
                </div>
                <div>Vào: {s.check_in_raw ?? "—"} @ {s.check_in_location ?? "—"} · Ra: {s.check_out_raw ?? "—"} @ {s.check_out_location ?? "—"}</div>
                {s.reason && <div className="whitespace-pre-line">Lý do: {s.reason}</div>}
              </div>
            ))}
          </div>
        </section>

        {canReview && (
          <section className="space-y-2 rounded-md border p-3">
            <h4 className="text-xs font-semibold uppercase text-muted-foreground">Manager actions</h4>
            {!closed ? (
              <>
                <Textarea placeholder="Manager note (optional)" value={note} onChange={(e) => setNote(e.target.value)} />
                <div className="flex flex-wrap gap-2">
                  {i.session_kind === "ATTENDANCE" ? (
                    <>
                      <Button size="sm" disabled={busy || count("QR") !== 1} title={count("QR") > 1 ? "Several QR records: use Custom Merge" : ""} onClick={() => approveSource("QR")}>Approve QR</Button>
                      <Button size="sm" disabled={busy || count("CHECKIN_OUT") !== 1} title={count("CHECKIN_OUT") > 1 ? "Several CHECKIN/OUT records: use Custom Merge" : ""} onClick={() => approveSource("CHECKIN_OUT")}>Approve CHECKIN/OUT</Button>
                    </>
                  ) : i.session_kind === "WORK_CONFIRMATION" ? (
                    <Button size="sm" disabled={busy} onClick={() => approveSource("WORK_CONFIRMATION")}>Approve work confirmation</Button>
                  ) : null}
                  <Button size="sm" variant="secondary" disabled={busy} onClick={() => setMerge(!merge)}>Custom Merge</Button>
                  <Button size="sm" variant="outline" disabled={busy} onClick={() => run(() => api.keepPending(id, user.id, note || undefined))}>Keep Pending</Button>
                </div>
                {merge && <MergeForm sources={active} busy={busy} note={note} onSubmit={approve} />}
                <div className="flex gap-2 pt-2">
                  <Input placeholder="Reason (required to mark invalid)" value={reason} onChange={(e) => setReason(e.target.value)} />
                  <Button size="sm" variant="destructive" disabled={busy || !reason.trim()} onClick={() => run(() => api.reject(id, user.id, reason))}>Mark as Invalid</Button>
                </div>
              </>
            ) : (
              <div className="flex gap-2">
                <Input placeholder="Reason for reopening (required)" value={reason} onChange={(e) => setReason(e.target.value)} />
                <Button size="sm" variant="outline" disabled={busy || !reason.trim()} onClick={() => run(() => api.reopen(id, user.id, reason))}>Reopen Approved Record</Button>
              </div>
            )}
          </section>
        )}

        {d.versions.length > 0 && (
          <section>
            <h4 className="mb-1 text-xs font-semibold uppercase text-muted-foreground">Approved versions</h4>
            {d.versions.map((v) => (
              <div key={v.approval.id} className={cn("mb-2 rounded border p-2 text-xs", v.approval.status === "APPROVED" ? "border-emerald-300 bg-emerald-50/50" : "opacity-70")}>
                <div className="flex justify-between font-medium">
                  <span><CheckCircle2 className="mr-1 inline h-3 w-3" />v{v.approval.version} · {fmtTs(v.approval.approved_check_in)} → {fmtTs(v.approval.approved_check_out)} · {fmtMinutes(v.approval.worked_minutes)}</span>
                  <Badge tone={v.approval.status === "APPROVED" ? "green" : "gray"}>{v.approval.status}</Badge>
                </div>
                <div className="text-muted-foreground">by {v.approval.approved_by_name} at {fmtInstant(v.approval.approved_at)}{v.approval.manager_note ? ` · ${v.approval.manager_note}` : ""}</div>
                <table className="mt-1 w-full">
                  <tbody>
                    {v.field_selections.map((f) => (
                      <tr key={f.field_name}>
                        <td className="pr-2">{f.field_name}</td>
                        <td className="pr-2"><Badge tone={f.selected_source === "MANUAL" ? "amber" : "default"}>{SOURCE_LABEL[f.selected_source] ?? f.selected_source}</Badge></td>
                        <td className="pr-2">{f.field_name.endsWith("location") ? f.approved_value ?? "—" : fmtTs(f.approved_value)}</td>
                        <td className="text-muted-foreground">{f.modification_reason ?? ""}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ))}
          </section>
        )}

        <section>
          <h4 className="mb-1 flex items-center gap-1 text-xs font-semibold uppercase text-muted-foreground"><History className="h-3 w-3" />History</h4>
          <ol className="space-y-1 text-xs">
            {d.history.map((h, n) => (
              <li key={n} className="border-l-2 pl-2">
                <span className="font-medium">{h.action}</span> {h.previous_status ? `${h.previous_status} → ` : ""}{h.new_status}
                <span className="text-muted-foreground"> · {fmtInstant(h.created_at)}{h.performed_by_name ? ` · ${h.performed_by_name}` : h.import_batch_id ? " · import" : ""}</span>
                {h.reason && <div className="text-muted-foreground">{h.reason}</div>}
              </li>
            ))}
          </ol>
        </section>
      </CardContent>
    </Card>
  );
}

// ------------------------------------------------------------------------------------------------

type Pick = { mode: string; manual: string }; // mode = raw_record_id | "MANUAL" | "EMPTY"
type FieldKey = "check_in" | "check_out" | "check_in_location" | "check_out_location";
const FIELDS: { key: FieldKey; label: string; time: boolean }[] = [
  { key: "check_in", label: "Approved check-in", time: true },
  { key: "check_out", label: "Approved check-out", time: true },
  { key: "check_in_location", label: "Check-in location", time: false },
  { key: "check_out_location", label: "Check-out location", time: false },
];

function MergeForm({ sources, busy, note, onSubmit }: { sources: SourceView[]; busy: boolean; note: string; onSubmit: (r: ApprovalRequest) => void }) {
  const first = (k: FieldKey) => sources.find((s) => s[k] != null)?.raw_record_id ?? "MANUAL";
  const [picks, setPicks] = useState<Record<FieldKey, Pick>>(() => ({
    check_in: { mode: first("check_in"), manual: "" },
    check_out: { mode: first("check_out"), manual: "" },
    check_in_location: { mode: first("check_in_location"), manual: "" },
    check_out_location: { mode: first("check_out_location"), manual: "" },
  }));
  const [reason, setReason] = useState("");

  const valueOf = (k: FieldKey): string | null => {
    const p = picks[k];
    if (p.mode === "MANUAL") return p.manual || null;
    if (p.mode === "EMPTY") return null;
    const s = sources.find((x) => x.raw_record_id === p.mode);
    const v = s?.[k] ?? null;
    return FIELDS.find((f) => f.key === k)!.time && v ? toLocalInput(v) : v;
  };
  const cin = valueOf("check_in");
  const cout = valueOf("check_out");
  const hasManual = Object.values(picks).some((p) => p.mode === "MANUAL");
  const problem = useMemo(() => {
    if (!cin || !cout) return "Check-in and check-out are required";
    const a = new Date(cin).getTime();
    const b = new Date(cout).getTime();
    if (!(b > a)) return "Check-out must be after check-in (for overnight shifts pick the next day)";
    if (b - a > 24 * 3600_000) return "Session longer than 24 hours";
    if (hasManual && !reason.trim()) return "A correction reason is required for manual values";
    return null;
  }, [cin, cout, hasManual, reason]);

  const choice = (k: FieldKey): FieldChoice => {
    const p = picks[k];
    return p.mode === "MANUAL" ? { kind: "MANUAL", value: p.manual } : p.mode === "EMPTY" ? { kind: "EMPTY" } : { kind: "FROM_RECORD", raw_record_id: p.mode };
  };

  return (
    <div className="space-y-2 rounded-md bg-muted/50 p-3">
      {FIELDS.map((f) => (
        <div key={f.key} className="grid grid-cols-[140px_1fr_1fr] items-center gap-2">
          <Label>{f.label}</Label>
          <Select value={picks[f.key].mode} onChange={(e) => setPicks({ ...picks, [f.key]: { ...picks[f.key], mode: e.target.value } })}>
            {sources.map((s) => (
              <option key={s.raw_record_id} value={s.raw_record_id} disabled={s[f.key] == null && f.time}>
                {SOURCE_LABEL[s.source_type]} r{s.row_number}: {f.time ? fmtTs(s[f.key] as string | null) : s[f.key] ?? "—"}
              </option>
            ))}
            <option value="MANUAL">Manual value…</option>
            {!f.time && <option value="EMPTY">Leave empty</option>}
          </Select>
          {picks[f.key].mode === "MANUAL" ? (
            <Input
              type={f.time ? "datetime-local" : "text"}
              value={picks[f.key].manual}
              onChange={(e) => setPicks({ ...picks, [f.key]: { ...picks[f.key], manual: e.target.value } })}
            />
          ) : <span className="text-xs text-muted-foreground">{f.time ? fmtTs(valueOf(f.key)) : valueOf(f.key) ?? "—"}</span>}
        </div>
      ))}
      <Input placeholder="Correction reason (required for manual values)" value={reason} onChange={(e) => setReason(e.target.value)} />
      <div className="flex items-center justify-between">
        <span className={cn("text-xs", problem ? "text-red-600" : "text-emerald-700")}>
          {problem ?? `Duration ${fmtMinutes(Math.round((new Date(cout!).getTime() - new Date(cin!).getTime()) / 60000))}`}
        </span>
        <Button
          size="sm"
          disabled={busy || !!problem}
          onClick={() =>
            onSubmit({
              decision: {
                kind: "CUSTOM_MERGE",
                check_in: choice("check_in"),
                check_out: choice("check_out"),
                check_in_location: choice("check_in_location"),
                check_out_location: choice("check_out_location"),
              },
              reason: reason || null,
              manager_note: note || null,
            })
          }
        >
          Approve merged session
        </Button>
      </div>
    </div>
  );
}
