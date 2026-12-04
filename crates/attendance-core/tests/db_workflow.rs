//! PostgreSQL workflow tests (approval, reopen, re-import, official totals).
//! Needs TEST_DATABASE_URL pointing at a server where the user may create databases, e.g.
//! `TEST_DATABASE_URL=postgres://postgres@localhost:5432/postgres cargo test`.
//! Without it these tests are skipped (they print a notice and pass).

use attendance_core::approval::{ApprovalDecision, ApprovalRequest, FieldChoice};
use attendance_core::domain::SourceType;
use attendance_core::excel::{parse_sheets, Cell, ColumnMapping, ParsedWorkbook};
use attendance_core::service::reconciliation::{self as recon, ReconFilter, ReconItem};
use attendance_core::service::schedule::{self, ShiftTemplate};
use attendance_core::service::{import, monitoring, reports, users};
use attendance_core::{AppError, MIGRATOR};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

const ADMIN: Uuid = Uuid::from_u128(1);
const LOC: &str = "Chi nhánh A";
const HEADER: [&str; 12] = [
    "Mã nhân viên", "Tên Nhân Viên", "Nơi làm việc", "Ngày", "Thứ", "Ca", "Vào", "Ra",
    "Nơi chấm công vào", "Nơi chấm công ra", "Loại đơn", "Lý do",
];

async fn test_db() -> Option<PgPool> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set: skipping database test");
        return None;
    };
    let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    let name = format!("att_test_{}", Uuid::new_v4().simple());
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    let (base, _) = url.rsplit_once('/').unwrap();
    let pool = PgPoolOptions::new().max_connections(4).connect(&format!("{base}/{name}")).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    Some(pool)
}

/// One attendance-log row in the template's column order:
/// (employee, date, shift, check-in, check-out, in-location, out-location, type, reason)
type Row<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a str, &'a str, &'a str, &'a str);

fn workbook(rows: &[Row]) -> ParsedWorkbook {
    let t = |s: &str| if s.is_empty() { Cell::Empty } else { Cell::Text(s.to_string()) };
    let mut grid = vec![vec![t("NHẬT KÝ CHẤM CÔNG - THÁNG 11/2026")], HEADER.iter().map(|h| t(h)).collect()];
    for (emp, date, shift, cin, cout, lin, lout, ty, reason) in rows {
        grid.push(
            [*emp, "Nhân viên", LOC, *date, "", *shift, *cin, *cout, *lin, *lout, *ty, *reason]
                .iter()
                .map(|s| t(s))
                .collect(),
        );
    }
    let mut wb = parse_sheets(vec![("Chi nhánh".into(), grid)], &ColumnMapping::new());
    wb.file_hash = Uuid::new_v4().to_string();
    wb
}

const NOV_1: &[Row] = &[
    // Overnight pair, Ca 1 (matched)
    ("0058", "01/11/26", "Ca 1", "01/11/26 18:25", "02/11/26 05:04", LOC, "", "QR", ""),
    ("0058", "01/11/26", "Ca 1", "01/11/26 19:00", "02/11/26 05:00", LOC, LOC, "CHECKIN/OUT", ""),
    // QR only
    ("0058", "02/11/26", "Ca 1", "02/11/26 18:39", "03/11/26 05:09", LOC, "", "QR", ""),
    // Ambiguous: two CHECKIN/OUT
    ("0236", "02/11/26", "Ca 1", "02/11/26 06:44", "", LOC, "", "QR", ""),
    ("0236", "02/11/26", "Ca 1", "", "02/11/26 17:30", "", LOC, "CHECKIN/OUT", "Lý do khác"),
    ("0236", "02/11/26", "Ca 1", "02/11/26 07:00", "02/11/26 17:00", LOC, LOC, "CHECKIN/OUT", ""),
    // Work confirmation overlapping the 01/11 session
    ("0058", "01/11/26", "Ca 1", "01/11/26 20:00", "01/11/26 22:00", LOC, LOC, "ĐƠN XNCT", "Họp"),
    // Leave (no candidate)
    ("0058", "11/11/26", "Cả ngày", "", "", "", "", "ĐƠN PHÉP", "Việc gia đình"),
];

async fn items(pool: &PgPool) -> Vec<ReconItem> {
    recon::list(pool, &ReconFilter::default()).await.unwrap().items
}

