//! Shift templates and the per-day shift roster (one shift per employee per day).

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::service::reconciliation::{authorize, ReconFilter};
use crate::{AppError, Result};

/// Max days one assign call may touch (a month plus slack).
const MAX_DATES: usize = 62;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShiftTemplate {
    /// None creates a new template.
    pub id: Option<Uuid>,
    pub name: String,
    pub start_time: NaiveTime,
    /// At or before `start_time`: the shift ends the next day.
    pub end_time: NaiveTime,
    pub grace_minutes: i32,
    pub is_active: bool,
}

#[derive(Debug, Serialize)]
pub struct RosterEmployee {
    pub employee_id: String,
    pub full_name: String,
    pub department: Option<String>,
    pub workplace: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Assignment {
    pub employee_id: String,
    pub work_date: NaiveDate,
    pub template_id: Uuid,
}

#[derive(Debug, Serialize)]
pub struct Roster {
    pub employees: Vec<RosterEmployee>,
    pub assignments: Vec<Assignment>,
}

pub async fn templates(pool: &PgPool) -> Result<Vec<ShiftTemplate>> {
    Ok(sqlx::query("SELECT id, name, start_time, end_time, grace_minutes, is_active FROM shift_templates ORDER BY start_time, name")
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| ShiftTemplate {
            id: Some(r.get("id")),
            name: r.get("name"),
            start_time: r.get("start_time"),
            end_time: r.get("end_time"),
            grace_minutes: r.get("grace_minutes"),
            is_active: r.get("is_active"),
        })
        .collect())
}

pub async fn save_template(pool: &PgPool, user_id: Uuid, t: &ShiftTemplate) -> Result<Uuid> {
    let name = t.name.trim();
    if name.is_empty() {
        return Err(AppError::Validation("Shift name is required".into()));
    }
    if t.start_time == t.end_time {
        return Err(AppError::Validation("Shift start and end time cannot be the same".into()));
    }
    if !(0..=240).contains(&t.grace_minutes) {
        return Err(AppError::Validation("Allowed lateness must be between 0 and 240 minutes".into()));
    }
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let res = sqlx::query_scalar(
        "INSERT INTO shift_templates (id, name, start_time, end_time, grace_minutes, is_active)
         VALUES (coalesce($6, gen_random_uuid()), $1, $2, $3, $4, $5)
         ON CONFLICT (id) DO UPDATE SET name = $1, start_time = $2, end_time = $3, grace_minutes = $4, is_active = $5
         RETURNING id",
    )
    .bind(name)
    .bind(t.start_time)
    .bind(t.end_time)
    .bind(t.grace_minutes)
    .bind(t.is_active)
    .bind(t.id)
    .fetch_one(&mut *tx)
    .await;
    let id: Uuid = match res {
        Ok(id) => id,
        Err(sqlx::Error::Database(d)) if d.code().as_deref() == Some("23505") => {
            return Err(AppError::Validation(format!("A shift named '{name}' already exists")))
        }
        Err(e) => return Err(e.into()),
    };
    tx.commit().await?;
    Ok(id)
}

/// Employees and their assigned shifts for one month.
pub async fn roster(pool: &PgPool, month: &str) -> Result<Roster> {
    let (from, to) = ReconFilter { month: Some(month.into()), ..Default::default() }.range()?;
    let employees = sqlx::query("SELECT employee_id, full_name, department, workplace FROM employees ORDER BY full_name, employee_id")
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| RosterEmployee {
            employee_id: r.get("employee_id"),
            full_name: r.get("full_name"),
            department: r.get("department"),
            workplace: r.get("workplace"),
        })
        .collect();
    let assignments = sqlx::query("SELECT employee_id, work_date, template_id FROM shift_assignments WHERE work_date BETWEEN $1 AND $2")
        .bind(from)
        .bind(to)
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| Assignment { employee_id: r.get("employee_id"), work_date: r.get("work_date"), template_id: r.get("template_id") })
        .collect();
    Ok(Roster { employees, assignments })
}

/// Sets every (employee, date) pair to `template_id`; None clears the assignment. Returns rows changed.
pub async fn assign(
    pool: &PgPool,
    user_id: Uuid,
    employee_ids: &[String],
    dates: &[NaiveDate],
    template_id: Option<Uuid>,
) -> Result<u64> {
    if dates.len() > MAX_DATES {
        return Err(AppError::Validation(format!("At most {MAX_DATES} days can be assigned at once")));
    }
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let n = match template_id {
        Some(t) => {
            let active: Option<bool> = sqlx::query_scalar("SELECT is_active FROM shift_templates WHERE id = $1")
                .bind(t)
                .fetch_optional(&mut *tx)
                .await?;
            if active != Some(true) {
                return Err(AppError::Validation("This shift does not exist or is inactive".into()));
            }
            sqlx::query(
                "INSERT INTO shift_assignments (employee_id, work_date, template_id, assigned_by)
                 SELECT e, d, $3, $4 FROM unnest($1::text[]) e CROSS JOIN unnest($2::date[]) d
                 ON CONFLICT (employee_id, work_date) DO UPDATE
                   SET template_id = EXCLUDED.template_id, assigned_by = EXCLUDED.assigned_by, assigned_at = now()
                   WHERE shift_assignments.template_id <> EXCLUDED.template_id",
            )
            .bind(employee_ids)
            .bind(dates)
            .bind(t)
            .bind(user_id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
        }
        None => sqlx::query("DELETE FROM shift_assignments WHERE employee_id = ANY($1) AND work_date = ANY($2)")
            .bind(employee_ids)
            .bind(dates)
            .execute(&mut *tx)
            .await?
            .rows_affected(),
    };
    tx.commit().await?;
    Ok(n)
}

/// Copies the shifts of the 7 days before `week_start` onto `week_start`..+6, overwriting those days.
/// `employee_ids` None copies everyone. Days without a shift in the source week are left as they are.
pub async fn copy_previous_week(pool: &PgPool, user_id: Uuid, week_start: NaiveDate, employee_ids: Option<&[String]>) -> Result<u64> {
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    let n = sqlx::query(
        "INSERT INTO shift_assignments (employee_id, work_date, template_id, assigned_by)
         SELECT a.employee_id, a.work_date + 7, a.template_id, $3
         FROM shift_assignments a JOIN shift_templates t ON t.id = a.template_id AND t.is_active
         WHERE a.work_date BETWEEN $1::date - 7 AND $1::date - 1
           AND ($2::text[] IS NULL OR a.employee_id = ANY($2))
         ON CONFLICT (employee_id, work_date) DO UPDATE
           SET template_id = EXCLUDED.template_id, assigned_by = EXCLUDED.assigned_by, assigned_at = now()
           WHERE shift_assignments.template_id <> EXCLUDED.template_id",
    )
    .bind(week_start)
    .bind(employee_ids)
    .bind(user_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(n)
}
