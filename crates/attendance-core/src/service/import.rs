//! Import: preview (no writes) and commit (raw layer + candidate creation / re-import handling).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Serialize;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::domain::{ReconStatus, RecordType, SourceRecord};
use crate::excel::{self, ColumnMapping, ParsedRow, ParsedWorkbook, SheetInfo};
use crate::matching::{build_candidates, CandidatePlan};
use crate::Result;

#[derive(Debug, Serialize)]
pub struct RowIssue {
    pub worksheet: String,
    pub row_number: i32,
    pub employee_id: Option<String>,
    pub messages: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ImportPreview {
    pub file_name: String,
    pub file_hash: String,
    pub previously_imported_at: Option<chrono::DateTime<chrono::Utc>>,
    pub sheets: Vec<SheetInfo>,
    pub total_rows: usize,
    pub counts_by_type: BTreeMap<String, usize>,
    pub error_rows: Vec<RowIssue>,
    pub warning_rows: Vec<RowIssue>,
    pub sample_rows: Vec<ParsedRow>,
    pub candidate_count: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct ImportResult {
    pub batch_id: Uuid,
    pub raw_records: usize,
    pub error_rows: usize,
    pub candidates_created: usize,
    pub candidates_updated: usize,
    pub candidates_unchanged: usize,
    /// Approved sessions whose source data changed: flagged, approval untouched.
    pub approved_flagged: usize,
}

pub fn preview_rows(wb: &ParsedWorkbook, file_name: &str) -> ImportPreview {
    let issue = |r: &ParsedRow, m: &[String]| RowIssue {
        worksheet: r.worksheet.clone(),
        row_number: r.row_number,
        employee_id: r.employee_id.clone(),
        messages: m.to_vec(),
    };
    let mut counts = BTreeMap::new();
    for r in &wb.rows {
        *counts.entry(r.record_type.as_str().to_string()).or_insert(0) += 1;
    }
    ImportPreview {
        file_name: file_name.to_string(),
        file_hash: wb.file_hash.clone(),
        previously_imported_at: None,
        sheets: wb.sheets.clone(),
        total_rows: wb.rows.len(),
        counts_by_type: counts,
        error_rows: wb.rows.iter().filter(|r| !r.errors.is_empty()).map(|r| issue(r, &r.errors)).collect(),
        warning_rows: wb.rows.iter().filter(|r| !r.warnings.is_empty()).map(|r| issue(r, &r.warnings)).collect(),
        sample_rows: wb.rows.iter().filter(|r| r.record_type != RecordType::Empty).take(50).cloned().collect(),
        candidate_count: build_candidates(&to_source_records(&wb.rows, &HashMap::new())).len(),
    }
}

pub async fn preview(pool: &PgPool, path: &Path, mapping: &ColumnMapping) -> Result<ImportPreview> {
    let wb = excel::read_workbook(path, mapping)?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut p = preview_rows(&wb, &name);
    p.previously_imported_at = sqlx::query_scalar(
        "SELECT max(imported_at) FROM import_batches WHERE file_hash = $1",
    )
    .bind(&wb.file_hash)
    .fetch_one(pool)
    .await?;
    Ok(p)
}

pub async fn commit(pool: &PgPool, path: &Path, mapping: &ColumnMapping, user_id: Uuid) -> Result<ImportResult> {
    let wb = excel::read_workbook(path, mapping)?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    commit_parsed(pool, &wb, &name, user_id).await
}

/// Valid, typed rows -> engine records. `ids` maps (worksheet,row) to stored raw ids; missing
/// entries get a random id (preview only).
fn to_source_records(rows: &[ParsedRow], ids: &HashMap<(String, i32), Uuid>) -> Vec<SourceRecord> {
    rows.iter()
        .filter(|r| r.is_valid() && r.record_type.source_type().is_some())
        .map(|r| SourceRecord {
            raw_id: ids.get(&(r.worksheet.clone(), r.row_number)).copied().unwrap_or_else(Uuid::new_v4),
            employee_id: r.employee_id.clone().unwrap_or_default(),
            attendance_date: r.attendance_date.expect("valid row has a date"),
            shift: r.shift_code(),
            record_type: r.record_type,
            check_in: r.check_in_at,
            check_out: r.check_out_at,
            check_in_location: r.check_in_location.clone(),
            check_out_location: r.check_out_location.clone(),
            content_hash: r.content_hash.clone(),
        })
        .collect()
}

pub async fn commit_parsed(pool: &PgPool, wb: &ParsedWorkbook, file_name: &str, user_id: Uuid) -> Result<ImportResult> {
    let mut tx = pool.begin().await?;
    let error_rows = wb.rows.iter().filter(|r| !r.is_valid()).count();
    let summary = preview_rows(wb, file_name).counts_by_type;
    let batch_id: Uuid = sqlx::query_scalar(
        "INSERT INTO import_batches (file_name, file_hash, imported_by, total_rows, error_rows, summary)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(file_name)
    .bind(&wb.file_hash)
    .bind(user_id)
    .bind(wb.rows.len() as i32)
    .bind(error_rows as i32)
    .bind(sqlx::types::Json(&summary))
    .fetch_one(&mut *tx)
    .await?;

    // Shifts and employees referenced by the file.
    let mut shift_ids: HashMap<String, Uuid> = HashMap::new();
    for r in wb.rows.iter().filter(|r| r.record_type != RecordType::Empty || r.shift_raw.is_some()) {
        let code = r.shift_code();
        if !shift_ids.contains_key(&code) {
            let id = upsert_shift(&mut tx, &code).await?;
            shift_ids.insert(code, id);
        }
    }
    for r in wb.rows.iter().filter(|r| r.is_valid()) {
        let is_department = r.worksheet.to_lowercase().contains("phòng ban") || r.worksheet.to_lowercase().contains("department");
        sqlx::query(
            "INSERT INTO employees (employee_id, full_name, workplace, department)
             VALUES ($1, $2, CASE WHEN $4 THEN NULL ELSE $3 END, CASE WHEN $4 THEN $3 ELSE NULL END)
             ON CONFLICT (employee_id) DO UPDATE SET
               full_name = EXCLUDED.full_name,
               workplace = COALESCE(EXCLUDED.workplace, employees.workplace),
               department = COALESCE(EXCLUDED.department, employees.department),
               updated_at = now()",
        )
        .bind(r.employee_id.as_deref())
        .bind(r.employee_name.clone().unwrap_or_default())
        .bind(r.workplace.as_deref())
        .bind(is_department)
        .execute(&mut *tx)
        .await?;
    }

    // Layer 1: every row, valid or not, stored verbatim.
    let mut ids = HashMap::new();
    for r in &wb.rows {
        let shift_id = (r.record_type != RecordType::Empty || r.shift_raw.is_some())
            .then(|| shift_ids.get(&r.shift_code()).copied())
            .flatten();
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO raw_attendance_records (
                import_batch_id, worksheet, row_number, employee_id, employee_name, workplace,
                attendance_date_raw, weekday_raw, shift_raw, check_in_raw, check_out_raw,
                check_in_location, check_out_location, record_type_raw, reason, original_cells,
                attendance_date, shift_id, check_in_at, check_out_at, record_type,
                validation_errors, warnings, content_hash)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24)
             RETURNING id",
        )
        .bind(batch_id)
        .bind(&r.worksheet)
        .bind(r.row_number)
        .bind(r.employee_id.as_deref().map(|s| s.chars().take(32).collect::<String>()))
        .bind(&r.employee_name)
        .bind(&r.workplace)
        .bind(&r.attendance_date_raw)
        .bind(&r.weekday_raw)
        .bind(&r.shift_raw)
        .bind(&r.check_in_raw)
        .bind(&r.check_out_raw)
        .bind(&r.check_in_location)
        .bind(&r.check_out_location)
        .bind(&r.record_type_raw)
        .bind(&r.reason)
        .bind(sqlx::types::Json(&r.original_cells))
        .bind(r.attendance_date)
        .bind(shift_id)
        .bind(r.check_in_at)
        .bind(r.check_out_at)
        .bind(r.record_type.as_str())
        .bind(&r.errors)
        .bind(&r.warnings)
        .bind(&r.content_hash)
        .fetch_one(&mut *tx)
        .await?;
        ids.insert((r.worksheet.clone(), r.row_number), id);
    }

    // Layer 2: candidates, merged with what earlier imports created.
    let records = to_source_records(&wb.rows, &ids);
    let mut result = ImportResult { batch_id, raw_records: wb.rows.len(), error_rows, ..Default::default() };
    for plan in build_candidates(&records) {
        apply_plan(&mut tx, &plan, &records, &shift_ids, batch_id, &mut result).await?;
    }

    tx.commit().await?;
    Ok(result)
}

async fn upsert_shift(tx: &mut Transaction<'_, Postgres>, code: &str) -> Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO shifts (code, name) VALUES ($1, $1)
         ON CONFLICT (code) DO UPDATE SET code = EXCLUDED.code RETURNING id",
    )
    .bind(code)
    .fetch_one(&mut **tx)
    .await?)
}

