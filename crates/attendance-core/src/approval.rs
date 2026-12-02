//! Layer 3 rules: resolves a manager decision (approve one source, or custom merge field by field)
//! into the values of an approved session, keeping the origin of every field. Pure, no database.

use chrono::{DateTime, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::domain::{local_offset, RecordType, SourceRecord, SourceType, Ts};

pub const MAX_SESSION_HOURS: i64 = 24;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FieldChoice {
    /// Take the value from this raw record (must belong to the candidate).
    FromRecord { raw_record_id: Uuid },
    /// Manager-entered value. Datetimes: RFC 3339 or local `YYYY-MM-DDTHH:MM`.
    Manual { value: String },
    /// Leave empty (locations only).
    Empty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ApprovalDecision {
    /// "Approve QR" / "Approve CHECKIN/OUT": every field from the single record of that source.
    ApproveSource { source: SourceType },
    CustomMerge {
        check_in: FieldChoice,
        check_out: FieldChoice,
        check_in_location: FieldChoice,
        check_out_location: FieldChoice,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub decision: ApprovalDecision,
    /// Required when any field is manually adjusted.
    pub reason: Option<String>,
    pub manager_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldSelection {
    pub field_name: &'static str,
    /// QR, CHECKIN_OUT, WORK_CONFIRMATION, UNCLASSIFIED, MANUAL or NONE.
    pub selected_source: String,
    pub source_raw_record_id: Option<Uuid>,
    pub original_value: Option<String>,
    pub approved_value: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedApproval {
    pub check_in: Ts,
    pub check_out: Ts,
    pub check_in_location: Option<String>,
    pub check_out_location: Option<String>,
    pub selections: Vec<FieldSelection>,
    pub has_manual: bool,
}

impl ResolvedApproval {
    pub fn source_of(&self, field: &str) -> &str {
        self.selections
            .iter()
            .find(|s| s.field_name == field)
            .map(|s| s.selected_source.as_str())
            .unwrap_or("NONE")
    }

    pub fn selected_record_ids(&self) -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = self.selections.iter().filter_map(|s| s.source_raw_record_id).collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum ApprovalError {
    #[error("Candidate has no {0} record; use Custom Merge")]
    NoSuchSource(String),
    #[error("Candidate has {0} {1} records; pick the records field by field with Custom Merge")]
    AmbiguousSource(usize, String),
    #[error("Record {0} does not belong to this candidate")]
    ForeignRecord(Uuid),
    #[error("The selected source has no value for {0}")]
    MissingValue(&'static str),
    #[error("Invalid date-time for {0}: '{1}'")]
    InvalidDateTime(&'static str, String),
    #[error("{0} is required and cannot be left empty")]
    Required(&'static str),
    #[error("Check-out must be after check-in")]
    CheckOutBeforeCheckIn,
    #[error("Session is longer than {MAX_SESSION_HOURS} hours")]
    TooLong,
    #[error("A reason is required for manual adjustments")]
    ReasonRequired,
}

pub fn resolve(records: &[SourceRecord], req: &ApprovalRequest) -> Result<ResolvedApproval, ApprovalError> {
    let (ci, co, cil, col) = match &req.decision {
        ApprovalDecision::ApproveSource { source } => {
            let matching: Vec<&SourceRecord> = records
                .iter()
                .filter(|r| r.record_type.source_type() == Some(*source))
                .collect();
            let rec = match matching.as_slice() {
                [] => return Err(ApprovalError::NoSuchSource(source.to_string())),
                [one] => *one,
                many => return Err(ApprovalError::AmbiguousSource(many.len(), source.to_string())),
            };
            let pick = FieldChoice::FromRecord { raw_record_id: rec.raw_id };
            (pick.clone(), pick.clone(), pick.clone(), pick)
        }
        ApprovalDecision::CustomMerge { check_in, check_out, check_in_location, check_out_location } => (
            check_in.clone(),
            check_out.clone(),
            check_in_location.clone(),
            check_out_location.clone(),
        ),
    };

    let find = |id: Uuid| records.iter().find(|r| r.raw_id == id).ok_or(ApprovalError::ForeignRecord(id));

    let time_field = |field: &'static str, choice: &FieldChoice, get: fn(&SourceRecord) -> Option<Ts>| {
        match choice {
            FieldChoice::FromRecord { raw_record_id } => {
                let r = find(*raw_record_id)?;
                let v = get(r).ok_or(ApprovalError::MissingValue(field))?;
                Ok((v, sel(field, src_name(r.record_type), Some(r.raw_id), Some(v.to_rfc3339()), Some(v.to_rfc3339()))))
            }
            FieldChoice::Manual { value } => {
                let v = parse_manual_datetime(value).ok_or_else(|| ApprovalError::InvalidDateTime(field, value.clone()))?;
                Ok((v, sel(field, "MANUAL", None, None, Some(v.to_rfc3339()))))
            }
            FieldChoice::Empty => Err(ApprovalError::Required(field)),
        }
    };

    let loc_field = |field: &'static str, choice: &FieldChoice, get: fn(&SourceRecord) -> Option<String>| {
        match choice {
            FieldChoice::FromRecord { raw_record_id } => {
                let r = find(*raw_record_id)?;
                let v = get(r).filter(|s| !s.trim().is_empty());
                Ok((v.clone(), sel(field, src_name(r.record_type), Some(r.raw_id), v.clone(), v)))
            }
            FieldChoice::Manual { value } => {
                let v = Some(value.trim().to_string()).filter(|s| !s.is_empty());
                Ok((v.clone(), sel(field, "MANUAL", None, None, v)))
            }
            FieldChoice::Empty => Ok((None, sel(field, "NONE", None, None, None))),
        }
    };

    let (check_in, s1) = time_field("check_in", &ci, |r| r.check_in)?;
    let (check_out, s2) = time_field("check_out", &co, |r| r.check_out)?;
    let (check_in_location, s3) = loc_field("check_in_location", &cil, |r| r.check_in_location.clone())?;
    let (check_out_location, s4) = loc_field("check_out_location", &col, |r| r.check_out_location.clone())?;

    if check_out <= check_in {
        return Err(ApprovalError::CheckOutBeforeCheckIn);
    }
    if check_out - check_in > chrono::Duration::hours(MAX_SESSION_HOURS) {
        return Err(ApprovalError::TooLong);
    }

    let selections = vec![s1, s2, s3, s4];
    let has_manual = selections.iter().any(|s| s.selected_source == "MANUAL");
    if has_manual && req.reason.as_deref().map_or(true, |r| r.trim().is_empty()) {
        return Err(ApprovalError::ReasonRequired);
    }

    Ok(ResolvedApproval { check_in, check_out, check_in_location, check_out_location, selections, has_manual })
}

fn sel(
    field_name: &'static str,
    source: &str,
    raw: Option<Uuid>,
    original_value: Option<String>,
    approved_value: Option<String>,
) -> FieldSelection {
    FieldSelection { field_name, selected_source: source.to_string(), source_raw_record_id: raw, original_value, approved_value }
}

fn src_name(rt: RecordType) -> &'static str {
    rt.source_type().map(|s| s.as_str()).unwrap_or("UNCLASSIFIED")
}

/// Accepts RFC 3339 (`2026-11-01T19:00:00+07:00`) or a local `YYYY-MM-DDTHH:MM[:SS]` / `YYYY-MM-DD HH:MM`.
pub fn parse_manual_datetime(s: &str) -> Option<Ts> {
    let s = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt);
    }
    ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
        .and_then(|n| local_offset().from_local_datetime(&n).single())
}
