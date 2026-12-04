//! Reconciliation queries and the manager actions (approve, keep pending, reject, reopen).

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, QueryBuilder, Row, Transaction};
use uuid::Uuid;

use crate::approval::{self, ApprovalRequest};
use crate::domain::{local_offset, ReconStatus, RecordType, SourceRecord, Ts, UserRole};
use crate::matching::{compare_all, Comparison, LocationMatch};
use crate::{AppError, Result};

/// Minutes beyond which a QR vs CHECKIN/OUT time difference counts as a discrepancy on the dashboard.
pub const DISCREPANCY_MINUTES: i64 = 15;

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct ReconFilter {
    /// "YYYY-MM"
    pub month: Option<String>,
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    pub employee_id: Option<String>,
    pub employee_name: Option<String>,
    pub department: Option<String>,
    pub workplace: Option<String>,
    pub shift: Option<String>,
    pub status: Option<String>,
    /// QR, CHECKIN_OUT, WORK_CONFIRMATION or UNCLASSIFIED: candidates with an active source of that type.
    pub record_type: Option<String>,
}

impl ReconFilter {
    pub fn range(&self) -> Result<(Option<NaiveDate>, Option<NaiveDate>)> {
        let mut from = self.date_from;
        let mut to = self.date_to;
        if let Some(m) = self.month.as_deref().filter(|m| !m.is_empty()) {
            let start = NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d")
                .map_err(|_| AppError::Validation(format!("Tháng không hợp lệ '{m}' (cần dạng YYYY-MM)")))?;
            let end = start.checked_add_months(chrono::Months::new(1)).unwrap().pred_opt().unwrap();
            from = Some(from.map_or(start, |f| f.max(start)));
            to = Some(to.map_or(end, |t| t.min(end)));
        }
        Ok((from, to))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceView {
    pub raw_record_id: Uuid,
    pub source_type: String,
    pub is_selected: bool,
    pub is_active: bool,
    pub import_batch_id: Uuid,
    pub worksheet: String,
    pub row_number: i32,
    pub check_in: Option<Ts>,
    pub check_out: Option<Ts>,
    pub check_in_raw: Option<String>,
    pub check_out_raw: Option<String>,
    pub check_in_location: Option<String>,
    pub check_out_location: Option<String>,
    pub record_type_raw: Option<String>,
    pub reason: Option<String>,
    pub workplace: Option<String>,
    pub duration_minutes: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApprovedView {
    pub id: Uuid,
    pub version: i32,
    pub status: String,
    pub approved_check_in: Ts,
    pub approved_check_out: Ts,
    pub check_in_source: String,
    pub check_out_source: String,
    pub check_in_location: Option<String>,
    pub check_out_location: Option<String>,
    pub approved_by: Uuid,
    pub approved_by_name: String,
    pub approved_at: DateTime<Utc>,
    pub manager_note: Option<String>,
    pub worked_minutes: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReconItem {
    pub id: Uuid,
    pub employee_id: String,
    pub employee_name: String,
    pub department: Option<String>,
    pub workplace: Option<String>,
    pub attendance_date: NaiveDate,
    pub shift: String,
    pub shift_id: Uuid,
    pub session_kind: String,
    pub status: String,
    pub matching_method: String,
    pub source_changed: bool,
    pub rejection_reason: Option<String>,
    pub sources: Vec<SourceView>,
    pub comparisons: Vec<Comparison>,
    pub current_approval: Option<ApprovedView>,
}

impl ReconItem {
    pub fn has_discrepancy(&self) -> bool {
        self.comparisons.iter().any(|c| {
            [c.check_in_diff_minutes, c.check_out_diff_minutes]
                .iter()
                .flatten()
                .any(|d| d.abs() > DISCREPANCY_MINUTES)
                || c.check_in_location == LocationMatch::Different
                || c.check_out_location == LocationMatch::Different
        })
    }

    pub fn has_missing_time(&self) -> bool {
        self.sources.iter().any(|s| s.is_active && (s.check_in.is_none() || s.check_out.is_none()))
    }
}

#[derive(Debug, Default, Serialize)]
pub struct ReconSummary {
    pub total: usize,
    pub requiring_review: usize,
    pub matched_pairs: usize,
    pub qr_only: usize,
    pub checkin_only: usize,
    pub ambiguous: usize,
    pub approved: usize,
    pub rejected_or_unresolved: usize,
    pub approved_with_changed_sources: usize,
    pub with_missing_times: usize,
    pub with_discrepancies: usize,
}

pub fn summarize(items: &[ReconItem]) -> ReconSummary {
    let mut s = ReconSummary { total: items.len(), ..Default::default() };
    for i in items {
        let st = ReconStatus::parse(&i.status);
        match i.matching_method.as_str() {
            "QR_CHECKIN_PAIR" => s.matched_pairs += 1,
            "QR_ONLY" => s.qr_only += 1,
            "CHECKIN_ONLY" => s.checkin_only += 1,
            _ => {}
        }
        match st {
            Some(ReconStatus::Approved) => s.approved += 1,
            Some(ReconStatus::Ambiguous) => s.ambiguous += 1,
            _ => {}
        }
        if matches!(st, Some(ReconStatus::Rejected | ReconStatus::NeedsReview)) {
            s.rejected_or_unresolved += 1;
        }
        if !matches!(st, Some(ReconStatus::Approved | ReconStatus::Rejected)) || i.source_changed {
            s.requiring_review += 1;
        }
        if i.source_changed {
            s.approved_with_changed_sources += 1;
        }
        if i.has_missing_time() {
            s.with_missing_times += 1;
        }
        if i.has_discrepancy() {
            s.with_discrepancies += 1;
        }
    }
    s
}

#[derive(Debug, Serialize)]
pub struct ReconList {
    pub summary: ReconSummary,
    pub items: Vec<ReconItem>,
}

pub async fn list(pool: &PgPool, f: &ReconFilter) -> Result<ReconList> {
    let items = load_items(pool, f, None).await?;
    Ok(ReconList { summary: summarize(&items), items })
}

pub async fn load_items(pool: &PgPool, f: &ReconFilter, only_id: Option<Uuid>) -> Result<Vec<ReconItem>> {
    let (from, to) = f.range()?;
    let mut q = QueryBuilder::<Postgres>::new(
        "SELECT r.id, r.employee_id, e.full_name, e.department, e.workplace, r.attendance_date, s.code AS shift,
                r.shift_id, r.session_kind, r.status, r.matching_method, r.source_changed, r.rejection_reason
         FROM attendance_reconciliation r
         JOIN employees e ON e.employee_id = r.employee_id
         JOIN shifts s ON s.id = r.shift_id WHERE TRUE",
    );
    if let Some(id) = only_id {
        q.push(" AND r.id = ").push_bind(id);
    }
    if let Some(d) = from {
        q.push(" AND r.attendance_date >= ").push_bind(d);
    }
    if let Some(d) = to {
        q.push(" AND r.attendance_date <= ").push_bind(d);
    }
    let like = |s: &str| format!("%{}%", s.trim());
    if let Some(v) = f.employee_id.as_deref().filter(|v| !v.trim().is_empty()) {
        q.push(" AND r.employee_id = ").push_bind(v.trim().to_string());
    }
    if let Some(v) = f.employee_name.as_deref().filter(|v| !v.trim().is_empty()) {
        q.push(" AND e.full_name ILIKE ").push_bind(like(v));
    }
    if let Some(v) = f.department.as_deref().filter(|v| !v.trim().is_empty()) {
        q.push(" AND e.department ILIKE ").push_bind(like(v));
    }
    if let Some(v) = f.workplace.as_deref().filter(|v| !v.trim().is_empty()) {
        q.push(" AND EXISTS (SELECT 1 FROM reconciliation_sources x JOIN raw_attendance_records w ON w.id = x.raw_record_id
                 WHERE x.reconciliation_id = r.id AND w.workplace ILIKE ").push_bind(like(v)).push(")");
    }
    if let Some(v) = f.shift.as_deref().filter(|v| !v.is_empty()) {
        q.push(" AND s.code = ").push_bind(v.to_string());
    }
    if let Some(v) = f.status.as_deref().filter(|v| !v.is_empty()) {
        q.push(" AND r.status = ").push_bind(v.to_string());
    }
    if let Some(v) = f.record_type.as_deref().filter(|v| !v.is_empty()) {
        q.push(" AND EXISTS (SELECT 1 FROM reconciliation_sources x WHERE x.reconciliation_id = r.id AND x.is_active AND x.source_type = ")
            .push_bind(v.to_string())
            .push(")");
    }
    q.push(" ORDER BY r.attendance_date, r.employee_id, s.code, r.session_kind, r.session_seq");
    let rows = q.build().fetch_all(pool).await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.get("id")).collect();

    let mut sources: HashMap<Uuid, Vec<(SourceView, RecordType)>> = HashMap::new();
    for row in sqlx::query(
        "SELECT x.reconciliation_id, x.raw_record_id, x.source_type, x.is_selected, x.is_active,
                w.import_batch_id, w.worksheet, w.row_number, w.check_in_at, w.check_out_at, w.check_in_raw,
                w.check_out_raw, w.check_in_location, w.check_out_location, w.record_type_raw, w.reason,
                w.workplace, w.record_type
         FROM reconciliation_sources x JOIN raw_attendance_records w ON w.id = x.raw_record_id
         WHERE x.reconciliation_id = ANY($1)
         ORDER BY x.is_active DESC, x.created_at, w.worksheet, w.row_number",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?
    {
        let (ci, co): (Option<DateTime<Utc>>, Option<DateTime<Utc>>) = (row.get("check_in_at"), row.get("check_out_at"));
        let (ci, co) = (ci.map(to_local), co.map(to_local));
        let rt = RecordType::parse(row.get::<&str, _>("record_type")).unwrap_or(RecordType::Unclassified);
        sources.entry(row.get("reconciliation_id")).or_default().push((
            SourceView {
                raw_record_id: row.get("raw_record_id"),
                source_type: row.get("source_type"),
                is_selected: row.get("is_selected"),
                is_active: row.get("is_active"),
                import_batch_id: row.get("import_batch_id"),
                worksheet: row.get("worksheet"),
                row_number: row.get("row_number"),
                check_in: ci,
                check_out: co,
                check_in_raw: row.get("check_in_raw"),
                check_out_raw: row.get("check_out_raw"),
                check_in_location: row.get("check_in_location"),
                check_out_location: row.get("check_out_location"),
                record_type_raw: row.get("record_type_raw"),
                reason: row.get("reason"),
                workplace: row.get("workplace"),
                duration_minutes: ci.zip(co).map(|(a, b)| (b - a).num_minutes()),
            },
            rt,
        ));
    }

    let mut approvals: HashMap<Uuid, ApprovedView> = HashMap::new();
    for row in sqlx::query(sqlx::AssertSqlSafe(format!("{APPROVED_SELECT} WHERE a.reconciliation_id = ANY($1) AND a.status = 'APPROVED'")))
        .bind(&ids)
        .fetch_all(pool)
        .await?
    {
        approvals.insert(row.get("reconciliation_id"), approved_view(&row));
    }

    Ok(rows
        .iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let srcs = sources.remove(&id).unwrap_or_default();
            let active: Vec<SourceRecord> = srcs
                .iter()
                .filter(|(s, _)| s.is_active)
                .map(|(s, rt)| source_record(s, *rt))
                .collect();
            ReconItem {
                id,
                employee_id: r.get("employee_id"),
                employee_name: r.get("full_name"),
                department: r.get("department"),
                workplace: r.get("workplace"),
                attendance_date: r.get("attendance_date"),
                shift: r.get("shift"),
                shift_id: r.get("shift_id"),
                session_kind: r.get("session_kind"),
                status: r.get("status"),
                matching_method: r.get("matching_method"),
                source_changed: r.get("source_changed"),
                rejection_reason: r.get("rejection_reason"),
                comparisons: compare_all(&active),
                sources: srcs.into_iter().map(|(s, _)| s).collect(),
                current_approval: approvals.remove(&id),
            }
        })
        .collect())
}

const APPROVED_SELECT: &str = "SELECT a.*, u.display_name AS approved_by_name, sh.break_minutes
     FROM approved_attendance a JOIN app_users u ON u.id = a.approved_by JOIN shifts sh ON sh.id = a.shift_id";

fn approved_view(row: &PgRow) -> ApprovedView {
    let ci = to_local(row.get("approved_check_in"));
    let co = to_local(row.get("approved_check_out"));
    ApprovedView {
        id: row.get("id"),
        version: row.get("version"),
        status: row.get("status"),
        approved_check_in: ci,
        approved_check_out: co,
        check_in_source: row.get("check_in_source"),
        check_out_source: row.get("check_out_source"),
        check_in_location: row.get("check_in_location"),
        check_out_location: row.get("check_out_location"),
        approved_by: row.get("approved_by"),
        approved_by_name: row.get("approved_by_name"),
        approved_at: row.get("approved_at"),
        manager_note: row.get("manager_note"),
        worked_minutes: crate::hours::worked_minutes(ci, co, row.get::<i32, _>("break_minutes") as i64),
    }
}

fn to_local(t: DateTime<Utc>) -> Ts {
    t.with_timezone(&local_offset())
}

fn source_record(s: &SourceView, rt: RecordType) -> SourceRecord {
    SourceRecord {
        raw_id: s.raw_record_id,
        employee_id: String::new(),
        attendance_date: NaiveDate::MIN,
        shift: String::new(),
        record_type: rt,
        check_in: s.check_in,
        check_out: s.check_out,
        check_in_location: s.check_in_location.clone(),
        check_out_location: s.check_out_location.clone(),
        content_hash: String::new(),
    }
}

#[derive(Debug, Serialize)]
pub struct FieldSelectionView {
    pub field_name: String,
    pub selected_source: String,
    pub source_raw_record_id: Option<Uuid>,
    pub original_value: Option<String>,
    pub approved_value: Option<String>,
    pub modification_reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VersionView {
    pub approval: ApprovedView,
    pub field_selections: Vec<FieldSelectionView>,
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub action: String,
    pub previous_status: Option<String>,
    pub new_status: String,
    pub performed_by_name: Option<String>,
    pub reason: Option<String>,
    pub import_batch_id: Option<Uuid>,
    pub approved_attendance_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct ReconDetail {
    pub item: ReconItem,
    pub versions: Vec<VersionView>,
    pub history: Vec<HistoryView>,
}

pub async fn detail(pool: &PgPool, id: Uuid) -> Result<ReconDetail> {
    let item = load_items(pool, &ReconFilter::default(), Some(id))
        .await?
        .pop()
        .ok_or_else(|| AppError::NotFound(format!("phiên chấm công {id}")))?;
    let mut versions = Vec::new();
    for row in sqlx::query(sqlx::AssertSqlSafe(format!("{APPROVED_SELECT} WHERE a.reconciliation_id = $1 ORDER BY a.version DESC")))
        .bind(id)
        .fetch_all(pool)
        .await?
    {
        let approval = approved_view(&row);
        let field_selections = sqlx::query(
            "SELECT field_name, selected_source, source_raw_record_id, original_value, approved_value, modification_reason
             FROM attendance_field_selections WHERE approved_attendance_id = $1
             ORDER BY array_position(ARRAY['check_in','check_out','check_in_location','check_out_location']::varchar[], field_name)",
        )
        .bind(approval.id)
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| FieldSelectionView {
            field_name: r.get("field_name"),
            selected_source: r.get("selected_source"),
            source_raw_record_id: r.get("source_raw_record_id"),
            original_value: r.get("original_value"),
            approved_value: r.get("approved_value"),
            modification_reason: r.get("modification_reason"),
        })
        .collect();
        versions.push(VersionView { approval, field_selections });
    }
    let history = sqlx::query(
        "SELECT h.*, u.display_name FROM attendance_approval_history h
         LEFT JOIN app_users u ON u.id = h.performed_by
         WHERE h.reconciliation_id = $1 ORDER BY h.created_at, h.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| HistoryView {
        action: r.get("action"),
        previous_status: r.get("previous_status"),
        new_status: r.get("new_status"),
        performed_by_name: r.get("display_name"),
        reason: r.get("reason"),
        import_batch_id: r.get("import_batch_id"),
        approved_attendance_id: r.get("approved_attendance_id"),
        created_at: r.get("created_at"),
    })
    .collect();
    Ok(ReconDetail { item, versions, history })
}

// ---------------------------------------------------------------- manager actions

pub(crate) async fn authorize(tx: &mut Transaction<'_, Postgres>, user_id: Uuid) -> Result<()> {
    let row = sqlx::query("SELECT role, is_active FROM app_users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| AppError::Forbidden("người dùng không tồn tại".into()))?;
    let role = UserRole::parse(row.get::<&str, _>("role"));
    if !row.get::<bool, _>("is_active") || !role.is_some_and(UserRole::can_approve) {
        return Err(AppError::Forbidden("chỉ Quản lý hoặc Quản trị đang hoạt động mới được thực hiện thao tác này".into()));
    }
    Ok(())
}

struct Locked {
    status: ReconStatus,
    employee_id: String,
    attendance_date: NaiveDate,
    shift_id: Uuid,
}

async fn lock(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> Result<Locked> {
    let row = sqlx::query(
        "SELECT status, employee_id, attendance_date, shift_id FROM attendance_reconciliation WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("phiên chấm công {id}")))?;
    Ok(Locked {
        status: ReconStatus::parse(row.get("status")).expect("status constraint"),
        employee_id: row.get("employee_id"),
        attendance_date: row.get("attendance_date"),
        shift_id: row.get("shift_id"),
    })
}

#[allow(clippy::too_many_arguments)]
async fn log(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    approved_id: Option<Uuid>,
    action: &str,
    prev: ReconStatus,
    new: ReconStatus,
    user_id: Uuid,
    reason: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO attendance_approval_history
           (reconciliation_id, approved_attendance_id, action, previous_status, new_status, performed_by, reason)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(approved_id)
    .bind(action)
    .bind(prev.as_str())
    .bind(new.as_str())
    .bind(user_id)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn set_status(tx: &mut Transaction<'_, Postgres>, id: Uuid, s: ReconStatus, rejection: Option<&str>) -> Result<()> {
    sqlx::query(
        "UPDATE attendance_reconciliation SET status = $2, rejection_reason = $3, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(s.as_str())
    .bind(rejection)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn require_reason(reason: &str, what: &str) -> Result<String> {
    let r = reason.trim();
    if r.is_empty() {
        return Err(AppError::Validation(format!("Cần nhập lý do để {what}")));
    }
    Ok(r.to_string())
}

/// Approve QR, approve CHECKIN/OUT, or custom merge. Creates a new approved version.
pub async fn approve(pool: &PgPool, id: Uuid, user_id: Uuid, req: &ApprovalRequest) -> Result<Uuid> {
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let rec = lock(&mut tx, id).await?;
    match rec.status {
        ReconStatus::Approved => {
            return Err(AppError::InvalidState("Phiên đã được duyệt: hãy mở lại trước khi duyệt lần nữa".into()))
        }
        ReconStatus::Rejected => {
            return Err(AppError::InvalidState("Phiên đã bị đánh dấu không hợp lệ: hãy mở lại trước khi duyệt".into()))
        }
        _ => {}
    }

    let active = load_items(pool, &ReconFilter::default(), Some(id)).await?.pop().map(|i| {
        i.sources
            .iter()
            .filter(|s| s.is_active)
            .map(|s| source_record(s, RecordType::parse(&s.source_type).unwrap_or(RecordType::Unclassified)))
            .collect::<Vec<_>>()
    });
    let resolved = approval::resolve(&active.unwrap_or_default(), req)?;

    let version: i32 = sqlx::query_scalar(
        "SELECT COALESCE(max(version), 0) + 1 FROM approved_attendance WHERE reconciliation_id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    let approved_id: Uuid = sqlx::query_scalar(
        "INSERT INTO approved_attendance
           (reconciliation_id, employee_id, attendance_date, shift_id, approved_check_in, approved_check_out,
            check_in_source, check_out_source, check_in_location, check_out_location, status, approved_by,
            manager_note, version)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'APPROVED',$11,$12,$13) RETURNING id",
    )
    .bind(id)
    .bind(&rec.employee_id)
    .bind(rec.attendance_date)
    .bind(rec.shift_id)
    .bind(resolved.check_in)
    .bind(resolved.check_out)
    .bind(resolved.source_of("check_in"))
    .bind(resolved.source_of("check_out"))
    .bind(&resolved.check_in_location)
    .bind(&resolved.check_out_location)
    .bind(user_id)
    .bind(req.manager_note.as_deref().filter(|n| !n.trim().is_empty()))
    .bind(version)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.code().as_deref() == Some("23P01") => AppError::InvalidState(
            "Phiên này trùng giờ (overlaps) với một phiên đã duyệt khác của cùng nhân viên; giờ công sẽ bị tính hai lần".into(),
        ),
        _ => AppError::Db(e),
    })?;

    for s in &resolved.selections {
        sqlx::query(
            "INSERT INTO attendance_field_selections
               (approved_attendance_id, field_name, selected_source, source_raw_record_id, original_value,
                approved_value, modified_by, modification_reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(approved_id)
        .bind(s.field_name)
        .bind(&s.selected_source)
        .bind(s.source_raw_record_id)
        .bind(&s.original_value)
        .bind(&s.approved_value)
        .bind(user_id)
        .bind(if s.selected_source == "MANUAL" { req.reason.as_deref() } else { None })
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE reconciliation_sources SET is_selected = (raw_record_id = ANY($2)) WHERE reconciliation_id = $1 AND is_active",
    )
    .bind(id)
    .bind(resolved.selected_record_ids())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE attendance_reconciliation SET status = 'APPROVED', source_changed = FALSE, rejection_reason = NULL,
         updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    let reason = req.reason.as_deref().or(req.manager_note.as_deref());
    log(&mut tx, id, Some(approved_id), "APPROVE", rec.status, ReconStatus::Approved, user_id, reason).await?;
    tx.commit().await?;
    Ok(approved_id)
}

pub async fn keep_pending(pool: &PgPool, id: Uuid, user_id: Uuid, note: Option<&str>) -> Result<()> {
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let rec = lock(&mut tx, id).await?;
    if matches!(rec.status, ReconStatus::Approved | ReconStatus::Rejected) {
        return Err(AppError::InvalidState("Hãy mở lại phiên trước".into()));
    }
    set_status(&mut tx, id, ReconStatus::Pending, None).await?;
    log(&mut tx, id, None, "KEEP_PENDING", rec.status, ReconStatus::Pending, user_id, note).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn reject(pool: &PgPool, id: Uuid, user_id: Uuid, reason: &str) -> Result<()> {
    let reason = require_reason(reason, "đánh dấu không hợp lệ")?;
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let rec = lock(&mut tx, id).await?;
    if matches!(rec.status, ReconStatus::Approved | ReconStatus::Rejected) {
        return Err(AppError::InvalidState("Hãy mở lại phiên trước".into()));
    }
    set_status(&mut tx, id, ReconStatus::Rejected, Some(&reason)).await?;
    log(&mut tx, id, None, "REJECT", rec.status, ReconStatus::Rejected, user_id, Some(&reason)).await?;
    tx.commit().await?;
    Ok(())
}

/// Invalidates the current approval (kept as SUPERSEDED version) until the record is approved again.
pub async fn reopen(pool: &PgPool, id: Uuid, user_id: Uuid, reason: &str) -> Result<()> {
    let reason = require_reason(reason, "mở lại phiên")?;
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let rec = lock(&mut tx, id).await?;
    if !matches!(rec.status, ReconStatus::Approved | ReconStatus::Rejected) {
        return Err(AppError::InvalidState("Chỉ mở lại được phiên đã duyệt hoặc đã đánh dấu không hợp lệ".into()));
    }
    let superseded: Option<Uuid> = sqlx::query_scalar(
        "UPDATE approved_attendance SET status = 'SUPERSEDED' WHERE reconciliation_id = $1 AND status = 'APPROVED' RETURNING id",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    set_status(&mut tx, id, ReconStatus::Reopened, None).await?;
    log(&mut tx, id, superseded, "REOPEN", rec.status, ReconStatus::Reopened, user_id, Some(&reason)).await?;
    tx.commit().await?;
    Ok(())
}
