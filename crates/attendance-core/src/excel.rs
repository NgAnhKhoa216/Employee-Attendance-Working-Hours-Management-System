//! Layer 1 input: reads .xlsx/.xls attendance logs with calamine, detects the header row and
//! columns (configurable mapping), and parses each row without altering the original values.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};
use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::domain::{local_offset, RecordType, Ts};

#[derive(Debug, Error)]
pub enum ExcelError {
    #[error("Không mở được file Excel: {0}")]
    Open(String),
    #[error("Không đọc được sheet '{0}': {1}")]
    Sheet(String, String),
}

/// Application fields an Excel column can map to.
pub const FIELDS: &[(&str, &[&str])] = &[
    ("employee_id", &["mã nhân viên", "mã nv", "msnv", "employee id", "employee_id", "mã"]),
    ("employee_name", &["tên nhân viên", "họ tên", "họ và tên", "employee name", "name"]),
    ("workplace", &["nơi làm việc", "workplace", "bộ phận", "department"]),
    ("attendance_date", &["ngày", "date", "attendance date", "ngày chấm công"]),
    ("weekday", &["thứ", "weekday"]),
    ("shift", &["ca", "ca làm việc", "shift"]),
    ("check_in", &["vào", "giờ vào", "check in", "check-in", "checkin"]),
    ("check_out", &["ra", "giờ ra", "check out", "check-out", "checkout"]),
    ("check_in_location", &["nơi chấm công vào", "check in location", "check-in location"]),
    ("check_out_location", &["nơi chấm công ra", "check out location", "check-out location"]),
    ("record_type", &["loại đơn", "loại", "record type", "type"]),
    ("reason", &["lý do", "reason", "ghi chú", "note"]),
];

pub const REQUIRED_FIELDS: &[&str] = &["employee_id", "attendance_date", "check_in", "check_out", "record_type"];

/// Optional overrides: application field -> exact header text in the file.
pub type ColumnMapping = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    DateTime(NaiveDateTime),
    Empty,
}

impl Cell {
    fn text(&self) -> String {
        match self {
            Cell::Text(s) => s.trim().to_string(),
            Cell::DateTime(d) => d.format("%d/%m/%Y %H:%M:%S").to_string(),
            Cell::Empty => String::new(),
        }
    }
}

