//! Pure engine tests: classification, matching, differences, approval resolution, hours.
//! Fixtures mirror real rows of the November 2026 attendance log (anonymised).

use attendance_core::approval::{resolve, ApprovalDecision, ApprovalError, ApprovalRequest, FieldChoice};
use attendance_core::domain::{local_offset, MatchingMethod, RecordType, ReconStatus, SessionKind, SourceRecord, SourceType};
use attendance_core::excel::{parse_sheets, Cell, ColumnMapping};
use attendance_core::hours::{totals, worked_minutes, ApprovedSession};
use attendance_core::matching::{build_candidates, compare, compare_all, LocationMatch};
use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use uuid::Uuid;

const LOC: &str = "Chi nhánh A";

fn ts(s: &str) -> chrono::DateTime<chrono::FixedOffset> {
    let n = NaiveDateTime::parse_from_str(s, "%d/%m/%y %H:%M").unwrap();
    local_offset().from_local_datetime(&n).unwrap()
}

fn rec(emp: &str, date: &str, shift: &str, rt: RecordType, cin: &str, cout: &str, lin: &str, lout: &str) -> SourceRecord {
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    SourceRecord {
        raw_id: Uuid::new_v4(),
        employee_id: emp.into(),
        attendance_date: NaiveDate::parse_from_str(date, "%d/%m/%y").unwrap(),
        shift: shift.into(),
        record_type: rt,
        check_in: opt(cin).map(|s| ts(&s)),
        check_out: opt(cout).map(|s| ts(&s)),
        check_in_location: opt(lin),
        check_out_location: opt(lout),
        content_hash: Uuid::new_v4().to_string(),
    }
}

fn qr(emp: &str, date: &str, shift: &str, cin: &str, cout: &str) -> SourceRecord {
    rec(emp, date, shift, RecordType::Qr, cin, cout, if cin.is_empty() { "" } else { LOC }, "")
}

fn ci(emp: &str, date: &str, shift: &str, cin: &str, cout: &str) -> SourceRecord {
    rec(emp, date, shift, RecordType::CheckinOut, cin, cout, if cin.is_empty() { "" } else { LOC }, if cout.is_empty() { "" } else { LOC })
}

fn req(decision: ApprovalDecision, reason: Option<&str>) -> ApprovalRequest {
    ApprovalRequest { decision, reason: reason.map(String::from), manager_note: None }
}

// ------------------------------------------------------------------ classification

#[test]
fn classifies_record_types_from_the_template() {
    assert_eq!(RecordType::classify("QR", true), RecordType::Qr);
    assert_eq!(RecordType::classify("CHECKIN/OUT", true), RecordType::CheckinOut);
    assert_eq!(RecordType::classify("ĐƠN PHÉP", false), RecordType::Leave);
    assert_eq!(RecordType::classify("ĐƠN XNCT", true), RecordType::WorkConfirmation);
    assert_eq!(RecordType::classify("", false), RecordType::Empty);
    assert_eq!(RecordType::classify("", true), RecordType::Unclassified);
    assert_eq!(RecordType::classify("ĐƠN LẠ", true), RecordType::Unclassified);
}

// ------------------------------------------------------------------ 1. one QR + one CHECKIN/OUT

#[test]
fn t01_one_qr_one_checkin_is_matched_not_approved() {
    let rs = vec![qr("0058", "02/11/26", "Ca 1", "02/11/26 18:39", "03/11/26 05:09"), ci("0058", "02/11/26", "Ca 1", "02/11/26 19:00", "03/11/26 05:00")];
    let plans = build_candidates(&rs);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].method, MatchingMethod::QrCheckinPair);
    assert_eq!(plans[0].status, ReconStatus::Matched);
    assert_ne!(plans[0].status, ReconStatus::Approved);
    assert_eq!(plans[0].sources.len(), 2);
}

// ------------------------------------------------------------------ 2 / 3. single source

#[test]
fn t02_qr_only_creates_single_source_candidate() {
    let plans = build_candidates(&[qr("0058", "03/11/26", "Ca 1", "03/11/26 18:30", "04/11/26 05:00")]);
    assert_eq!((plans[0].method, plans[0].status), (MatchingMethod::QrOnly, ReconStatus::Pending));
}