async fn apply_plan(
    tx: &mut Transaction<'_, Postgres>,
    plan: &CandidatePlan,
    records: &[SourceRecord],
    shift_ids: &HashMap<String, Uuid>,
    batch_id: Uuid,
    result: &mut ImportResult,
) -> Result<()> {
    let shift_id = shift_ids[&plan.key.shift];
    let existing = sqlx::query(
        "SELECT id, status FROM attendance_reconciliation
         WHERE employee_id = $1 AND attendance_date = $2 AND shift_id = $3 AND session_kind = $4 AND session_seq = $5
         FOR UPDATE",
    )
    .bind(&plan.key.employee_id)
    .bind(plan.key.attendance_date)
    .bind(shift_id)
    .bind(plan.session_kind.as_str())
    .bind(plan.session_seq)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(row) = existing else {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO attendance_reconciliation
               (employee_id, attendance_date, shift_id, session_kind, session_seq, status, matching_method)
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(&plan.key.employee_id)
        .bind(plan.key.attendance_date)
        .bind(shift_id)
        .bind(plan.session_kind.as_str())
        .bind(plan.session_seq)
        .bind(plan.status.as_str())
        .bind(plan.method.as_str())
        .fetch_one(&mut **tx)
        .await?;
        link_sources(tx, id, plan).await?;
        history(tx, id, "CANDIDATE_CREATED", None, plan.status.as_str(), batch_id, None).await?;
        result.candidates_created += 1;
        return Ok(());
    };

    let id: Uuid = row.get("id");
    let status: String = row.get("status");
    let old: Vec<String> = sqlx::query_scalar(
        "SELECT r.content_hash FROM reconciliation_sources s
         JOIN raw_attendance_records r ON r.id = s.raw_record_id
         WHERE s.reconciliation_id = $1 AND s.is_active ORDER BY 1",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await?;
    if old == plan.fingerprint(records) {
        result.candidates_unchanged += 1;
        return Ok(());
    }

    // Source data changed: old links stay (inactive) for audit, new records become the active sources.
    sqlx::query(
        "UPDATE reconciliation_sources SET is_active = FALSE, superseded_at = now()
         WHERE reconciliation_id = $1 AND is_active",
    )
    .bind(id)
    .execute(&mut **tx)
    .await?;
    link_sources(tx, id, plan).await?;

    if status == ReconStatus::Approved.as_str() {
        // Never overwrite an approval silently: keep it official, flag it for the manager.
        sqlx::query("UPDATE attendance_reconciliation SET source_changed = TRUE, updated_at = now() WHERE id = $1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        history(tx, id, "SOURCE_CHANGED_AFTER_APPROVAL", Some(&status), &status, batch_id,
            Some("Re-imported source data differs from the data that was approved")).await?;
        result.approved_flagged += 1;
    } else {
        sqlx::query(
            "UPDATE attendance_reconciliation SET status = $2, matching_method = $3, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(plan.status.as_str())
        .bind(plan.method.as_str())
        .execute(&mut **tx)
        .await?;
        history(tx, id, "SOURCES_UPDATED", Some(&status), plan.status.as_str(), batch_id, None).await?;
        result.candidates_updated += 1;
    }
    Ok(())
}

async fn link_sources(tx: &mut Transaction<'_, Postgres>, recon_id: Uuid, plan: &CandidatePlan) -> Result<()> {
    for (raw_id, st) in &plan.sources {
        sqlx::query("INSERT INTO reconciliation_sources (reconciliation_id, raw_record_id, source_type) VALUES ($1, $2, $3)")
            .bind(recon_id)
            .bind(raw_id)
            .bind(st.as_str())
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn history(
    tx: &mut Transaction<'_, Postgres>,
    recon_id: Uuid,
    action: &str,
    prev: Option<&str>,
    new: &str,
    batch_id: Uuid,
    reason: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO attendance_approval_history (reconciliation_id, action, previous_status, new_status, reason, import_batch_id)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(recon_id)
    .bind(action)
    .bind(prev)
    .bind(new)
    .bind(reason)
    .bind(batch_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