fn find<'a>(items: &'a [ReconItem], emp: &str, day: u32, kind: &str) -> &'a ReconItem {
    items
        .iter()
        .find(|i| i.employee_id == emp && i.attendance_date.format("%d").to_string() == format!("{day:02}") && i.session_kind == kind)
        .unwrap()
}

fn approve_source(source: SourceType) -> ApprovalRequest {
    ApprovalRequest { decision: ApprovalDecision::ApproveSource { source }, reason: None, manager_note: Some("ok".into()) }
}

fn month() -> ReconFilter {
    ReconFilter { month: Some("2026-11".into()), ..Default::default() }
}

#[tokio::test]
async fn t13_approval_workflow_and_layers() {
    let Some(pool) = test_db().await else { return };
    let res = import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    assert_eq!(res.raw_records, 8);
    assert_eq!(res.candidates_created, 4, "pair, QR-only, ambiguous, work confirmation; leave has none");

    let all = items(&pool).await;
    let pair = find(&all, "0058", 1, "ATTENDANCE");
    assert_eq!(pair.status, "MATCHED");
    assert_eq!(pair.comparisons[0].check_in_diff_minutes, Some(35));
    assert_eq!(find(&all, "0236", 2, "ATTENDANCE").status, "AMBIGUOUS");

    // Viewers cannot approve.
    let viewer = users::create(&pool, ADMIN, "viewer", "Viewer", "VIEWER").await.unwrap();
    let err = recon::approve(&pool, pair.id, viewer, &approve_source(SourceType::Qr)).await.unwrap_err();
    assert!(matches!(err, AppError::Forbidden(_)));

    // Ambiguous candidates are never approved by a one-click source approval.
    let amb = find(&all, "0236", 2, "ATTENDANCE");
    assert!(recon::approve(&pool, amb.id, ADMIN, &approve_source(SourceType::CheckinOut)).await.is_err());

    let approved_id = recon::approve(&pool, pair.id, ADMIN, &approve_source(SourceType::CheckinOut)).await.unwrap();
    let d = recon::detail(&pool, pair.id).await.unwrap();
    assert_eq!(d.item.status, "APPROVED");
    let v = &d.versions[0];
    assert_eq!((v.approval.id, v.approval.version), (approved_id, 1));
    assert_eq!(v.approval.approved_by, ADMIN);
    assert_eq!(v.approval.check_in_source, "CHECKIN_OUT");
    assert_eq!(v.approval.worked_minutes, 600);
    assert_eq!(v.field_selections.len(), 4);
    assert!(d.item.sources.iter().any(|s| s.is_selected && s.source_type == "CHECKIN_OUT"));
    assert!(d.item.sources.iter().any(|s| !s.is_selected && s.source_type == "QR"));
    assert_eq!(d.history.last().unwrap().action, "APPROVE");

    // Approved records cannot be approved again, nor edited directly in the database.
    assert!(recon::approve(&pool, pair.id, ADMIN, &approve_source(SourceType::Qr)).await.is_err());
    assert!(sqlx::query("UPDATE approved_attendance SET approved_check_out = approved_check_out + interval '1 hour'")
        .execute(&pool)
        .await
        .is_err());
    // Raw records are immutable.
    assert!(sqlx::query("UPDATE raw_attendance_records SET check_in_raw = 'x'").execute(&pool).await.is_err());
    assert!(sqlx::query("DELETE FROM raw_attendance_records").execute(&pool).await.is_err());

    // Reject needs a reason; keep pending works.
    let qr_only = find(&all, "0058", 2, "ATTENDANCE");
    assert!(recon::reject(&pool, qr_only.id, ADMIN, " ").await.is_err());
    recon::keep_pending(&pool, qr_only.id, ADMIN, Some("check with employee")).await.unwrap();
    recon::reject(&pool, qr_only.id, ADMIN, "Duplicate scan").await.unwrap();
    assert_eq!(recon::detail(&pool, qr_only.id).await.unwrap().item.status, "REJECTED");

    // Custom merge on the ambiguous candidate, with a manual adjustment and reason.
    let amb_d = recon::detail(&pool, amb.id).await.unwrap();
    let qr_rec = amb_d.item.sources.iter().find(|s| s.source_type == "QR").unwrap().raw_record_id;
    let out_rec = amb_d.item.sources.iter().find(|s| s.check_out_raw.as_deref() == Some("02/11/26 17:30")).unwrap().raw_record_id;
    let merge = ApprovalRequest {
        decision: ApprovalDecision::CustomMerge {
            check_in: FieldChoice::FromRecord { raw_record_id: qr_rec },
            check_out: FieldChoice::FromRecord { raw_record_id: out_rec },
            check_in_location: FieldChoice::FromRecord { raw_record_id: qr_rec },
            check_out_location: FieldChoice::Manual { value: "Kho".into() },
        },
        reason: Some("Quên chốt vân tay".into()),
        manager_note: None,
    };
    recon::approve(&pool, amb.id, ADMIN, &merge).await.unwrap();
    let v = &recon::detail(&pool, amb.id).await.unwrap().versions[0];
    assert_eq!(v.approval.check_in_source, "QR");
    assert_eq!(v.approval.check_out_source, "CHECKIN_OUT");
    let manual = v.field_selections.iter().find(|f| f.field_name == "check_out_location").unwrap();
    assert_eq!(manual.selected_source, "MANUAL");
    assert_eq!(manual.modification_reason.as_deref(), Some("Quên chốt vân tay"));
}