fn from_calamine(d: &Data) -> Cell {
    match d {
        Data::Empty => Cell::Empty,
        Data::String(s) if s.trim().is_empty() => Cell::Empty,
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => Cell::Text(s.clone()),
        // Integer-looking floats (e.g. employee codes typed as numbers) lose their ".0".
        Data::Float(f) if f.fract() == 0.0 => Cell::Text(format!("{}", *f as i64)),
        Data::Float(f) => Cell::Text(f.to_string()),
        Data::Int(i) => Cell::Text(i.to_string()),
        Data::Bool(b) => Cell::Text(b.to_string()),
        Data::DateTime(dt) => dt.as_datetime().map(Cell::DateTime).unwrap_or(Cell::Empty),
        Data::Error(e) => Cell::Text(format!("#ERR {e:?}")),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SheetInfo {
    pub name: String,
    /// 1-based Excel row of the header.
    pub header_row: Option<usize>,
    pub headers: Vec<String>,
    /// field -> header text chosen (auto-detected or overridden).
    pub mapping: BTreeMap<String, String>,
    pub missing_required: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedRow {
    pub worksheet: String,
    pub row_number: i32,
    pub original_cells: BTreeMap<String, String>,
    pub employee_id: Option<String>,
    pub employee_name: Option<String>,
    pub workplace: Option<String>,
    pub attendance_date_raw: Option<String>,
    pub weekday_raw: Option<String>,
    pub shift_raw: Option<String>,
    pub check_in_raw: Option<String>,
    pub check_out_raw: Option<String>,
    pub check_in_location: Option<String>,
    pub check_out_location: Option<String>,
    pub record_type_raw: Option<String>,
    pub reason: Option<String>,
    pub attendance_date: Option<NaiveDate>,
    pub check_in_at: Option<Ts>,
    pub check_out_at: Option<Ts>,
    pub record_type: RecordType,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub content_hash: String,
}

impl ParsedRow {
    /// Shift code used for grouping; rows without a shift share one placeholder shift.
    pub fn shift_code(&self) -> String {
        self.shift_raw.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| NO_SHIFT.to_string())
    }

    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }
}

pub const NO_SHIFT: &str = "(Không ca)";

#[derive(Debug, Clone, Serialize)]
pub struct ParsedWorkbook {
    pub sheets: Vec<SheetInfo>,
    pub rows: Vec<ParsedRow>,
    pub file_hash: String,
}

/// Reads every worksheet of an .xlsx/.xls file.
pub fn read_workbook(path: &Path, overrides: &ColumnMapping) -> Result<ParsedWorkbook, ExcelError> {
    let bytes = std::fs::read(path).map_err(|e| ExcelError::Open(e.to_string()))?;
    let file_hash = hex::encode(Sha256::digest(&bytes));
    let mut wb = open_workbook_auto(path).map_err(|e| ExcelError::Open(e.to_string()))?;
    let mut sheets = Vec::new();
    for name in wb.sheet_names().to_vec() {
        let range = wb.worksheet_range(&name).map_err(|e| ExcelError::Sheet(name.clone(), e.to_string()))?;
        // Range may not start at A1; keep absolute Excel row numbers.
        let (row0, col0) = range.start().unwrap_or((0, 0));
        let mut grid: Vec<Vec<Cell>> = vec![Vec::new(); row0 as usize];
        for r in range.rows() {
            let mut line = vec![Cell::Empty; col0 as usize];
            line.extend(r.iter().map(from_calamine));
            grid.push(line);
        }
        sheets.push((name, grid));
    }
    let mut parsed = parse_sheets(sheets, overrides);
    parsed.file_hash = file_hash;
    Ok(parsed)
}

/// Parses already-loaded grids (index 0 = Excel row 1). Used by `read_workbook` and tests.
pub fn parse_sheets(sheets: Vec<(String, Vec<Vec<Cell>>)>, overrides: &ColumnMapping) -> ParsedWorkbook {
    let mut infos = Vec::new();
    let mut rows = Vec::new();
    let mut seen_hashes: HashMap<String, (String, i32)> = HashMap::new();

    for (name, grid) in sheets {
        let info = detect_sheet(&name, &grid, overrides);
        if let (Some(hr), true) = (info.header_row, info.missing_required.is_empty()) {
            let col_of: HashMap<&str, usize> = info
                .mapping
                .iter()
                .filter_map(|(f, h)| info.headers.iter().position(|x| x == h).map(|c| (f.as_str(), c)))
                .collect();
            for (idx, line) in grid.iter().enumerate().skip(hr) {
                if line.iter().all(|c| matches!(c, Cell::Empty)) {
                    continue;
                }
                let mut row = parse_row(&name, idx as i32 + 1, line, &info.headers, &col_of);
                if row.record_type != RecordType::Empty {
                    if let Some((s, r)) = seen_hashes.get(&row.content_hash) {
                        row.warnings.push(format!("DUPLICATE_IN_FILE: same data as {s} row {r}"));
                    } else {
                        seen_hashes.insert(row.content_hash.clone(), (name.clone(), row.row_number));
                    }
                }
                rows.push(row);
            }
        }
        infos.push(info);
    }
    ParsedWorkbook { sheets: infos, rows, file_hash: String::new() }
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn detect_sheet(name: &str, grid: &[Vec<Cell>], overrides: &ColumnMapping) -> SheetInfo {
    let emp_aliases = FIELDS[0].1;
    let override_emp = overrides.get("employee_id").map(|h| norm(h));
    let header_idx = grid.iter().take(20).position(|line| {
        line.iter().any(|c| {
            let t = norm(&c.text());
            override_emp.as_ref().map_or(false, |o| *o == t) || emp_aliases.contains(&t.as_str())
        })
    });
    let headers: Vec<String> = header_idx
        .map(|i| grid[i].iter().map(|c| c.text()).collect())
        .unwrap_or_default();

    let mut mapping = BTreeMap::new();
    for (field, aliases) in FIELDS {
        let chosen = match overrides.get(*field) {
            Some(h) => headers.iter().find(|x| norm(x) == norm(h)).cloned(),
            None => headers.iter().find(|x| aliases.contains(&norm(x).as_str())).cloned(),
        };
        if let Some(h) = chosen {
            mapping.insert(field.to_string(), h);
        }
    }
    let missing_required = REQUIRED_FIELDS
        .iter()
        .filter(|f| !mapping.contains_key(**f))
        .map(|f| f.to_string())
        .collect();
    SheetInfo {
        name: name.to_string(),
        header_row: header_idx.map(|i| i + 1),
        headers,
        mapping,
        missing_required,
    }
}

fn parse_row(
    sheet: &str,
    row_number: i32,
    line: &[Cell],
    headers: &[String],
    col_of: &HashMap<&str, usize>,
) -> ParsedRow {
    let cell = |f: &str| col_of.get(f).and_then(|c| line.get(*c)).cloned().unwrap_or(Cell::Empty);
    let text = |f: &str| Some(cell(f).text()).filter(|s| !s.is_empty());

    let original_cells = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| !h.is_empty())
        .map(|(i, h)| (h.clone(), line.get(i).map(|c| c.text()).unwrap_or_default()))
        .collect();

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let employee_id = text("employee_id");
    let attendance_date = match cell("attendance_date") {
        Cell::DateTime(d) => Some(d.date()),
        Cell::Text(s) => parse_date(&s),
        Cell::Empty => None,
    };
    let check_in_at = parse_ts(&cell("check_in"), attendance_date, None);
    let check_out_at = parse_ts(&cell("check_out"), attendance_date, check_in_at);
    let has_time = text("check_in").is_some() || text("check_out").is_some();
    let record_type_raw = text("record_type");
    let record_type = RecordType::classify(record_type_raw.as_deref().unwrap_or(""), has_time);

    match &employee_id {
        None => errors.push("MISSING_EMPLOYEE_ID".to_string()),
        Some(id) if id.len() > 32 || id.chars().any(char::is_whitespace) => {
            errors.push(format!("INVALID_EMPLOYEE_ID: '{id}'"))
        }
        _ => {}
    }
    if attendance_date.is_none() {
        errors.push(format!("INVALID_DATE: '{}'", text("attendance_date").unwrap_or_default()));
    }
    if text("check_in").is_some() && check_in_at.is_none() {
        errors.push(format!("INVALID_CHECK_IN: '{}'", text("check_in").unwrap_or_default()));
    }
    if text("check_out").is_some() && check_out_at.is_none() {
        errors.push(format!("INVALID_CHECK_OUT: '{}'", text("check_out").unwrap_or_default()));
    }
    if let (Some(i), Some(o)) = (check_in_at, check_out_at) {
        if o <= i {
            warnings.push("CHECK_OUT_NOT_AFTER_CHECK_IN".to_string());
        }
    }
    if record_type == RecordType::Unclassified {
        warnings.push(format!("UNKNOWN_RECORD_TYPE: '{}'", record_type_raw.clone().unwrap_or_default()));
    }

    let mut row = ParsedRow {
        worksheet: sheet.to_string(),
        row_number,
        original_cells,
        employee_id,
        employee_name: text("employee_name"),
        workplace: text("workplace"),
        attendance_date_raw: text("attendance_date"),
        weekday_raw: text("weekday"),
        shift_raw: text("shift"),
        check_in_raw: text("check_in"),
        check_out_raw: text("check_out"),
        check_in_location: text("check_in_location"),
        check_out_location: text("check_out_location"),
        record_type_raw,
        reason: text("reason"),
        attendance_date,
        check_in_at,
        check_out_at,
        record_type,
        errors,
        warnings,
        content_hash: String::new(),
    };
    row.content_hash = content_hash(&row);
    row
}

/// Hash of the business content of a row (not its position), used for duplicate and change detection.
pub fn content_hash(r: &ParsedRow) -> String {
    let parts = [
        r.employee_id.clone().unwrap_or_default(),
        r.attendance_date.map(|d| d.to_string()).unwrap_or_default(),
        r.shift_code(),
        r.record_type.as_str().to_string(),
        r.check_in_at.map(|t| t.to_rfc3339()).unwrap_or_default(),
        r.check_out_at.map(|t| t.to_rfc3339()).unwrap_or_default(),
        r.check_in_location.clone().unwrap_or_default(),
        r.check_out_location.clone().unwrap_or_default(),
        r.reason.clone().unwrap_or_default(),
    ];
    hex::encode(Sha256::digest(parts.join("\u{1f}").as_bytes()))
}

const DATE_FORMATS: &[&str] = &["%d/%m/%y", "%d/%m/%Y", "%Y-%m-%d", "%d-%m-%Y", "%d.%m.%Y"];
const DATETIME_FORMATS: &[&str] = &[
    "%d/%m/%y %H:%M",
    "%d/%m/%y %H:%M:%S",
    "%d/%m/%Y %H:%M",
    "%d/%m/%Y %H:%M:%S",
    "%Y-%m-%d %H:%M",
    "%Y-%m-%d %H:%M:%S",
    "%Y-%m-%dT%H:%M:%S",
];

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    DATE_FORMATS
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(s, f).ok())
        .or_else(|| parse_datetime(s).map(|d| d.date()))
}

