// Typed wrappers over the Tauri commands in src-tauri/src/lib.rs.
import { invoke } from "@tauri-apps/api/core";

export type ReconStatus = "PENDING" | "MATCHED" | "APPROVED" | "REJECTED" | "AMBIGUOUS" | "NEEDS_REVIEW" | "REOPENED";
export type SourceType = "QR" | "CHECKIN_OUT" | "WORK_CONFIRMATION" | "UNCLASSIFIED";
export type LocationMatch = "SAME" | "DIFFERENT" | "MISSING";

export interface User { id: string; username: string; display_name: string; role: string; is_active: boolean }
export interface DbStatus { connected: boolean; url: string; error: string | null }

export interface ReconFilter {
  month?: string; date_from?: string; date_to?: string; employee_id?: string; employee_name?: string;
  department?: string; workplace?: string; shift?: string; status?: string; record_type?: string;
}

export interface SourceView {
  raw_record_id: string; source_type: SourceType; is_selected: boolean; is_active: boolean;
  import_batch_id: string; worksheet: string; row_number: number;
  check_in: string | null; check_out: string | null; check_in_raw: string | null; check_out_raw: string | null;
  check_in_location: string | null; check_out_location: string | null;
  record_type_raw: string | null; reason: string | null; workplace: string | null; duration_minutes: number | null;
}

export interface Comparison {
  qr_record_id: string; checkin_record_id: string;
  check_in_diff_minutes: number | null; check_out_diff_minutes: number | null;
  qr_duration_minutes: number | null; checkin_duration_minutes: number | null; duration_diff_minutes: number | null;
  check_in_location: LocationMatch; check_out_location: LocationMatch;
}

export interface ApprovedView {
  id: string; version: number; status: "APPROVED" | "SUPERSEDED";
  approved_check_in: string; approved_check_out: string; check_in_source: string; check_out_source: string;
  check_in_location: string | null; check_out_location: string | null;
  approved_by: string; approved_by_name: string; approved_at: string; manager_note: string | null; worked_minutes: number;
}

export interface ReconItem {
  id: string; employee_id: string; employee_name: string; department: string | null; workplace: string | null;
  attendance_date: string; shift: string; shift_id: string; session_kind: string; status: ReconStatus;
  matching_method: string; source_changed: boolean; rejection_reason: string | null;
  sources: SourceView[]; comparisons: Comparison[]; current_approval: ApprovedView | null;
}

export interface ReconSummary {
  total: number; requiring_review: number; matched_pairs: number; qr_only: number; checkin_only: number;
  ambiguous: number; approved: number; rejected_or_unresolved: number; approved_with_changed_sources: number;
  with_missing_times: number; with_discrepancies: number;
}

export interface FieldSelectionView {
  field_name: string; selected_source: string; source_raw_record_id: string | null;
  original_value: string | null; approved_value: string | null; modification_reason: string | null;
}
export interface HistoryView {
  action: string; previous_status: string | null; new_status: string; performed_by_name: string | null;
  reason: string | null; import_batch_id: string | null; approved_attendance_id: string | null; created_at: string;
}
export interface ReconDetail {
  item: ReconItem;
  versions: { approval: ApprovedView; field_selections: FieldSelectionView[] }[];
  history: HistoryView[];
}

export type FieldChoice =
  | { kind: "FROM_RECORD"; raw_record_id: string }
  | { kind: "MANUAL"; value: string }
  | { kind: "EMPTY" };

export type ApprovalDecision =
  | { kind: "APPROVE_SOURCE"; source: SourceType }
  | { kind: "CUSTOM_MERGE"; check_in: FieldChoice; check_out: FieldChoice; check_in_location: FieldChoice; check_out_location: FieldChoice };

export interface ApprovalRequest { decision: ApprovalDecision; reason?: string | null; manager_note?: string | null }

export interface SheetInfo {
  name: string; header_row: number | null; headers: string[]; mapping: Record<string, string>; missing_required: string[];
}
export interface RowIssue { worksheet: string; row_number: number; employee_id: string | null; messages: string[] }
export interface ParsedRow {
  worksheet: string; row_number: number; employee_id: string | null; employee_name: string | null;
  attendance_date_raw: string | null; shift_raw: string | null; check_in_raw: string | null; check_out_raw: string | null;
  check_in_location: string | null; check_out_location: string | null; record_type_raw: string | null;
  record_type: string; errors: string[]; warnings: string[];
}
export interface ImportPreview {
  file_name: string; file_hash: string; previously_imported_at: string | null; sheets: SheetInfo[];
  total_rows: number; counts_by_type: Record<string, number>; error_rows: RowIssue[]; warning_rows: RowIssue[];
  sample_rows: ParsedRow[]; candidate_count: number;
}
export interface ImportResult {
  batch_id: string; raw_records: number; error_rows: number; candidates_created: number;
  candidates_updated: number; candidates_unchanged: number; approved_flagged: number;
}