#[tokio::test]
async fn t14_reopen_requires_reapproval_and_keeps_versions() {
    let Some(pool) = test_db().await else { return };
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let id = find(&items(&pool).await, "0058", 1, "ATTENDANCE").id;
    recon::approve(&pool, id, ADMIN, &approve_source(SourceType::CheckinOut)).await.unwrap();
    assert_eq!(reports::working_hours(&pool, &month()).await.unwrap().total_approved_minutes, 600);

    assert!(recon::reopen(&pool, id, ADMIN, "").await.is_err(), "reason required");
    recon::reopen(&pool, id, ADMIN, "Sai giờ ra").await.unwrap();
    let d = recon::detail(&pool, id).await.unwrap();
    assert_eq!(d.item.status, "REOPENED");
    assert!(d.item.current_approval.is_none(), "approval invalidated");
    assert_eq!(d.versions[0].approval.status, "SUPERSEDED", "previous version recoverable");
    let reopen = d.history.iter().find(|h| h.action == "REOPEN").unwrap();
    assert_eq!(reopen.previous_status.as_deref(), Some("APPROVED"));
    assert_eq!(reopen.approved_attendance_id, Some(d.versions[0].approval.id));
    assert_eq!(reports::working_hours(&pool, &month()).await.unwrap().total_approved_minutes, 0);

    recon::approve(&pool, id, ADMIN, &approve_source(SourceType::Qr)).await.unwrap();
    let d = recon::detail(&pool, id).await.unwrap();
    assert_eq!(d.versions.len(), 2);
    assert_eq!((d.versions[0].approval.version, d.versions[0].approval.status.as_str()), (2, "APPROVED"));
    assert_eq!(reports::working_hours(&pool, &month()).await.unwrap().total_approved_minutes, 639);
}

#[tokio::test]
async fn t15_reimport_never_overwrites_approved_data() {
    let Some(pool) = test_db().await else { return };
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let all = items(&pool).await;
    let approved = find(&all, "0058", 1, "ATTENDANCE").id;
    recon::approve(&pool, approved, ADMIN, &approve_source(SourceType::CheckinOut)).await.unwrap();

    // Same data again: nothing changes.
    let same = import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    assert_eq!(same.candidates_unchanged, 4);
    assert_eq!((same.candidates_created, same.candidates_updated, same.approved_flagged), (0, 0, 0));

    // Changed file: approved session's CHECKIN/OUT now ends at 06:00; QR-only day gets a CHECKIN/OUT.
    let mut changed = NOV_1.to_vec();
    changed[1] = ("0058", "01/11/26", "Ca 1", "01/11/26 19:00", "02/11/26 06:00", LOC, LOC, "CHECKIN/OUT", "");
    changed.push(("0058", "02/11/26", "Ca 1", "02/11/26 19:00", "03/11/26 05:00", LOC, LOC, "CHECKIN/OUT", ""));
    let res = import::commit_parsed(&pool, &workbook(&changed), "nov-v2.xlsx", ADMIN).await.unwrap();
    assert_eq!(res.approved_flagged, 1);
    assert_eq!(res.candidates_updated, 1);

    let d = recon::detail(&pool, approved).await.unwrap();
    assert_eq!(d.item.status, "APPROVED");
    assert!(d.item.source_changed, "flagged for manager review");
    let cur = d.item.current_approval.as_ref().unwrap();
    assert_eq!(cur.worked_minutes, 600, "approved values untouched");
    assert_eq!(d.item.sources.iter().filter(|s| !s.is_active).count(), 2, "old sources kept for audit");
    assert!(d.history.iter().any(|h| h.action == "SOURCE_CHANGED_AFTER_APPROVAL"));
    let dash = reports::dashboard(&pool, &month()).await.unwrap();
    assert_eq!(dash.reconciliation.approved_with_changed_sources, 1);
    assert!(dash.has_unapproved);

    let upd = find(&items(&pool).await, "0058", 2, "ATTENDANCE").clone();
    assert_eq!((upd.matching_method.as_str(), upd.status.as_str()), ("QR_CHECKIN_PAIR", "MATCHED"));

    // The new data only becomes official after reopen + approval.
    recon::reopen(&pool, approved, ADMIN, "Dữ liệu mới").await.unwrap();
    recon::approve(&pool, approved, ADMIN, &approve_source(SourceType::CheckinOut)).await.unwrap();
    let d = recon::detail(&pool, approved).await.unwrap();
    assert!(!d.item.source_changed);
    assert_eq!(d.item.current_approval.unwrap().worked_minutes, 660);
}