#[test]
fn t03_checkin_only_creates_single_source_candidate() {
    let plans = build_candidates(&[ci("0058", "03/11/26", "Ca 1", "03/11/26 19:00", "04/11/26 05:00")]);
    assert_eq!((plans[0].method, plans[0].status), (MatchingMethod::CheckinOnly, ReconStatus::Pending));
}

// ------------------------------------------------------------------ 4 / 5. multiple records

#[test]
fn t04_multiple_qr_records_are_ambiguous_and_all_preserved() {
    let rs = vec![
        qr("0150", "19/11/26", "Ca 1", "19/11/26 07:05", ""),
        qr("0150", "19/11/26", "Ca 1", "19/11/26 07:10", "19/11/26 18:02"),
        ci("0150", "19/11/26", "Ca 1", "19/11/26 07:00", "19/11/26 18:00"),
    ];
    let plans = build_candidates(&rs);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].status, ReconStatus::Ambiguous);
    assert_eq!(plans[0].sources.len(), 3, "never discard records");
    assert_eq!(compare_all(&rs).len(), 2, "every QR x CHECKIN pairing is analysed");
}

#[test]
fn t05_multiple_checkin_records_are_ambiguous() {
    // Real pattern: QR check-in only, plus a full CHECKIN/OUT and an out-only correction.
    let rs = vec![
        qr("0236", "02/11/26", "Ca 1", "02/11/26 06:44", ""),
        ci("0236", "02/11/26", "Ca 1", "", "02/11/26 17:30"),
        ci("0236", "02/11/26", "Ca 1", "02/11/26 07:00", "02/11/26 17:00"),
    ];
    let p = &build_candidates(&rs)[0];
    assert_eq!((p.method, p.status), (MatchingMethod::MultipleCandidates, ReconStatus::Ambiguous));
    assert_eq!(p.sources.len(), 3);
    // Quick approval is refused for ambiguous sources: the manager must pick fields.
    let err = resolve(&rs, &req(ApprovalDecision::ApproveSource { source: SourceType::CheckinOut }, None)).unwrap_err();
    assert_eq!(err, ApprovalError::AmbiguousSource(2, "CHECKIN_OUT".into()));
}

// ------------------------------------------------------------------ 6. multiple shifts

#[test]
fn t06_multiple_shifts_same_day_are_never_cross_matched() {
    let rs = vec![
        qr("0150", "19/11/26", "Ca 1", "19/11/26 07:05", "19/11/26 18:00"),
        ci("0150", "19/11/26", "Ca 1", "19/11/26 07:00", "19/11/26 18:00"),
        qr("0150", "19/11/26", "Ca 2", "19/11/26 18:47", "20/11/26 02:00"),
    ];
    let plans = build_candidates(&rs);
    assert_eq!(plans.len(), 2);
    let ca1 = plans.iter().find(|p| p.key.shift == "Ca 1").unwrap();
    let ca2 = plans.iter().find(|p| p.key.shift == "Ca 2").unwrap();
    assert_eq!(ca1.method, MatchingMethod::QrCheckinPair);
    assert_eq!(ca2.method, MatchingMethod::QrOnly, "close times in another shift must not join Ca 1");
}

#[test]
fn different_employees_are_never_matched() {
    let rs = vec![qr("0001", "01/11/26", "Ca 1", "01/11/26 18:00", "02/11/26 05:00"), ci("0002", "01/11/26", "Ca 1", "01/11/26 18:00", "02/11/26 05:00")];
    let plans = build_candidates(&rs);
    assert_eq!(plans.len(), 2);
    assert!(plans.iter().all(|p| p.sources.len() == 1));
}

// ------------------------------------------------------------------ 7. overnight