export interface EmployeeReport {
  employee_id: string; employee_name: string; department: string | null; workplace: string | null;
  approved_sessions: number; approved_minutes: number; status_counts: Record<string, number>; unapproved: number;
}
export interface WorkingHoursReport {
  employees: EmployeeReport[]; total_approved_minutes: number; total_approved_sessions: number;
  has_unapproved: boolean; unapproved_count: number;
}
export interface Dashboard {
  total_imported_records: number; imported_by_type: Record<string, number>; total_candidates: number;
  reconciliation: ReconSummary; total_approved_sessions: number; total_approved_minutes: number;
  pending_approvals: number; has_unapproved: boolean;
}

export interface ShiftTemplate {
  id: string | null; name: string; start_time: string; end_time: string; grace_minutes: number; is_active: boolean;
}
export interface Roster {
  employees: { employee_id: string; full_name: string; department: string | null; workplace: string | null }[];
  assignments: { employee_id: string; work_date: string; template_id: string }[];
}
export interface MonitorCounts {
  scheduled_days: number; check_in_days: number; late: number; late_minutes: number;
  missing_check_in: number; missing_check_out: number; absent: number; on_leave: number; no_shift: number; excused: number;
}
export interface MonitorDay {
  employee_id: string; employee_name: string; department: string | null; date: string;
  shift_name: string | null; shift_start: string | null; shift_end: string | null;
  check_in: string | null; check_out: string | null;
  late_minutes: number | null; missing_check_in: boolean; missing_check_out: boolean;
  absent: boolean; on_leave: boolean; no_shift: boolean;
  excuse_note: string | null; excused_by: string | null;
}
export type MonitorEmployee = { employee_id: string; employee_name: string; department: string | null } & MonitorCounts;
/** Late, forgotten check-in/out and no-show days that count (excused days don't). */
export const violations = (c: MonitorCounts) => c.late + c.missing_check_in + c.missing_check_out + c.absent;

export interface MonitorReport { days: MonitorDay[]; employees: MonitorEmployee[]; totals: MonitorCounts }

/** <input type="time"> gives "HH:MM"; the backend wants "HH:MM:SS". */
const withSeconds = (t: string) => (t.length === 5 ? `${t}:00` : t);

export interface ImportBatch { id: string; file_name: string; imported_at: string; imported_by: string; total_rows: number; error_rows: number }
export interface DeleteResult { raw_records: number; candidates_removed: number; approvals_removed: number; candidates_rebuilt: number }

export const api = {
  dbStatus: () => invoke<DbStatus>("db_status"),
  setDatabaseUrl: (url: string) => invoke<DbStatus>("set_database_url", { url }),
  listUsers: () => invoke<User[]>("list_users"),
  createUser: (actingUser: string, username: string, displayName: string, role: string) =>
    invoke<string>("create_user", { actingUser, username, displayName, role }),
  importPreview: (path: string, mapping?: Record<string, string>) => invoke<ImportPreview>("import_preview", { path, mapping }),
  importCommit: (path: string, userId: string, mapping?: Record<string, string>) =>
    invoke<ImportResult>("import_commit", { path, mapping, userId }),
  reconList: (filter: ReconFilter) => invoke<{ summary: ReconSummary; items: ReconItem[] }>("reconciliation_list", { filter }),
  reconDetail: (id: string) => invoke<ReconDetail>("reconciliation_detail", { id }),
  approve: (id: string, userId: string, request: ApprovalRequest) => invoke<string>("reconciliation_approve", { id, userId, request }),
  keepPending: (id: string, userId: string, note?: string) => invoke<void>("reconciliation_keep_pending", { id, userId, note }),
  reject: (id: string, userId: string, reason: string) => invoke<void>("reconciliation_reject", { id, userId, reason }),
  reopen: (id: string, userId: string, reason: string) => invoke<void>("reconciliation_reopen", { id, userId, reason }),
  workingHours: (filter: ReconFilter) => invoke<WorkingHoursReport>("working_hours_report", { filter }),
  dashboard: (filter: ReconFilter) => invoke<Dashboard>("dashboard", { filter }),
  shiftTemplates: () => invoke<ShiftTemplate[]>("shift_templates"),
  saveShiftTemplate: (userId: string, t: ShiftTemplate) =>
    invoke<string>("save_shift_template", { userId, template: { ...t, start_time: withSeconds(t.start_time), end_time: withSeconds(t.end_time) } }),
  shiftRoster: (month: string) => invoke<Roster>("shift_roster", { month }),
  assignShifts: (userId: string, employeeIds: string[], dates: string[], templateId: string | null) =>
    invoke<number>("assign_shifts", { userId, employeeIds, dates, templateId }),
  importBatches: () => invoke<ImportBatch[]>("import_batches"),
  deleteImport: (userId: string, batchId: string, dryRun: boolean) => invoke<DeleteResult>("delete_import", { userId, batchId, dryRun }),
  monitor: (filter: ReconFilter) => invoke<MonitorReport>("attendance_monitor", { filter }),
  copyPreviousWeek: (userId: string, weekStart: string, employeeIds: string[] | null) =>
    invoke<number>("copy_previous_week", { userId, weekStart, employeeIds }),
  excuseDay: (userId: string, employeeId: string, date: string, note: string | null) =>
    invoke<void>("excuse_day", { userId, employeeId, date, note }),
  exportMonitor: (filter: ReconFilter, path: string) => invoke<void>("export_monitor", { filter, path }),
};

/** Errors from Rust arrive as strings. */
export const errorText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));
