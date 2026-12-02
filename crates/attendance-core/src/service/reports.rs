//! Official working hours (approved_attendance only) and dashboard metrics.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgPool, Row};

use crate::domain::{local_offset, ReconStatus};
use crate::hours::{self, ApprovedSession};
use crate::service::reconciliation::{load_items, summarize, ReconFilter, ReconSummary};
use crate::Result;

#[derive(Debug, Serialize)]
pub struct EmployeeReport {
    pub employee_id: String,
    pub employee_name: String,
    pub department: Option<String>,
    pub workplace: Option<String>,
    pub approved_sessions: usize,
    pub approved_minutes: i64,
    /// Candidates not yet approved (shown with their status, never counted in hours).
    pub status_counts: BTreeMap<String, usize>,
    pub unapproved: usize,
}

#[derive(Debug, Serialize)]
pub struct WorkingHoursReport {
    pub employees: Vec<EmployeeReport>,
    pub total_approved_minutes: i64,
    pub total_approved_sessions: usize,
    /// True when the period still has candidates that are not approved/rejected: totals are not final.
    pub has_unapproved: bool,
    pub unapproved_count: usize,
}

pub async fn approved_sessions(pool: &PgPool, f: &ReconFilter) -> Result<Vec<ApprovedSession>> {
    let (from, to) = f.range()?;
    Ok(sqlx::query(
        "SELECT a.id, a.reconciliation_id, a.employee_id, a.approved_check_in, a.approved_check_out, s.break_minutes
         FROM approved_attendance a JOIN shifts s ON s.id = a.shift_id
         WHERE a.status = 'APPROVED'
           AND ($1::date IS NULL OR a.attendance_date >= $1)
           AND ($2::date IS NULL OR a.attendance_date <= $2)
           AND ($3::text IS NULL OR a.employee_id = $3)",
    )
    .bind(from)
    .bind(to)
    .bind(f.employee_id.as_deref().filter(|s| !s.trim().is_empty()))
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| ApprovedSession {
        approved_id: r.get("id"),
        reconciliation_id: r.get("reconciliation_id"),
        employee_id: r.get("employee_id"),
        check_in: r.get::<DateTime<Utc>, _>("approved_check_in").with_timezone(&local_offset()),
        check_out: r.get::<DateTime<Utc>, _>("approved_check_out").with_timezone(&local_offset()),
        break_minutes: r.get::<i32, _>("break_minutes") as i64,
    })
    .collect())
}

pub async fn working_hours(pool: &PgPool, f: &ReconFilter) -> Result<WorkingHoursReport> {
    let items = load_items(pool, f, None).await?;
    let allowed: std::collections::HashSet<uuid::Uuid> = items.iter().map(|i| i.id).collect();
    // Only sessions whose candidate passes the filter (department, workplace, ...) are counted.
    let sessions: Vec<ApprovedSession> = approved_sessions(pool, f)
        .await?
        .into_iter()
        .filter(|s| allowed.contains(&s.reconciliation_id))
        .collect();
    let totals: BTreeMap<String, hours::EmployeeHours> =
        hours::totals(&sessions).into_iter().map(|h| (h.employee_id.clone(), h)).collect();

    let mut employees: BTreeMap<String, EmployeeReport> = BTreeMap::new();
    for i in &items {
        let e = employees.entry(i.employee_id.clone()).or_insert_with(|| EmployeeReport {
            employee_id: i.employee_id.clone(),
            employee_name: i.employee_name.clone(),
            department: i.department.clone(),
            workplace: i.workplace.clone(),
            approved_sessions: 0,
            approved_minutes: 0,
            status_counts: BTreeMap::new(),
            unapproved: 0,
        });
        *e.status_counts.entry(i.status.clone()).or_insert(0) += 1;
        if is_unapproved(&i.status) {
            e.unapproved += 1;
        }
    }
    for (id, h) in totals {
        if let Some(e) = employees.get_mut(&id) {
            e.approved_minutes = h.approved_minutes;
            e.approved_sessions = h.approved_sessions;
        }
    }
    let employees: Vec<EmployeeReport> = employees.into_values().collect();
    let unapproved_count = employees.iter().map(|e| e.unapproved).sum();
    Ok(WorkingHoursReport {
        total_approved_minutes: employees.iter().map(|e| e.approved_minutes).sum(),
        total_approved_sessions: employees.iter().map(|e| e.approved_sessions).sum(),
        has_unapproved: unapproved_count > 0,
        unapproved_count,
        employees,
    })
}

fn is_unapproved(status: &str) -> bool {
    !matches!(ReconStatus::parse(status), Some(ReconStatus::Approved | ReconStatus::Rejected))
}

#[derive(Debug, Serialize)]
pub struct Dashboard {
    /// Distinct imported records (re-importing the same rows does not inflate it).
    pub total_imported_records: i64,
    pub imported_by_type: BTreeMap<String, i64>,
    pub total_candidates: usize,
    pub reconciliation: ReconSummary,
    pub total_approved_sessions: usize,
    pub total_approved_minutes: i64,
    pub pending_approvals: usize,
    pub has_unapproved: bool,
}

pub async fn dashboard(pool: &PgPool, f: &ReconFilter) -> Result<Dashboard> {
    let (from, to) = f.range()?;
    let mut imported_by_type = BTreeMap::new();
    for r in sqlx::query(
        "SELECT record_type, count(DISTINCT content_hash) AS n FROM raw_attendance_records
         WHERE record_type <> 'EMPTY'
           AND ($1::date IS NULL OR attendance_date >= $1) AND ($2::date IS NULL OR attendance_date <= $2)
         GROUP BY record_type",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?
    {
        imported_by_type.insert(r.get::<String, _>("record_type"), r.get::<i64, _>("n"));
    }
    let items = load_items(pool, f, None).await?;
    let summary = summarize(&items);
    let report = working_hours(pool, f).await?;
    Ok(Dashboard {
        total_imported_records: imported_by_type.values().sum(),
        imported_by_type,
        total_candidates: items.len(),
        pending_approvals: items.iter().filter(|i| is_unapproved(&i.status)).count(),
        has_unapproved: report.has_unapproved || summary.approved_with_changed_sources > 0,
        reconciliation: summary,
        total_approved_sessions: report.total_approved_sessions,
        total_approved_minutes: report.total_approved_minutes,
    })
}
