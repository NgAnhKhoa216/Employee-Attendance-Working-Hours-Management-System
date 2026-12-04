//! Late arrival and missing check-in/out, measured against each employee's assigned shift.
//!
//! Uses the current (active, not rejected) QR and CHECKIN/OUT records, so it works before approval:
//! the first check-in and last check-out of the day across both sources.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde::Serialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::{local_offset, Ts};
use crate::service::reconciliation::{authorize, ReconFilter};
use crate::{AppError, Result};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct DayFlags {
    /// Minutes after shift start, only when beyond the shift's allowed lateness.
    pub late_minutes: Option<i64>,
    pub missing_check_in: bool,
    pub missing_check_out: bool,
    /// Scheduled, no attendance record and no leave.
    pub absent: bool,
    pub on_leave: bool,
    /// Attendance records but no shift assigned: lateness cannot be judged.
    pub no_shift: bool,
}

/// `shift` is (start, allowed lateness in minutes). `attended`: the day has any QR/CHECKIN/OUT record.
pub fn evaluate(shift: Option<(Ts, i64)>, check_in: Option<Ts>, check_out: Option<Ts>, attended: bool, on_leave: bool) -> DayFlags {
    if !attended {
        return DayFlags { absent: shift.is_some() && !on_leave, on_leave, ..Default::default() };
    }
    let late_minutes = match (shift, check_in) {
        (Some((start, grace)), Some(ci)) => Some((ci - start).num_minutes()).filter(|m| *m > grace),
        _ => None,
    };
    DayFlags {
        late_minutes,
        missing_check_in: check_in.is_none(),
        missing_check_out: check_out.is_none(),
        absent: false,
        on_leave,
        no_shift: shift.is_none(),
    }
}

/// Shift start/end as instants; an end at or before the start is the next day.
pub fn shift_bounds(date: NaiveDate, start: NaiveTime, end: NaiveTime) -> (Ts, Ts) {
    let at = |d: NaiveDate, t| d.and_time(t).and_local_timezone(local_offset()).unwrap();
    let end_date = if end <= start { date + Duration::days(1) } else { date };
    (at(date, start), at(end_date, end))
}

#[derive(Debug, Serialize)]
pub struct DayRow {
    pub employee_id: String,
    pub employee_name: String,
    pub department: Option<String>,
    pub date: NaiveDate,
    pub shift_name: Option<String>,
    pub shift_start: Option<Ts>,
    pub shift_end: Option<Ts>,
    pub check_in: Option<Ts>,
    pub check_out: Option<Ts>,
    #[serde(flatten)]
    pub flags: DayFlags,
    /// Manager-accepted reason: the day is shown but not counted as a violation.
    pub excuse_note: Option<String>,
    pub excused_by: Option<String>,
}

