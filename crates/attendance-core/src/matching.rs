//! Layer 2: turns raw QR / CHECKIN-OUT / work-confirmation records into reconciliation candidates.
//!
//! Pure functions, no database. Records are grouped by Employee ID + Attendance Date + Shift
//! (never across employees or shifts); nothing is discarded and nothing is approved here.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Serialize;
use uuid::Uuid;

use crate::domain::{MatchingMethod, RecordType, ReconStatus, SessionKind, SourceRecord, SourceType};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct GroupKey {
    pub employee_id: String,
    pub attendance_date: NaiveDate,
    pub shift: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidatePlan {
    pub key: GroupKey,
    pub session_kind: SessionKind,
    pub session_seq: i32,
    pub status: ReconStatus,
    pub method: MatchingMethod,
    /// Every record that belongs to this candidate, in input order.
    pub sources: Vec<(Uuid, SourceType)>,
}

impl CandidatePlan {
    /// Order-independent fingerprint of the source data, used to detect changes on re-import.
    pub fn fingerprint(&self, records: &[SourceRecord]) -> Vec<String> {
        let mut hashes: Vec<String> = self
            .sources
            .iter()
            .filter_map(|(id, _)| records.iter().find(|r| r.raw_id == *id))
            .map(|r| r.content_hash.clone())
            .collect();
        hashes.sort();
        hashes
    }
}

/// Builds candidates. Leave and empty records are ignored here (they stay in the raw layer).
pub fn build_candidates(records: &[SourceRecord]) -> Vec<CandidatePlan> {
    let mut groups: BTreeMap<GroupKey, Vec<&SourceRecord>> = BTreeMap::new();
    for r in records {
        if r.record_type.source_type().is_none() {
            continue;
        }
        let key = GroupKey {
            employee_id: r.employee_id.clone(),
            attendance_date: r.attendance_date,
            shift: r.shift.clone(),
        };
        groups.entry(key).or_default().push(r);
    }

    let mut plans = Vec::new();
    for (key, recs) in groups {
        let attendance: Vec<&SourceRecord> = recs
            .iter()
            .copied()
            .filter(|r| matches!(r.record_type, RecordType::Qr | RecordType::CheckinOut))
            .collect();
        if !attendance.is_empty() {
            plans.push(plan_attendance(&key, &attendance));
        }
        // Work confirmations and unclassified rows are never merged into an ordinary session.
        for (kind, rt, method) in [
            (SessionKind::WorkConfirmation, RecordType::WorkConfirmation, MatchingMethod::WorkConfirmation),
            (SessionKind::Unclassified, RecordType::Unclassified, MatchingMethod::Unclassified),
        ] {
            for (i, r) in recs.iter().filter(|r| r.record_type == rt).enumerate() {
                let complete = matches!((r.check_in, r.check_out), (Some(a), Some(b)) if b > a);
                let status = if complete && kind == SessionKind::WorkConfirmation {
                    ReconStatus::Pending
                } else {
                    ReconStatus::NeedsReview
                };
                plans.push(CandidatePlan {
                    key: key.clone(),
                    session_kind: kind,
                    session_seq: i as i32 + 1,
                    status,
                    method,
                    sources: vec![(r.raw_id, r.record_type.source_type().unwrap())],
                });
            }
        }
    }
    plans
}

fn plan_attendance(key: &GroupKey, recs: &[&SourceRecord]) -> CandidatePlan {
    let qr = recs.iter().filter(|r| r.record_type == RecordType::Qr).count();
    let ci = recs.len() - qr;
    let sources = recs
        .iter()
        .map(|r| (r.raw_id, r.record_type.source_type().unwrap()))
        .collect();

    let method = match (qr, ci) {
        (1, 1) => MatchingMethod::QrCheckinPair,
        (1, 0) => MatchingMethod::QrOnly,
        (0, 1) => MatchingMethod::CheckinOnly,
        _ => MatchingMethod::MultipleCandidates,
    };

    let any_time = recs.iter().any(|r| r.has_any_time());
    let any_in = recs.iter().any(|r| r.check_in.is_some());
    let any_out = recs.iter().any(|r| r.check_out.is_some());
    let inconsistent = recs
        .iter()
        .any(|r| matches!((r.check_in, r.check_out), (Some(a), Some(b)) if b <= a));

    let (method, status) = if !any_time {
        // Neither source has times: no completed session can be built.
        (MatchingMethod::NoTimeData, ReconStatus::NeedsReview)
    } else if method == MatchingMethod::MultipleCandidates {
        (method, ReconStatus::Ambiguous)
    } else if !any_in || !any_out || inconsistent {
        (method, ReconStatus::NeedsReview)
    } else if method == MatchingMethod::QrCheckinPair {
        (method, ReconStatus::Matched)
    } else {
        (method, ReconStatus::Pending)
    };

    CandidatePlan {
        key: key.clone(),
        session_kind: SessionKind::Attendance,
        session_seq: 1,
        status,
        method,
        sources,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LocationMatch {
    Same,
    Different,
    Missing,
}

/// Field-by-field comparison of a QR record against a CHECKIN/OUT record.
/// Differences are CHECKIN/OUT minus QR, in minutes, computed on full date-times (overnight safe).
#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    pub qr_record_id: Uuid,
    pub checkin_record_id: Uuid,
    pub check_in_diff_minutes: Option<i64>,
    pub check_out_diff_minutes: Option<i64>,
    pub qr_duration_minutes: Option<i64>,
    pub checkin_duration_minutes: Option<i64>,
    pub duration_diff_minutes: Option<i64>,
    pub check_in_location: LocationMatch,
    pub check_out_location: LocationMatch,
}

pub fn compare(qr: &SourceRecord, ci: &SourceRecord) -> Comparison {
    let diff = |a: Option<crate::domain::Ts>, b: Option<crate::domain::Ts>| match (a, b) {
        (Some(a), Some(b)) => Some((b - a).num_minutes()),
        _ => None,
    };
    let (qd, cd) = (qr.duration_minutes(), ci.duration_minutes());
    Comparison {
        qr_record_id: qr.raw_id,
        checkin_record_id: ci.raw_id,
        check_in_diff_minutes: diff(qr.check_in, ci.check_in),
        check_out_diff_minutes: diff(qr.check_out, ci.check_out),
        qr_duration_minutes: qd,
        checkin_duration_minutes: cd,
        duration_diff_minutes: qd.zip(cd).map(|(q, c)| c - q),
        check_in_location: location_match(&qr.check_in_location, &ci.check_in_location),
        check_out_location: location_match(&qr.check_out_location, &ci.check_out_location),
    }
}

/// Every QR x CHECKIN/OUT pairing in a candidate; for ambiguous groups this is the analysis the
/// manager uses to pick records manually.
pub fn compare_all(records: &[SourceRecord]) -> Vec<Comparison> {
    let qrs = records.iter().filter(|r| r.record_type == RecordType::Qr);
    qrs.flat_map(|q| {
        records
            .iter()
            .filter(|r| r.record_type == RecordType::CheckinOut)
            .map(move |c| compare(q, c))
    })
    .collect()
}

pub fn normalize_location(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn location_match(a: &Option<String>, b: &Option<String>) -> LocationMatch {
    match (a.as_deref().filter(|s| !s.trim().is_empty()), b.as_deref().filter(|s| !s.trim().is_empty())) {
        (Some(a), Some(b)) if normalize_location(a) == normalize_location(b) => LocationMatch::Same,
        (Some(_), Some(_)) => LocationMatch::Different,
        _ => LocationMatch::Missing,
    }
}
