//! Official working hours. Input is approved sessions only (callers read `approved_attendance`
//! rows with status APPROVED); QR and CHECKIN/OUT durations are never added together.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use uuid::Uuid;

use crate::domain::Ts;

#[derive(Debug, Clone)]
pub struct ApprovedSession {
    pub approved_id: Uuid,
    pub reconciliation_id: Uuid,
    pub employee_id: String,
    pub check_in: Ts,
    pub check_out: Ts,
    pub break_minutes: i64,
}

/// Actual Working Duration = Approved Check-out - Approved Check-in - Applicable Break (never negative).
pub fn worked_minutes(check_in: Ts, check_out: Ts, break_minutes: i64) -> i64 {
    ((check_out - check_in).num_minutes() - break_minutes).max(0)
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct EmployeeHours {
    pub employee_id: String,
    pub approved_minutes: i64,
    pub approved_sessions: usize,
    /// Sessions ignored because they repeat a reconciliation or overlap an already counted session.
    pub skipped_duplicates: usize,
}

/// Totals per employee. Each reconciliation counts once and overlapping time is never counted twice
/// (the database also forbids overlapping approvals; this is a second guard).
pub fn totals(sessions: &[ApprovedSession]) -> Vec<EmployeeHours> {
    let mut sorted: Vec<&ApprovedSession> = sessions.iter().collect();
    sorted.sort_by(|a, b| (&a.employee_id, a.check_in).cmp(&(&b.employee_id, b.check_in)));

    let mut seen_recon = HashSet::new();
    let mut last_out: HashMap<&str, Ts> = HashMap::new();
    let mut out: Vec<EmployeeHours> = Vec::new();

    for s in sorted {
        if out.last().map_or(true, |e| e.employee_id != s.employee_id) {
            out.push(EmployeeHours { employee_id: s.employee_id.clone(), ..Default::default() });
        }
        let e = out.last_mut().unwrap();
        let overlaps = last_out.get(s.employee_id.as_str()).is_some_and(|prev| s.check_in < *prev);
        if !seen_recon.insert(s.reconciliation_id) || overlaps {
            e.skipped_duplicates += 1;
            continue;
        }
        last_out.insert(&s.employee_id, s.check_out);
        e.approved_minutes += worked_minutes(s.check_in, s.check_out, s.break_minutes);
        e.approved_sessions += 1;
    }
    out
}
