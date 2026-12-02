//! Domain vocabulary shared by the import, reconciliation and approval layers.

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Timestamps are stored as TIMESTAMPTZ; source files carry local wall-clock times.
/// shortcut: the branch timezone is fixed to UTC+7 (Vietnam), make it a setting if branches span zones.
pub const LOCAL_OFFSET_SECS: i32 = 7 * 3600;

pub fn local_offset() -> FixedOffset {
    FixedOffset::east_opt(LOCAL_OFFSET_SECS).expect("valid offset")
}

pub type Ts = DateTime<FixedOffset>;

macro_rules! str_enum {
    ($name:ident { $($variant:ident => $s:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $s)] $variant),+ }
        impl $name {
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $s),+ } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($s => Some(Self::$variant),)+ _ => None } }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.as_str()) }
        }
    };
}

str_enum!(RecordType {
    Qr => "QR",
    CheckinOut => "CHECKIN_OUT",
    Leave => "LEAVE",
    WorkConfirmation => "WORK_CONFIRMATION",
    Unclassified => "UNCLASSIFIED",
    Empty => "EMPTY",
});

str_enum!(ReconStatus {
    Pending => "PENDING",
    Matched => "MATCHED",
    Approved => "APPROVED",
    Rejected => "REJECTED",
    Ambiguous => "AMBIGUOUS",
    NeedsReview => "NEEDS_REVIEW",
    Reopened => "REOPENED",
});

str_enum!(MatchingMethod {
    QrCheckinPair => "QR_CHECKIN_PAIR",
    QrOnly => "QR_ONLY",
    CheckinOnly => "CHECKIN_ONLY",
    MultipleCandidates => "MULTIPLE_CANDIDATES",
    NoTimeData => "NO_TIME_DATA",
    WorkConfirmation => "WORK_CONFIRMATION",
    Unclassified => "UNCLASSIFIED",
});

str_enum!(SessionKind {
    Attendance => "ATTENDANCE",
    WorkConfirmation => "WORK_CONFIRMATION",
    Unclassified => "UNCLASSIFIED",
});

str_enum!(UserRole {
    Admin => "ADMIN",
    Manager => "MANAGER",
    Viewer => "VIEWER",
});

impl UserRole {
    pub fn can_approve(self) -> bool {
        matches!(self, UserRole::Admin | UserRole::Manager)
    }
}

impl RecordType {
    /// Detects the record type from the "Loại đơn" cell.
    /// A row without a type but with times is UNCLASSIFIED; a blank day row is EMPTY.
    pub fn classify(raw_type: &str, has_any_time: bool) -> RecordType {
        let t = raw_type.trim().to_uppercase();
        if t.is_empty() {
            return if has_any_time { RecordType::Unclassified } else { RecordType::Empty };
        }
        let compact: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
        if compact == "QR" || compact.starts_with("QR") {
            RecordType::Qr
        } else if compact.contains("CHECKIN") || compact.contains("CHECKOUT") {
            RecordType::CheckinOut
        } else if t.contains("PHÉP") || t.contains("PHEP") || t.contains("NGHỈ") || t.contains("LEAVE") {
            RecordType::Leave
        } else if compact.contains("XNCT") || t.contains("XÁC NHẬN") || t.contains("CÔNG TÁC") {
            RecordType::WorkConfirmation
        } else {
            RecordType::Unclassified
        }
    }

    /// The reconciliation source this record can feed, if any. Leave and empty rows feed none.
    pub fn source_type(self) -> Option<SourceType> {
        match self {
            RecordType::Qr => Some(SourceType::Qr),
            RecordType::CheckinOut => Some(SourceType::CheckinOut),
            RecordType::WorkConfirmation => Some(SourceType::WorkConfirmation),
            RecordType::Unclassified => Some(SourceType::Unclassified),
            RecordType::Leave | RecordType::Empty => None,
        }
    }
}

str_enum!(SourceType {
    Qr => "QR",
    CheckinOut => "CHECKIN_OUT",
    WorkConfirmation => "WORK_CONFIRMATION",
    Unclassified => "UNCLASSIFIED",
});

/// One raw record as seen by the matching engine (parsed values only).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceRecord {
    pub raw_id: Uuid,
    pub employee_id: String,
    pub attendance_date: NaiveDate,
    pub shift: String,
    pub record_type: RecordType,
    pub check_in: Option<Ts>,
    pub check_out: Option<Ts>,
    pub check_in_location: Option<String>,
    pub check_out_location: Option<String>,
    pub content_hash: String,
}

impl SourceRecord {
    pub fn has_any_time(&self) -> bool {
        self.check_in.is_some() || self.check_out.is_some()
    }

    pub fn duration_minutes(&self) -> Option<i64> {
        match (self.check_in, self.check_out) {
            (Some(i), Some(o)) => Some((o - i).num_minutes()),
            _ => None,
        }
    }
}