impl DayRow {
    pub fn has_problem(&self) -> bool {
        let f = &self.flags;
        f.late_minutes.is_some() || f.missing_check_in || f.missing_check_out || f.absent
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Counts {
    pub scheduled_days: usize,
    pub check_in_days: usize,
    pub late: usize,
    pub late_minutes: i64,
    pub missing_check_in: usize,
    pub missing_check_out: usize,
    pub absent: usize,
    pub on_leave: usize,
    pub no_shift: usize,
    /// Problem days whose reason a manager accepted (not counted above).
    pub excused: usize,
}

impl Counts {
    fn add(&mut self, d: &DayRow) {
        self.scheduled_days += d.shift_name.is_some() as usize;
        self.check_in_days += d.check_in.is_some() as usize;
        self.on_leave += d.flags.on_leave as usize;
        self.no_shift += d.flags.no_shift as usize;
        if d.excuse_note.is_some() {
            self.excused += d.has_problem() as usize;
            return;
        }
        self.late += d.flags.late_minutes.is_some() as usize;
        self.late_minutes += d.flags.late_minutes.unwrap_or(0);
        self.missing_check_in += d.flags.missing_check_in as usize;
        self.missing_check_out += d.flags.missing_check_out as usize;
        self.absent += d.flags.absent as usize;
    }

    /// Violations counted towards repeat-offender warnings.
    pub fn violations(&self) -> usize {
        self.late + self.missing_check_in + self.missing_check_out + self.absent
    }
}

#[derive(Debug, Serialize)]
pub struct EmployeeMonitor {
    pub employee_id: String,
    pub employee_name: String,
    pub department: Option<String>,
    #[serde(flatten)]
    pub counts: Counts,
}

#[derive(Debug, Serialize)]
pub struct MonitorReport {
    pub days: Vec<DayRow>,
    pub employees: Vec<EmployeeMonitor>,
    pub totals: Counts,
}

#[derive(Default)]
struct Day {
    shift: Option<(String, Ts, Ts, i64)>,
    check_in: Option<Ts>,
    check_out: Option<Ts>,
    attended: bool,
    on_leave: bool,
    excuse: Option<(String, String)>,
}

pub async fn monitor(pool: &PgPool, f: &ReconFilter) -> Result<MonitorReport> {
    let (from, to) = f.range()?;
    let mut days: BTreeMap<(String, NaiveDate), Day> = BTreeMap::new();
    let local = |r: &sqlx::postgres::PgRow, c: &str| r.get::<Option<DateTime<Utc>>, _>(c).map(|t| t.with_timezone(&local_offset()));

    for r in sqlx::query(
        "SELECT a.employee_id, a.work_date, t.name, t.start_time, t.end_time, t.grace_minutes
         FROM shift_assignments a JOIN shift_templates t ON t.id = a.template_id
         WHERE ($1::date IS NULL OR a.work_date >= $1) AND ($2::date IS NULL OR a.work_date <= $2)",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?
    {
        let date: NaiveDate = r.get("work_date");
        let (start, end) = shift_bounds(date, r.get("start_time"), r.get("end_time"));
        days.entry((r.get("employee_id"), date)).or_default().shift =
            Some((r.get("name"), start, end, r.get::<i32, _>("grace_minutes") as i64));
    }

    for r in sqlx::query(
        "SELECT c.employee_id, c.attendance_date, min(r.check_in_at) AS ci, max(r.check_out_at) AS co
         FROM attendance_reconciliation c
         JOIN reconciliation_sources s ON s.reconciliation_id = c.id AND s.is_active
         JOIN raw_attendance_records r ON r.id = s.raw_record_id
         WHERE c.session_kind = 'ATTENDANCE' AND c.status <> 'REJECTED'
           AND ($1::date IS NULL OR c.attendance_date >= $1) AND ($2::date IS NULL OR c.attendance_date <= $2)
         GROUP BY c.employee_id, c.attendance_date",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?
    {
        let d = days.entry((r.get("employee_id"), r.get("attendance_date"))).or_default();
        d.attended = true;
        d.check_in = local(&r, "ci");
        d.check_out = local(&r, "co");
    }

    for r in sqlx::query(
        "SELECT DISTINCT employee_id, attendance_date FROM raw_attendance_records
         WHERE record_type = 'LEAVE' AND employee_id IS NOT NULL AND attendance_date IS NOT NULL
           AND ($1::date IS NULL OR attendance_date >= $1) AND ($2::date IS NULL OR attendance_date <= $2)",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?
    {
        days.entry((r.get("employee_id"), r.get("attendance_date"))).or_default().on_leave = true;
    }

    for r in sqlx::query(
        "SELECT x.employee_id, x.work_date, x.note, u.display_name
         FROM attendance_excuses x JOIN app_users u ON u.id = x.excused_by
         WHERE ($1::date IS NULL OR x.work_date >= $1) AND ($2::date IS NULL OR x.work_date <= $2)",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?
    {
        if let Some(d) = days.get_mut(&(r.get("employee_id"), r.get("work_date"))) {
            d.excuse = Some((r.get("note"), r.get("display_name")));
        }
    }

    let names: BTreeMap<String, (String, Option<String>, Option<String>)> =
        sqlx::query("SELECT employee_id, full_name, department, workplace FROM employees")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| (r.get("employee_id"), (r.get("full_name"), r.get("department"), r.get("workplace"))))
            .collect();

    let text = |o: &Option<String>| o.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
    let (want_id, want_name, want_dept) = (text(&f.employee_id), text(&f.employee_name), text(&f.department));
    let keep: HashSet<&String> = names
        .iter()
        .filter(|(id, (name, dept, _))| {
            want_id.as_ref().is_none_or(|w| id.to_lowercase() == *w)
                && want_name.as_ref().is_none_or(|w| name.to_lowercase().contains(w.as_str()))
                && want_dept.as_ref().is_none_or(|w| dept.as_deref().unwrap_or("").to_lowercase().contains(w.as_str()))
        })
        .map(|(id, _)| id)
        .collect();

    let mut rows = Vec::new();
    for ((emp, date), d) in days {
        if !keep.contains(&emp) {
            continue;
        }
        let flags = evaluate(d.shift.as_ref().map(|s| (s.1, s.3)), d.check_in, d.check_out, d.attended, d.on_leave);
        let (name, dept, place) = &names[&emp];
        rows.push(DayRow {
            employee_name: name.clone(),
            department: dept.clone().or_else(|| place.clone()),
            employee_id: emp,
            date,
            shift_name: d.shift.as_ref().map(|s| s.0.clone()),
            shift_start: d.shift.as_ref().map(|s| s.1),
            shift_end: d.shift.as_ref().map(|s| s.2),
            check_in: d.check_in,
            check_out: d.check_out,
            flags,
            excuse_note: d.excuse.as_ref().map(|x| x.0.clone()),
            excused_by: d.excuse.map(|x| x.1),
        });
    }

    let mut totals = Counts::default();
    let mut per: BTreeMap<&str, EmployeeMonitor> = BTreeMap::new();
    for d in &rows {
        totals.add(d);
        per.entry(&d.employee_id)
            .or_insert_with(|| EmployeeMonitor {
                employee_id: d.employee_id.clone(),
                employee_name: d.employee_name.clone(),
                department: d.department.clone(),
                counts: Counts::default(),
            })
            .counts
            .add(d);
    }
    let mut employees: Vec<EmployeeMonitor> = per.into_values().collect();
    employees.sort_by(|a, b| {
        b.counts.violations().cmp(&a.counts.violations()).then(b.counts.late_minutes.cmp(&a.counts.late_minutes))
    });
    Ok(MonitorReport { days: rows, employees, totals })
}

/// Accepts (note given) or withdraws (None / blank) the reason for one employee-day.
pub async fn excuse(pool: &PgPool, user_id: Uuid, employee_id: &str, date: NaiveDate, note: Option<&str>) -> Result<()> {
    let mut tx = pool.begin().await?;
    authorize(&mut tx, user_id).await?;
    match note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => {
            sqlx::query(
                "INSERT INTO attendance_excuses (employee_id, work_date, note, excused_by) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (employee_id, work_date) DO UPDATE SET note = $3, excused_by = $4, excused_at = now()",
            )
            .bind(employee_id)
            .bind(date)
            .bind(n)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| match &e {
                sqlx::Error::Database(d) if d.code().as_deref() == Some("23503") => AppError::NotFound(format!("nhân viên {employee_id}")),
                _ => e.into(),
            })?;
        }
        None => {
            sqlx::query("DELETE FROM attendance_excuses WHERE employee_id = $1 AND work_date = $2")
                .bind(employee_id)
                .bind(date)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Writes the problem days (including excused ones) and the per-employee totals to an .xlsx file.
pub fn export_xlsx(r: &MonitorReport, path: &std::path::Path) -> Result<()> {
    use rust_xlsxwriter::{Format, Workbook};
    let err = |e: rust_xlsxwriter::XlsxError| AppError::InvalidState(format!("Không ghi được file Excel: {e}"));
    let bold = Format::new().set_bold();
    let hm = |t: &Option<Ts>| t.map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
    let mut wb = Workbook::new();

    let ws = wb.add_worksheet().set_name("Vi phạm").map_err(err)?;
    let head = ["Ngày", "Mã NV", "Tên nhân viên", "Bộ phận", "Ca", "Giờ ca", "Check-in", "Check-out", "Trễ (phút)", "Vấn đề", "Lý do được chấp nhận", "Người duyệt"];
    for (c, h) in head.iter().enumerate() {
        ws.write_with_format(0, c as u16, *h, &bold).map_err(err)?;
    }
    for (i, d) in r.days.iter().filter(|d| d.has_problem()).enumerate() {
        let f = &d.flags;
        let problems: Vec<&str> = [
            (f.late_minutes.is_some(), "Đi trễ"),
            (f.missing_check_in, "Quên check-in"),
            (f.missing_check_out, "Quên check-out"),
            (f.absent, "Không chấm công"),
        ]
        .into_iter()
        .filter_map(|(on, s)| on.then_some(s))
        .collect();
        let row = i as u32 + 1;
        let shift = d.shift_start.map(|s| format!("{}-{}", hm(&Some(s)), hm(&d.shift_end))).unwrap_or_default();
        let cells = [
            d.date.format("%d/%m/%Y").to_string(),
            d.employee_id.clone(),
            d.employee_name.clone(),
            d.department.clone().unwrap_or_default(),
            d.shift_name.clone().unwrap_or_default(),
            shift,
            hm(&d.check_in),
            hm(&d.check_out),
        ];
        for (c, v) in cells.iter().enumerate() {
            ws.write(row, c as u16, v).map_err(err)?;
        }
        if let Some(m) = f.late_minutes {
            ws.write(row, 8, m as f64).map_err(err)?;
        }
        ws.write(row, 9, problems.join(", ")).map_err(err)?;
        ws.write(row, 10, d.excuse_note.clone().unwrap_or_default()).map_err(err)?;
        ws.write(row, 11, d.excused_by.clone().unwrap_or_default()).map_err(err)?;
    }
    ws.autofit();

    let ws = wb.add_worksheet().set_name("Theo nhân viên").map_err(err)?;
    let head = ["Mã NV", "Tên nhân viên", "Bộ phận", "Số lần trễ", "Tổng phút trễ", "Quên check-in", "Quên check-out", "Không chấm công", "Tổng vi phạm", "Có lý do", "Ngày có ca", "Ngày check-in"];
    for (c, h) in head.iter().enumerate() {
        ws.write_with_format(0, c as u16, *h, &bold).map_err(err)?;
    }
    for (i, e) in r.employees.iter().enumerate() {
        let row = i as u32 + 1;
        ws.write(row, 0, &e.employee_id).map_err(err)?;
        ws.write(row, 1, &e.employee_name).map_err(err)?;
        ws.write(row, 2, e.department.clone().unwrap_or_default()).map_err(err)?;
        let c = &e.counts;
        let nums = [c.late, c.late_minutes as usize, c.missing_check_in, c.missing_check_out, c.absent, c.violations(), c.excused, c.scheduled_days, c.check_in_days];
        for (k, n) in nums.iter().enumerate() {
            ws.write(row, 3 + k as u16, *n as f64).map_err(err)?;
        }
    }
    ws.autofit();
    wb.save(path).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(d: u32, h: u32, m: u32) -> Ts {
        NaiveDate::from_ymd_opt(2026, 11, d).unwrap().and_hms_opt(h, m, 0).unwrap().and_local_timezone(local_offset()).unwrap()
    }

    #[test]
    fn late_is_judged_against_shift_start_with_grace() {
        let shift = Some((t(2, 7, 0), 5));
        assert_eq!(evaluate(shift, Some(t(2, 7, 5)), Some(t(2, 15, 0)), true, false), DayFlags::default());
        assert_eq!(evaluate(shift, Some(t(2, 7, 6)), Some(t(2, 15, 0)), true, false).late_minutes, Some(6));
        assert_eq!(evaluate(shift, Some(t(2, 6, 30)), Some(t(2, 15, 0)), true, false).late_minutes, None);
    }

    #[test]
    fn missing_punches_absence_leave_and_unscheduled_days() {
        let shift = Some((t(2, 7, 0), 0));
        let f = evaluate(shift, None, Some(t(2, 15, 0)), true, false);
        assert!(f.missing_check_in && !f.missing_check_out && f.late_minutes.is_none());
        let f = evaluate(shift, Some(t(2, 7, 30)), None, true, false);
        assert!(f.missing_check_out && f.late_minutes == Some(30));
        assert!(evaluate(shift, None, None, false, false).absent);
        let f = evaluate(shift, None, None, false, true);
        assert!(f.on_leave && !f.absent);
        let f = evaluate(None, Some(t(2, 9, 0)), Some(t(2, 17, 0)), true, false);
        assert!(f.no_shift && f.late_minutes.is_none());
    }

    #[test]
    fn overnight_shift_ends_next_day() {
        let d = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let (s, e) = shift_bounds(d, NaiveTime::from_hms_opt(18, 30, 0).unwrap(), NaiveTime::from_hms_opt(5, 0, 0).unwrap());
        assert_eq!((s, e), (t(1, 18, 30), t(2, 5, 0)));
    }
}