#[test]
fn t07_overnight_differences_use_full_datetimes() {
    let q = qr("0058", "01/11/26", "Ca 1", "01/11/26 18:25", "02/11/26 05:04");
    let c = ci("0058", "01/11/26", "Ca 1", "01/11/26 19:00", "02/11/26 05:00");
    let cmp = compare(&q, &c);
    assert_eq!(cmp.check_in_diff_minutes, Some(35));
    assert_eq!(cmp.check_out_diff_minutes, Some(-4));
    assert_eq!(cmp.qr_duration_minutes, Some(10 * 60 + 39));
    assert_eq!(cmp.checkin_duration_minutes, Some(10 * 60));
    assert_eq!(cmp.duration_diff_minutes, Some(-39));
    let ok = resolve(&[q, c], &req(ApprovalDecision::ApproveSource { source: SourceType::CheckinOut }, None)).unwrap();
    assert_eq!(worked_minutes(ok.check_in, ok.check_out, 0), 600);
}

#[test]
fn t07b_bare_times_roll_over_midnight_when_parsing() {
    let grid = vec![
        vec![Cell::Text("Mã nhân viên".into()), Cell::Text("Ngày".into()), Cell::Text("Ca".into()), Cell::Text("Vào".into()), Cell::Text("Ra".into()), Cell::Text("Loại đơn".into())],
        vec![Cell::Text("0058".into()), Cell::Text("01/11/2026".into()), Cell::Text("Ca 1".into()), Cell::Text("18:25".into()), Cell::Text("05:04".into()), Cell::Text("QR".into())],
    ];
    let wb = parse_sheets(vec![("S".into(), grid)], &ColumnMapping::new());
    let r = &wb.rows[0];
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.check_out_at.unwrap() - r.check_in_at.unwrap(), chrono::Duration::minutes(639));
}

// ------------------------------------------------------------------ 8 / 9. missing times

#[test]
fn t08_missing_check_in_needs_review_and_cannot_be_approved_from_that_source() {
    let q = qr("1321", "22/11/26", "Ca 2", "", "22/11/26 17:21");
    let plans = build_candidates(&[q.clone()]);
    assert_eq!(plans[0].status, ReconStatus::NeedsReview);
    let err = resolve(&[q], &req(ApprovalDecision::ApproveSource { source: SourceType::Qr }, None)).unwrap_err();
    assert_eq!(err, ApprovalError::MissingValue("check_in"));
}

#[test]
fn t09_missing_check_out_needs_review_but_other_source_can_complete_it() {
    let q = qr("0058", "27/11/26", "Ca 1", "27/11/26 18:33", "");
    let plans = build_candidates(&[q.clone()]);
    assert_eq!(plans[0].status, ReconStatus::NeedsReview);
    // Pair where QR lacks check-out but CHECKIN/OUT has one: matched, both times available.
    let c = ci("0058", "27/11/26", "Ca 1", "27/11/26 19:00", "28/11/26 05:00");
    let p = &build_candidates(&[q.clone(), c.clone()])[0];
    assert_eq!(p.status, ReconStatus::Matched);
    assert_eq!(compare(&q, &c).check_out_diff_minutes, None);
}

#[test]
fn no_time_data_creates_no_completed_session() {
    let p = &build_candidates(&[qr("0001", "01/11/26", "Ca 1", "", "")])[0];
    assert_eq!((p.method, p.status), (MatchingMethod::NoTimeData, ReconStatus::NeedsReview));
}

// ------------------------------------------------------------------ 10 / 11. locations

#[test]
fn t10_t11_location_differences_are_reported() {
    let q = rec("3837", "30/11/26", "Ca 1", RecordType::Qr, "30/11/26 15:00", "30/11/26 18:00", "Chi nhánh B", "Chi nhánh B");
    let c = rec("3837", "30/11/26", "Ca 1", RecordType::CheckinOut, "30/11/26 15:00", "30/11/26 18:00", "Chi nhánh A", "chi nhánh   b");
    let cmp = compare(&q, &c);
    assert_eq!(cmp.check_in_location, LocationMatch::Different);
    assert_eq!(cmp.check_out_location, LocationMatch::Same, "case and spacing are normalised");
    let missing = compare(&qr("1", "01/11/26", "Ca 1", "01/11/26 08:00", "01/11/26 17:00"), &c);
    assert_eq!(missing.check_out_location, LocationMatch::Missing);
}

// ------------------------------------------------------------------ 12. custom merge

