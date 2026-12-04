//! Attendance core: Excel import, dual-source reconciliation, manager approval and official
//! working-hour reporting. The Tauri app is a thin command layer over this crate.
//!
//! Data layers:
//! 1. `raw_attendance_records` - immutable copy of every imported row.
//! 2. `attendance_reconciliation` + `reconciliation_sources` - QR vs CHECKIN/OUT candidates.
//! 3. `approved_attendance` - manager-approved sessions, the only input of official hours.

pub mod approval;
pub mod domain;
pub mod excel;
pub mod hours;
pub mod matching;
pub mod service;

use serde::Serialize;
use thiserror::Error;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Lỗi cơ sở dữ liệu: {0}")]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Excel(#[from] excel::ExcelError),
    #[error(transparent)]
    Approval(#[from] approval::ApprovalError),
    #[error("Không tìm thấy: {0}")]
    NotFound(String),
    #[error("Không có quyền: {0}")]
    Forbidden(String),
    #[error("{0}")]
    InvalidState(String),
    #[error("{0}")]
    Validation(String),
}

impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, AppError>;