pub fn parse_datetime(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    DATETIME_FORMATS.iter().find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
}

/// Full date-times are used as-is. A bare time is combined with the attendance date; a bare
/// check-out time not after the check-in rolls over to the next day (overnight shift).
fn parse_ts(c: &Cell, date: Option<NaiveDate>, check_in: Option<Ts>) -> Option<Ts> {
    let naive = match c {
        Cell::Empty => return None,
        Cell::DateTime(d) if d.date() == NaiveDate::from_ymd_opt(1899, 12, 30)? || d.date() < NaiveDate::from_ymd_opt(1900, 1, 2)? => {
            combine(date?, d.time(), check_in)
        }
        Cell::DateTime(d) => *d,
        Cell::Text(s) => match parse_datetime(s) {
            Some(d) => d,
            None => {
                let t = ["%H:%M", "%H:%M:%S"].iter().find_map(|f| NaiveTime::parse_from_str(s.trim(), f).ok())?;
                combine(date?, t, check_in)
            }
        },
    };
    local_offset().from_local_datetime(&naive).single()
}

fn combine(date: NaiveDate, t: NaiveTime, check_in: Option<Ts>) -> NaiveDateTime {
    let dt = date.and_time(t);
    match check_in {
        Some(ci) if dt <= ci.naive_local() => dt + Duration::days(1),
        _ => dt,
    }
}