#[tokio::test]
async fn t16_overlapping_sessions_cannot_both_be_official() {
    let Some(pool) = test_db().await else { return };
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let all = items(&pool).await;
    let session = find(&all, "0058", 1, "ATTENDANCE").id;
    let wc = find(&all, "0058", 1, "WORK_CONFIRMATION").id;
    recon::approve(&pool, session, ADMIN, &approve_source(SourceType::Qr)).await.unwrap();
    let err = recon::approve(&pool, wc, ADMIN, &approve_source(SourceType::WorkConfirmation)).await.unwrap_err();
    assert!(err.to_string().contains("overlaps"), "{err}");
    // Re-importing the same file twice never adds hours.
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let r = reports::working_hours(&pool, &month()).await.unwrap();
    assert_eq!((r.total_approved_sessions, r.total_approved_minutes), (1, 639));
}

#[tokio::test]
async fn t17_unapproved_sessions_never_reach_official_totals() {
    let Some(pool) = test_db().await else { return };
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let r = reports::working_hours(&pool, &month()).await.unwrap();
    assert_eq!(r.total_approved_minutes, 0, "MATCHED / PENDING / AMBIGUOUS contribute nothing");
    assert!(r.has_unapproved);
    let e = r.employees.iter().find(|e| e.employee_id == "0058").unwrap();
    assert_eq!(e.status_counts.get("MATCHED"), Some(&1));
    assert_eq!(e.unapproved, 3);

    let id = find(&items(&pool).await, "0058", 2, "ATTENDANCE").id;
    recon::approve(&pool, id, ADMIN, &approve_source(SourceType::Qr)).await.unwrap();
    let r = reports::working_hours(&pool, &month()).await.unwrap();
    assert_eq!(r.total_approved_minutes, 10 * 60 + 30);
    assert_eq!(r.total_approved_sessions, 1);
    let dash = reports::dashboard(&pool, &month()).await.unwrap();
    assert_eq!(dash.total_imported_records, 8);
    assert_eq!(dash.total_candidates, 4);
    assert_eq!(dash.total_approved_sessions, 1);
    assert_eq!(dash.reconciliation.ambiguous, 1);
    assert!(dash.has_unapproved);
}