#[test]
fn t12_custom_merge_keeps_origin_of_every_field() {
    let q = qr("0058", "01/11/26", "Ca 1", "01/11/26 18:25", "02/11/26 05:04");
    let c = ci("0058", "01/11/26", "Ca 1", "01/11/26 19:00", "02/11/26 05:00");
    let merge = |reason: Option<&str>| {
        req(
            ApprovalDecision::CustomMerge {
                check_in: FieldChoice::FromRecord { raw_record_id: q.raw_id },
                check_out: FieldChoice::FromRecord { raw_record_id: c.raw_id },
                check_in_location: FieldChoice::FromRecord { raw_record_id: q.raw_id },
                check_out_location: FieldChoice::Manual { value: "Chi nhánh A (sửa)".into() },
            },
            reason,
        )
    };
    assert_eq!(resolve(&[q.clone(), c.clone()], &merge(None)).unwrap_err(), ApprovalError::ReasonRequired);

    let r = resolve(&[q.clone(), c.clone()], &merge(Some("Quên chốt vân tay"))).unwrap();
    assert_eq!(r.check_in, q.check_in.unwrap());
    assert_eq!(r.check_out, c.check_out.unwrap());
    assert_eq!(r.source_of("check_in"), "QR");
    assert_eq!(r.source_of("check_out"), "CHECKIN_OUT");
    assert_eq!(r.source_of("check_in_location"), "QR");
    assert_eq!(r.source_of("check_out_location"), "MANUAL");
    assert_eq!(r.selections[0].source_raw_record_id, Some(q.raw_id));
    assert_eq!(r.selected_record_ids().len(), 2);

    // Manager-adjusted check-out datetime, overnight.
    let manual = req(
        ApprovalDecision::CustomMerge {
            check_in: FieldChoice::FromRecord { raw_record_id: q.raw_id },
            check_out: FieldChoice::Manual { value: "2026-11-02T05:30".into() },
            check_in_location: FieldChoice::Empty,
            check_out_location: FieldChoice::Empty,
        },
        Some("Tăng ca"),
    );
    let r = resolve(&[q.clone(), c.clone()], &manual).unwrap();
    assert_eq!(r.check_out, ts("02/11/26 05:30"));

    // Check-out before check-in is refused.
    let bad = req(
        ApprovalDecision::CustomMerge {
            check_in: FieldChoice::FromRecord { raw_record_id: q.raw_id },
            check_out: FieldChoice::Manual { value: "2026-11-01T05:30".into() },
            check_in_location: FieldChoice::Empty,
            check_out_location: FieldChoice::Empty,
        },
        Some("x"),
    );
    assert_eq!(resolve(&[q.clone(), c.clone()], &bad).unwrap_err(), ApprovalError::CheckOutBeforeCheckIn);

    // Records outside the candidate cannot be used.
    let foreign = req(
        ApprovalDecision::CustomMerge {
            check_in: FieldChoice::FromRecord { raw_record_id: Uuid::nil() },
            check_out: FieldChoice::FromRecord { raw_record_id: c.raw_id },
            check_in_location: FieldChoice::Empty,
            check_out_location: FieldChoice::Empty,
        },
        None,
    );
    assert_eq!(resolve(&[q, c], &foreign).unwrap_err(), ApprovalError::ForeignRecord(Uuid::nil()));
}

// ------------------------------------------------------------------ leave / work confirmation

#[test]
fn leave_and_work_confirmation_are_not_merged_into_attendance() {
    let rs = vec![
        qr("0150", "28/11/26", "Ca 1", "28/11/26 17:55", "29/11/26 04:02"),
        ci("0150", "28/11/26", "Ca 1", "28/11/26 18:00", "29/11/26 04:00"),
        rec("0150", "28/11/26", "Ca 1", RecordType::WorkConfirmation, "28/11/26 18:00", "29/11/26 04:00", LOC, LOC),
        rec("0058", "11/11/26", "Cả ngày", RecordType::Leave, "", "", "", ""),
    ];
    let plans = build_candidates(&rs);
    assert_eq!(plans.len(), 2, "leave creates no candidate");
    let att = plans.iter().find(|p| p.session_kind == SessionKind::Attendance).unwrap();
    assert_eq!(att.sources.len(), 2);
    assert_eq!(att.status, ReconStatus::Matched);
    let wc = plans.iter().find(|p| p.session_kind == SessionKind::WorkConfirmation).unwrap();
    assert_eq!(wc.sources.len(), 1);
}

