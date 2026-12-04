# Chấm Công NV: Employee Attendance & Working Hours

Native Windows desktop app (Tauri 2 + Rust + React/TypeScript + PostgreSQL) that imports attendance
logs from Excel, reconciles QR scans against CHECKIN/OUT records, and lets a manager approve the
official attendance used for working-hour reports.

## Layout

| Path | What |
|---|---|
| `crates/attendance-core` | Business logic, no UI: Excel import (calamine), matching engine, approval rules, hours, PostgreSQL services and migrations |
| `crates/attendance-core/migrations` | Schema (applied automatically at startup) |
| `src-tauri` | Tauri 2 shell: database connection + commands that call the core services |
| `src` | React UI (Tailwind + shadcn/ui-style components, Recharts) |

## Dual-source reconciliation

QR and CHECKIN/OUT are never trusted automatically. Data flows through three layers:

1. **Raw records** (`raw_attendance_records`): every Excel row as imported, original text plus parsed
   values, worksheet, row number and import batch. Immutable (database trigger).
2. **Reconciliation candidates** (`attendance_reconciliation`, `reconciliation_sources`): records grouped by
   Employee ID + Attendance Date + Shift. Never across employees or shifts.
   * 1 QR + 1 CHECKIN/OUT → `MATCHED`
   * one source only → `PENDING` (single-source candidate, still needs approval)
   * several QR or several CHECKIN/OUT → `AMBIGUOUS` (all records kept; every QR×CHECKIN pairing compared)
   * missing check-in/out across all sources or check-out before check-in → `NEEDS_REVIEW`
   * no times at all → `NEEDS_REVIEW` with method `NO_TIME_DATA` (no session can be built)
   * Leave (`ĐƠN PHÉP`) creates no candidate; work confirmations (`ĐƠN XNCT`) and unclassified rows get their
     own candidates and are never merged into an ordinary session.
3. **Approved attendance** (`approved_attendance`, `attendance_field_selections`): the manager approves QR,
   approves CHECKIN/OUT, or custom-merges field by field (including manual values with a reason). Each
   field keeps its origin (source type + raw record id). Approved rows are read-only; reopening marks the
   version `SUPERSEDED` and requires a new approval. Every action is logged in `attendance_approval_history`
   (append-only).

Differences (check-in, check-out, duration, locations) use full date-times, so overnight shifts are correct.

### Official working hours

`Approved check-out − approved check-in − shift break`, read **only** from `approved_attendance` rows
with status `APPROVED`. An exclusion constraint forbids two overlapping approved sessions for the same
employee, so time can never be counted twice. Pending / matched / ambiguous candidates are shown by
status in reports but never summed; the dashboard warns while a period still has unapproved sessions.
Overtime is not inferred.

### Re-import

Each import is a new batch; all rows are stored. Candidates are matched to existing ones by employee,
date, shift and session kind, and compared by a content hash of their source records:

* unchanged → untouched
* changed, not approved → old source links are deactivated (kept), new records linked, status recomputed
* changed, **approved** → approval untouched and still official, candidate flagged `source_changed`;
  the manager reopens and approves again to use the new data

### Deleting an imported file

*Nhập Excel → File đã nhập → Xóa* removes one imported file: its raw rows and every session built
from them, including their approvals (the confirmation shows the counts from a dry run first). Sessions
that only kept the file as replaced history keep running on their current data. Employee/day/shift
groups that another, still imported file also covers are rebuilt from the newest such file, so deleting
an old file after importing a corrected one leaves exactly the new file's data. The batch row stays as
an audit record (`deleted_at`, `deleted_by`); the immutability triggers allow this one transaction only
(`app.purge_import`). Shifts, rosters and accepted excuses are not touched.

## Shifts, lateness and missing check-ins

*Shift Schedule* defines shifts (start, end, allowed lateness in minutes; an end at or before the start
ends the next day) and a monthly roster with one shift per employee per day, so rotating shifts are
painted cell by cell or filled for many employees and weekdays at once.

*Late & Missing* (and the dashboard) uses the current QR and CHECKIN/OUT records, before approval:
the first check-in and last check-out of each day across both sources.

* late: first check-in is more than the allowed lateness after the assigned shift's start
* forgot check-in / check-out: the day has records but no check-in / no check-out
* no attendance: a scheduled day with no records and no leave (ĐƠN PHÉP)
* no shift: worked days with nothing assigned; lateness can't be judged until a shift is set

* excused: a manager accepts the reason (with a note); the day stays visible but is not counted
* repeat offenders: employees at or above a per-month violation count (set on the page) are highlighted
* *Export Excel* writes the problem days and per-employee totals to an .xlsx file
* *Copy previous week here* copies the 7 days before a chosen date onto that week

The selected month is shared by every page and remembered between runs.

## Excel format

Auto-detects the header row (the row containing `Mã nhân viên`) on every worksheet, e.g.
`Mã nhân viên | Tên Nhân Viên | Nơi làm việc | Ngày | Thứ | Ca | Vào | Ra | Nơi chấm công vào | Nơi chấm công ra | Loại đơn | Lý do`.
Other templates work by mapping columns on the Import page. Dates `dd/mm/yy`, `dd/mm/yyyy`, ISO or
Excel date cells; times as full date-times or bare `HH:MM` (a bare check-out earlier than the check-in
rolls over to the next day). Times are interpreted as UTC+7.

## Development

Prerequisites: Rust (stable), Node 22, PostgreSQL 14+ (`btree_gist` contrib extension, bundled with PostgreSQL).

```bash
npm install
npm run tauri dev          # desktop app with hot reload
npm run tauri build        # Windows installer in target/release/bundle/
```

Nothing needs to be installed: by default the app starts its own PostgreSQL server
(bundled in the executable via `postgresql_embedded`) with its data in the app data folder
(`%APPDATA%\vn.chamcong.attendance\pgdata` on Windows), and stops it on exit. To use a shared server
instead, set `DATABASE_URL` or enter a URL on the Settings page ("Dùng CSDL có sẵn" switches back).
Migrations run on connect. Building the app downloads the PostgreSQL binaries from GitHub once;
set `GITHUB_TOKEN` if the build hits GitHub's rate limit.
The default user is `admin` (ADMIN); create MANAGER users in Settings. Only MANAGER/ADMIN can approve.

### Tests

```bash
cargo test -p attendance-core                         # engine tests; DB tests skip without a database
TEST_DATABASE_URL=postgres://postgres@localhost:5432/postgres cargo test -p attendance-core
REAL_SAMPLE_XLSX=/path/to/log.xlsx cargo test -p attendance-core -- --ignored --nocapture   # real file
```

Real attendance files contain personal data and are git-ignored; tests use anonymised fixtures.
`samples/attendance-log-template.xlsx` is the blank company template (headers only) and is tested by `real_template_headers_are_detected`.