/// REAL_SAMPLE_XLSX=/path/file.xlsx TEST_DATABASE_URL=... cargo test -- --ignored real_sample_import --nocapture
#[tokio::test]
async fn t18_rotating_shifts_drive_late_and_absence_monitoring() {
    let Some(pool) = test_db().await else { return };
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let hm = |h, m| chrono::NaiveTime::from_hms_opt(h, m, 0).unwrap();
    let tpl = |name: &str, s, e, grace| ShiftTemplate { id: None, name: name.into(), start_time: s, end_time: e, grace_minutes: grace, is_active: true };
    let night = schedule::save_template(&pool, ADMIN, &tpl("Ca đêm", hm(18, 30), hm(5, 0), 5)).await.unwrap();
    let morning = schedule::save_template(&pool, ADMIN, &tpl("Ca sáng", hm(7, 0), hm(15, 0), 0)).await.unwrap();
    assert!(matches!(schedule::save_template(&pool, ADMIN, &tpl("Ca đêm", hm(8, 0), hm(9, 0), 0)).await, Err(AppError::Validation(_))));

    let viewer = users::create(&pool, ADMIN, "viewer", "Viewer", "VIEWER").await.unwrap();
    let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
    let emp = |e: &str| vec![e.to_string()];
    assert!(matches!(schedule::assign(&pool, viewer, &emp("0058"), &[day(1)], Some(night)).await, Err(AppError::Forbidden(_))));
    schedule::assign(&pool, ADMIN, &emp("0058"), &[day(1), day(2), day(3), day(11), day(12)], Some(night)).await.unwrap();
    schedule::assign(&pool, ADMIN, &emp("0236"), &[day(2)], Some(morning)).await.unwrap();
    schedule::assign(&pool, ADMIN, &emp("0058"), &[day(12)], None).await.unwrap(); // cleared
    let roster = schedule::roster(&pool, "2026-11").await.unwrap();
    assert_eq!((roster.employees.len(), roster.assignments.len()), (2, 5));

    let r = monitoring::monitor(&pool, &ReconFilter { month: Some("2026-11".into()), ..Default::default() }).await.unwrap();
    let get = |e: &str, d| r.days.iter().find(|x| x.employee_id == e && x.date == day(d)).unwrap();
    assert_eq!(get("0058", 1).flags.late_minutes, None, "earliest of QR 18:25 / CHECKIN 19:00 is on time");
    assert_eq!(get("0058", 2).flags.late_minutes, Some(9), "18:39 vs 18:30 start, 5 min grace");
    assert!(get("0058", 3).flags.absent);
    assert!(get("0058", 11).flags.on_leave && !get("0058", 11).flags.absent);
    assert_eq!(get("0236", 2).flags.late_minutes, None);
    assert!(!r.days.iter().any(|x| x.date == day(12)));
    assert_eq!((r.totals.late, r.totals.absent, r.totals.scheduled_days), (1, 1, 5));
    assert_eq!(r.employees[0].employee_id, "0058");

    // Copy the week of 1-7/11 onto 8-14/11 for 0058 only.
    assert_eq!(schedule::copy_previous_week(&pool, ADMIN, day(8), Some(&emp("0058"))).await.unwrap(), 3);
    let roster = schedule::roster(&pool, "2026-11").await.unwrap();
    let copied: Vec<_> = roster.assignments.iter().filter(|a| a.work_date >= day(8) && a.work_date <= day(10)).map(|a| (a.employee_id.as_str(), a.work_date)).collect();
    assert_eq!(copied.len(), 3);
    assert!(copied.iter().all(|(e, _)| *e == "0058"));
    assert!(matches!(schedule::copy_previous_week(&pool, viewer, day(8), None).await, Err(AppError::Forbidden(_))));
}

#[tokio::test]
async fn t19_excused_days_stay_visible_but_stop_counting_and_export() {
    let Some(pool) = test_db().await else { return };
    import::commit_parsed(&pool, &workbook(NOV_1), "nov.xlsx", ADMIN).await.unwrap();
    let hm = |h, m| chrono::NaiveTime::from_hms_opt(h, m, 0).unwrap();
    let night = ShiftTemplate { id: None, name: "Ca đêm".into(), start_time: hm(18, 30), end_time: hm(5, 0), grace_minutes: 5, is_active: true };
    let night = schedule::save_template(&pool, ADMIN, &night).await.unwrap();
    let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
    schedule::assign(&pool, ADMIN, &["0058".to_string()], &[day(2), day(3)], Some(night)).await.unwrap();
    let f = ReconFilter { month: Some("2026-11".into()), ..Default::default() };
    assert_eq!(monitoring::monitor(&pool, &f).await.unwrap().totals.violations(), 2); // late 2/11, absent 3/11

    monitoring::excuse(&pool, ADMIN, "0058", day(2), Some("Kẹt xe, quản lý đã xác nhận")).await.unwrap();
    let r = monitoring::monitor(&pool, &f).await.unwrap();
    assert_eq!((r.totals.late, r.totals.absent, r.totals.excused), (0, 1, 1));
    let d2 = r.days.iter().find(|d| d.date == day(2)).unwrap();
    assert_eq!(d2.flags.late_minutes, Some(9), "still shown");
    assert_eq!(d2.excused_by.as_deref(), Some("Quản trị viên"));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vi-pham.xlsx");
    monitoring::export_xlsx(&r, &path).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() > 0);

    monitoring::excuse(&pool, ADMIN, "0058", day(2), Some("  ")).await.unwrap(); // withdrawn
    assert_eq!(monitoring::monitor(&pool, &f).await.unwrap().totals.late, 1);
    let viewer = users::create(&pool, ADMIN, "viewer", "Viewer", "VIEWER").await.unwrap();
    assert!(matches!(monitoring::excuse(&pool, viewer, "0058", day(2), Some("x")).await, Err(AppError::Forbidden(_))));
}