// ------------------------------------------------------------------ 16. hours

#[test]
fn t16_hours_never_double_count() {
    let rid = Uuid::new_v4();
    let s = |rid: Uuid, a: &str, b: &str| ApprovedSession {
        approved_id: Uuid::new_v4(),
        reconciliation_id: rid,
        employee_id: "0058".into(),
        check_in: ts(a),
        check_out: ts(b),
        break_minutes: 30,
    };
    let sessions = vec![
        s(rid, "01/11/26 19:00", "02/11/26 05:00"),
        s(rid, "01/11/26 19:00", "02/11/26 05:00"),               // same reconciliation twice
        s(Uuid::new_v4(), "02/11/26 04:00", "02/11/26 06:00"),    // overlaps the first session
        s(Uuid::new_v4(), "02/11/26 19:00", "03/11/26 05:00"),
    ];
    let t = totals(&sessions);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].approved_sessions, 2);
    assert_eq!(t[0].skipped_duplicates, 2);
    assert_eq!(t[0].approved_minutes, 2 * (600 - 30));
}

// ------------------------------------------------------------------ import parsing

#[test]
fn parses_template_with_title_row_errors_and_duplicates() {
    let t = |s: &str| if s.is_empty() { Cell::Empty } else { Cell::Text(s.into()) };
    let row = |v: [&str; 12]| v.iter().map(|s| t(s)).collect::<Vec<_>>();
    let grid = vec![
        vec![t("NHẬT KÝ CHẤM CÔNG CHI NHÁNH - THÁNG 11/2026")],
        row(["Mã nhân viên", "Tên Nhân Viên", "Nơi làm việc", "Ngày", "Thứ", "Ca", "Vào", "Ra", "Nơi chấm công vào", "Nơi chấm công ra", "Loại đơn", "Lý do"]),
        row(["0058", "A", LOC, "01/11/26", "CN", "Ca 1", "01/11/26 18:25", "02/11/26 05:04", LOC, "", "QR", ""]),
        row(["0058", "A", LOC, "01/11/26", "CN", "Ca 1", "01/11/26 19:00", "02/11/26 05:00", LOC, LOC, "CHECKIN/OUT", ""]),
        row(["0058", "A", LOC, "01/11/26", "CN", "Ca 1", "01/11/26 19:00", "02/11/26 05:00", LOC, LOC, "CHECKIN/OUT", ""]),
        row(["0058", "A", LOC, "03/11/26", "T3", "", "", "", "", "", "", ""]),
        row(["", "B", LOC, "03/11/26", "T3", "Ca 1", "03/11/26 07:00", "03/11/26 17:00", LOC, LOC, "QR", ""]),
        row(["0059", "C", LOC, "31/02/26", "T3", "Ca 1", "bad", "", "", "", "QR", ""]),
        row(["0058", "A", LOC, "11/11/26", "T4", "Cả ngày", "", "", "", "", "ĐƠN PHÉP", "Việc gia đình"]),
    ];
    let wb = parse_sheets(vec![("Chi nhánh".into(), grid)], &ColumnMapping::new());
    assert_eq!(wb.sheets[0].header_row, Some(2));
    assert!(wb.sheets[0].missing_required.is_empty());
    assert_eq!(wb.rows.len(), 7);
    assert_eq!(wb.rows[0].row_number, 3, "original Excel row numbers kept");
    assert!(wb.rows[2].warnings.iter().any(|w| w.starts_with("DUPLICATE_IN_FILE")));
    assert_eq!(wb.rows[3].record_type, RecordType::Empty);
    assert_eq!(wb.rows[4].errors, vec!["MISSING_EMPLOYEE_ID"]);
    assert!(wb.rows[5].errors.iter().any(|e| e.starts_with("INVALID_DATE")));
    assert!(wb.rows[5].errors.iter().any(|e| e.starts_with("INVALID_CHECK_IN")));
    assert_eq!(wb.rows[6].record_type, RecordType::Leave);
    assert_eq!(wb.rows[0].original_cells["Vào"], "01/11/26 18:25");
}

