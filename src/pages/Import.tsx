import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, FileSpreadsheet, Trash2 } from "lucide-react";
import { api, errorText, type DeleteResult, type ImportBatch, type ImportPreview, type ImportResult, type User } from "@/lib/api";
import { fmtInstant, issueText, SOURCE_LABEL } from "@/lib/format";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Select } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";

const FIELD_LABELS: Record<string, string> = {
  employee_id: "Mã nhân viên *", employee_name: "Tên nhân viên", workplace: "Nơi làm việc", attendance_date: "Ngày *",
  weekday: "Thứ", shift: "Ca", check_in: "Giờ vào *", check_out: "Giờ ra *",
  check_in_location: "Nơi chấm công vào", check_out_location: "Nơi chấm công ra", record_type: "Loại đơn *", reason: "Lý do",
};

export default function ImportPage({ user }: { user: User }) {
  const [path, setPath] = useState<string | null>(null);
  const [mapping, setMapping] = useState<Record<string, string>>({});
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [batches, setBatches] = useState<ImportBatch[]>([]);
  const [confirm, setConfirm] = useState<{ batch: ImportBatch; impact: DeleteResult } | null>(null);
  const [deleted, setDeleted] = useState<string | null>(null);

  const loadBatches = () => api.importBatches().then(setBatches).catch((e) => setError(errorText(e)));
  useEffect(() => { loadBatches(); }, []);

  const doPreview = async (p: string, m: Record<string, string>) => {
    setBusy(true); setError(null); setResult(null); setDeleted(null);
    try { setPreview(await api.importPreview(p, m)); } catch (e) { setError(errorText(e)); setPreview(null); } finally { setBusy(false); }
  };
  const pick = async () => {
    const p = await open({ multiple: false, filters: [{ name: "Excel", extensions: ["xlsx", "xls"] }] });
    if (typeof p === "string") { setPath(p); setMapping({}); await doPreview(p, {}); }
  };
  const commit = async () => {
    if (!path) return;
    setBusy(true); setError(null);
    try { setResult(await api.importCommit(path, user.id, mapping)); setPreview(null); loadBatches(); } catch (e) { setError(errorText(e)); } finally { setBusy(false); }
  };
  const cancel = () => { setPreview(null); setPath(null); setMapping({}); };

  // Dry run first so the confirmation shows exactly what will be removed.
  const askDelete = (batch: ImportBatch) => {
    setError(null); setDeleted(null);
    api.deleteImport(user.id, batch.id, true).then((impact) => setConfirm({ batch, impact })).catch((e) => setError(errorText(e)));
  };
  const doDelete = () => {
    if (!confirm) return;
    setBusy(true);
    api.deleteImport(user.id, confirm.batch.id, false)
      .then(() => { setDeleted(confirm.batch.file_name); setConfirm(null); setResult(null); loadBatches(); })
      .catch((e) => setError(errorText(e)))
      .finally(() => setBusy(false));
  };

  const headers = Array.from(new Set(preview?.sheets.flatMap((s) => s.headers).filter(Boolean) ?? []));
  const blocked = preview?.sheets.every((s) => s.missing_required.length > 0);

  return (
    <div className="space-y-4">
      <h1 className="text-xl font-semibold">Nhập file Excel chấm công</h1>
      <div className="flex items-center gap-3">
        <Button onClick={pick} disabled={busy}><FileSpreadsheet className="h-4 w-4" />Chọn file .xlsx / .xls</Button>
        {path && <span className="text-sm text-muted-foreground">{path}</span>}
      </div>
      {error && <div className="rounded-md bg-red-50 p-3 text-sm text-red-800">{error}</div>}
      {deleted && <div className="rounded-md bg-emerald-50 p-3 text-sm text-emerald-900">Đã xóa file "{deleted}" và toàn bộ dữ liệu lấy từ file đó.</div>}

      {result && (
        <Card className="border-emerald-300"><CardContent className="pt-4 text-sm">
          Đã nhập {result.raw_records} dòng ({result.error_rows} dòng lỗi, vẫn được lưu để đối chiếu).
          Phiên chấm công: {result.candidates_created} mới, {result.candidates_updated} cập nhật, {result.candidates_unchanged} không đổi.
          {result.approved_flagged > 0 && <span className="font-medium text-red-700"> {result.approved_flagged} phiên đã duyệt có dữ liệu gốc thay đổi và được đánh dấu để xem lại; kết quả duyệt chưa bị thay đổi.</span>}
          {batches.length > 1 && <div className="mt-1 text-muted-foreground">Nếu file này thay thế file cũ, hãy xóa file cũ ở mục "File đã nhập" bên dưới để dữ liệu cũ không còn lẫn vào.</div>}
        </CardContent></Card>
      )}

      {preview && (
        <>
          {preview.previously_imported_at && (
            <div className="flex items-center gap-2 rounded-md border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">
              <AlertTriangle className="h-4 w-4" />File này đã được nhập lúc {fmtInstant(preview.previously_imported_at)}. Nhập lại sẽ giữ cả hai bản; các phiên không đổi sẽ không bị đụng tới.
            </div>
          )}
          <Card>
            <CardHeader><CardTitle>Các sheet và cột tương ứng</CardTitle></CardHeader>
            <CardContent className="space-y-3 text-sm">
              {preview.sheets.map((s) => (
                <div key={s.name}>
                  <span className="font-medium">{s.name}</span>: dòng tiêu đề {s.header_row ?? "không tìm thấy"}
                  {s.missing_required.length > 0 && <Badge tone="red" className="ml-2">thiếu cột {s.missing_required.map((f) => FIELD_LABELS[f] ?? f).join(", ")} (bỏ qua sheet)</Badge>}
                </div>
              ))}
              <div className="grid grid-cols-4 gap-2">
                {Object.keys(FIELD_LABELS).map((f) => {
                  const auto = preview.sheets.find((s) => s.mapping[f])?.mapping[f] ?? "";
                  return (
                    <label key={f} className="space-y-1 text-xs">
                      <span className="text-muted-foreground">{FIELD_LABELS[f]}</span>
                      <Select value={mapping[f] ?? auto} onChange={(e) => setMapping({ ...mapping, [f]: e.target.value })}>
                        <option value="">— không dùng —</option>
                        {headers.map((h) => <option key={h} value={h}>{h}</option>)}
                      </Select>
                    </label>
                  );
                })}
              </div>
              <Button size="sm" variant="outline" disabled={busy} onClick={() => path && doPreview(path, mapping)}>Kiểm tra lại với cách ghép cột này</Button>
            </CardContent>
          </Card>

          <div className="grid grid-cols-6 gap-3">
            <Card><CardContent className="pt-4"><div className="text-xs text-muted-foreground">Số dòng</div><div className="text-2xl font-semibold">{preview.total_rows}</div></CardContent></Card>
            {Object.entries(preview.counts_by_type).map(([k, v]) => (
              <Card key={k}><CardContent className="pt-4"><div className="text-xs text-muted-foreground">{SOURCE_LABEL[k] ?? k}</div><div className="text-2xl font-semibold">{v}</div></CardContent></Card>
            ))}
            <Card><CardContent className="pt-4"><div className="text-xs text-muted-foreground">Phiên cần đối chiếu</div><div className="text-2xl font-semibold">{preview.candidate_count}</div></CardContent></Card>
          </div>

          {(preview.error_rows.length > 0 || preview.warning_rows.length > 0) && (
            <Card>
              <CardHeader><CardTitle>Vấn đề trong file ({preview.error_rows.length} lỗi, {preview.warning_rows.length} cảnh báo)</CardTitle></CardHeader>
              <Table>
                <THead><TR><TH>Sheet</TH><TH>Dòng</TH><TH>Nhân viên</TH><TH>Vấn đề</TH></TR></THead>
                <TBody>
                  {[...preview.error_rows.map((r) => ({ ...r, err: true })), ...preview.warning_rows.map((r) => ({ ...r, err: false }))].slice(0, 300).map((r, n) => (
                    <TR key={n}><TD>{r.worksheet}</TD><TD>{r.row_number}</TD><TD>{r.employee_id ?? "—"}</TD>
                      <TD>{r.messages.map((m) => <Badge key={m} tone={r.err ? "red" : "amber"} className="mr-1">{issueText(m)}</Badge>)}</TD></TR>
                  ))}
                </TBody>
              </Table>
            </Card>
          )}

          <Card>
            <CardHeader><CardTitle>Xem trước ({preview.sample_rows.length} dòng có dữ liệu đầu tiên)</CardTitle></CardHeader>
            <Table>
              <THead><TR><TH>Dòng</TH><TH>Nhân viên</TH><TH>Ngày</TH><TH>Ca</TH><TH>Giờ vào</TH><TH>Giờ ra</TH><TH>Nơi chấm công</TH><TH>Loại</TH></TR></THead>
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
            <Button onClick={commit} disabled={busy || blocked}>{busy ? "Đang nhập…" : "Xác nhận nhập"}</Button>
            <Button variant="outline" onClick={cancel} disabled={busy}>Hủy</Button>
          </div>
        </>
      )}

      <Card>
        <CardHeader><CardTitle>File đã nhập</CardTitle></CardHeader>
        {confirm && (
          <div className="mx-4 mb-3 space-y-2 rounded-md border border-red-300 bg-red-50 p-3 text-sm text-red-900">
            <div className="font-medium">Xóa vĩnh viễn file "{confirm.batch.file_name}"?</div>
            <ul className="list-disc pl-5">
              <li>{confirm.impact.raw_records.toLocaleString()} dòng dữ liệu của file này sẽ bị xóa.</li>
              <li>{confirm.impact.candidates_removed.toLocaleString()} phiên chấm công lấy từ file này sẽ bị xóa.</li>
              {confirm.impact.candidates_rebuilt > 0 && <li>{confirm.impact.candidates_rebuilt.toLocaleString()} phiên được dựng lại từ file khác còn giữ có cùng ngày.</li>}
              {confirm.impact.approvals_removed > 0 && <li className="font-semibold">{confirm.impact.approvals_removed.toLocaleString()} phiên ĐÃ DUYỆT sẽ mất kết quả duyệt, phải duyệt lại.</li>}
              <li>Lịch phân ca, ca làm việc và lý do đã chấp nhận vẫn được giữ.</li>
            </ul>
            <div className="flex gap-2">
              <Button size="sm" className="bg-red-600 hover:bg-red-700" disabled={busy} onClick={doDelete}>{busy ? "Đang xóa…" : "Xóa vĩnh viễn"}</Button>
              <Button size="sm" variant="outline" disabled={busy} onClick={() => setConfirm(null)}>Không xóa</Button>
            </div>
          </div>
        )}
        <Table>
          <THead><TR><TH>Tên file</TH><TH>Thời gian nhập</TH><TH>Người nhập</TH><TH className="text-right">Số dòng</TH><TH className="text-right">Dòng lỗi</TH><TH /></TR></THead>
          <TBody>
            {batches.map((b, i) => (
              <TR key={b.id}>
                <TD className="font-medium">{b.file_name} {i === 0 && <Badge tone="green">mới nhất</Badge>}</TD>
                <TD>{fmtInstant(b.imported_at)}</TD>
                <TD>{b.imported_by}</TD>
                <TD className="text-right">{b.total_rows.toLocaleString()}</TD>
                <TD className="text-right">{b.error_rows.toLocaleString()}</TD>
                <TD className="text-right">
                  <Button size="sm" variant="outline" disabled={busy} onClick={() => askDelete(b)}><Trash2 className="h-4 w-4" /> Xóa</Button>
                </TD>
              </TR>
            ))}
            {batches.length === 0 && <TR><TD colSpan={6} className="text-muted-foreground">Chưa có file nào được nhập.</TD></TR>}
          </TBody>
        </Table>
      </Card>
    </div>
  );
}