#[tokio::test]
#[ignore]
async fn real_sample_import() {
    let Some(pool) = test_db().await else { return };
    let path = std::env::var("REAL_SAMPLE_XLSX").expect("set REAL_SAMPLE_XLSX");
    let path = std::path::Path::new(&path);
    let first = import::commit(&pool, path, &ColumnMapping::new(), ADMIN).await.unwrap();
    let again = import::commit(&pool, path, &ColumnMapping::new(), ADMIN).await.unwrap();
    let dash = reports::dashboard(&pool, &month()).await.unwrap();
    println!("first import: {first:?}\nsecond import: {again:?}");
    println!("dashboard: {}", serde_json::to_string_pretty(&dash).unwrap());
    assert_eq!(again.candidates_unchanged, first.candidates_created);
    assert_eq!(dash.total_approved_minutes, 0);
}

#[tokio::test]
async fn t20_deleting_an_old_import_removes_its_leftovers_and_keeps_the_new_file() {
    let Some(pool) = test_db().await else { return };
    let old = import::commit_parsed(&pool, &workbook(NOV_1), "old.xlsx", ADMIN).await.unwrap().batch_id;
    // The new file no longer has employee 0236; everything else is identical.
    let newer: Vec<Row> = NOV_1.iter().copied().filter(|r| r.0 != "0236").collect();
    let new = import::commit_parsed(&pool, &workbook(&newer), "new.xlsx", ADMIN).await.unwrap().batch_id;
    assert!(items(&pool).await.iter().any(|i| i.employee_id == "0236"), "leftover from the old file");

    let pair = find(&items(&pool).await, "0058", 1, "ATTENDANCE").id;
    recon::approve(&pool, pair, ADMIN, &approve_source(SourceType::CheckinOut)).await.unwrap();
    let viewer = users::create(&pool, ADMIN, "viewer", "Viewer", "VIEWER").await.unwrap();
    assert!(matches!(import::delete_batch(&pool, viewer, old, false).await, Err(AppError::Forbidden(_))));

    let preview = import::delete_batch(&pool, ADMIN, old, true).await.unwrap();
    assert_eq!((preview.raw_records, preview.approvals_removed), (8, 1));
    assert_eq!(items(&pool).await.len(), 4, "dry run changes nothing");

    let res = import::delete_batch(&pool, ADMIN, old, false).await.unwrap();
    assert_eq!((res.candidates_removed, res.candidates_rebuilt), (4, 3));
    let after = items(&pool).await;
    assert!(!after.iter().any(|i| i.employee_id == "0236"));
    assert_eq!(after.len(), 3, "0058 pair, QR-only, work confirmation rebuilt from the new file");
    assert!(after.iter().all(|i| i.status != "APPROVED" && i.sources.iter().all(|s| s.import_batch_id == new)));
    let listed = import::batches(&pool).await.unwrap();
    assert_eq!(listed.iter().map(|b| b.id).collect::<Vec<_>>(), vec![new]);
    assert!(matches!(import::delete_batch(&pool, ADMIN, old, false).await, Err(AppError::NotFound(_))));

    import::delete_batch(&pool, ADMIN, new, false).await.unwrap();
    assert!(items(&pool).await.is_empty());
    let raw: i64 = sqlx::query_scalar("SELECT count(*) FROM raw_attendance_records").fetch_one(&pool).await.unwrap();
    assert_eq!(raw, 0);
    // The protection is back on outside the delete.
    assert!(sqlx::query("DELETE FROM import_batches").execute(&pool).await.is_err());
}