#[test]
fn column_mapping_overrides_support_other_templates() {
    let t = |s: &str| Cell::Text(s.into());
    let grid = vec![
        vec![t("Staff code"), t("Work day"), t("In"), t("Out"), t("Kind")],
        vec![t("7"), t("2026-11-05"), t("2026-11-05 08:00"), t("2026-11-05 17:00"), t("QR")],
    ];
    let auto = parse_sheets(vec![("S".into(), grid.clone())], &ColumnMapping::new());
    assert!(!auto.sheets[0].missing_required.is_empty());
    let mapping: ColumnMapping = [
        ("employee_id", "Staff code"),
        ("attendance_date", "Work day"),
        ("check_in", "In"),
        ("check_out", "Out"),
        ("record_type", "Kind"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    let wb = parse_sheets(vec![("S".into(), grid)], &mapping);
    assert_eq!(wb.rows.len(), 1);
    assert!(wb.rows[0].errors.is_empty(), "{:?}", wb.rows[0].errors);
    assert_eq!(wb.rows[0].record_type, RecordType::Qr);
}

/// Run against the real file: REAL_SAMPLE_XLSX=/path/file.xlsx cargo test -- --ignored real_sample
#[test]
#[ignore]
fn real_sample_file() {
    let path = std::env::var("REAL_SAMPLE_XLSX").expect("set REAL_SAMPLE_XLSX");
    let wb = attendance_core::excel::read_workbook(std::path::Path::new(&path), &ColumnMapping::new()).unwrap();
    let mut by_type = std::collections::BTreeMap::new();
    for r in &wb.rows {
        *by_type.entry(r.record_type.as_str()).or_insert(0) += 1;
    }
    let errors: Vec<_> = wb.rows.iter().filter(|r| !r.errors.is_empty()).collect();
    let warnings: Vec<_> = wb.rows.iter().filter(|r| !r.warnings.is_empty()).collect();
    let preview = attendance_core::service::import::preview_rows(&wb, "sample");
    let mut status = std::collections::BTreeMap::new();
    let recs: Vec<SourceRecord> = wb
        .rows
        .iter()
        .filter(|r| r.is_valid() && r.record_type.source_type().is_some())
        .map(|r| SourceRecord {
            raw_id: Uuid::new_v4(),
            employee_id: r.employee_id.clone().unwrap(),
            attendance_date: r.attendance_date.unwrap(),
            shift: r.shift_code(),
            record_type: r.record_type,
            check_in: r.check_in_at,
            check_out: r.check_out_at,
            check_in_location: r.check_in_location.clone(),
            check_out_location: r.check_out_location.clone(),
            content_hash: r.content_hash.clone(),
        })
        .collect();
    for p in build_candidates(&recs) {
        *status.entry(format!("{}/{}", p.method, p.status)).or_insert(0) += 1;
    }
    println!("sheets: {:?}", wb.sheets.iter().map(|s| (&s.name, s.header_row, &s.missing_required)).collect::<Vec<_>>());
    println!("rows: {} by type {:?}", wb.rows.len(), by_type);
    println!("errors: {} warnings: {}", errors.len(), warnings.len());
    for r in errors.iter().take(10) {
        println!("  E {} row {}: {:?}", r.worksheet, r.row_number, r.errors);
    }
    for r in warnings.iter().take(10) {
        println!("  W {} row {}: {:?}", r.worksheet, r.row_number, r.warnings);
    }
    println!("candidates: {} {:?}", preview.candidate_count, status);
    assert!(errors.is_empty());
}

/// The company's real (blank) template: both worksheets must be detected with every column mapped.
#[test]
fn real_template_headers_are_detected() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/attendance-log-template.xlsx");
    let wb = attendance_core::excel::read_workbook(&path, &ColumnMapping::new()).unwrap();
    let names: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Chi nhánh", "Phòng ban"]);
    for s in &wb.sheets {
        assert_eq!(s.header_row, Some(2), "{}", s.name);
        assert!(s.missing_required.is_empty(), "{}: {:?}", s.name, s.missing_required);
        assert_eq!(s.mapping.len(), 12, "{}: every template column maps to a field", s.name);
    }
    assert!(wb.rows.is_empty(), "blank template has no data rows");
}
