//! Late arrival and missing check-in/out, measured against each employee's assigned shift.
//!
//! Uses the current (active, not rejected) QR and CHECKIN/OUT records, so it works before approval:
//! the first check-in and last check-out of the day across both sources.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde::Serialize;
use sqlx::{PgPool, Row};

use crate::domain::{local_offset, Ts};
use crate::service::reconciliation::ReconFilter;
use crate::Result;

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
}

impl Counts {
    fn add(&mut self, d: &DayRow) {
        self.scheduled_days += d.shift_name.is_some() as usize;
        self.check_in_days += d.check_in.is_some() as usize;
        self.late += d.flags.late_minutes.is_some() as usize;
        self.late_minutes += d.flags.late_minutes.unwrap_or(0);
        self.missing_check_in += d.flags.missing_check_in as usize;
        self.missing_check_out += d.flags.missing_check_out as usize;
        self.absent += d.flags.absent as usize;
        self.on_leave += d.flags.on_leave as usize;
        self.no_shift += d.flags.no_shift as usize;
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
        let issues = |e: &EmployeeMonitor| e.counts.late + e.counts.missing_check_in + e.counts.missing_check_out + e.counts.absent;
        issues(b).cmp(&issues(a)).then(b.counts.late_minutes.cmp(&a.counts.late_minutes))
    });
    Ok(MonitorReport { days: rows, employees, totals })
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
