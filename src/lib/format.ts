import type { ReconStatus } from "./api";

// Backend timestamps are RFC 3339 with the branch offset (+07:00); show the wall-clock part as-is
// so the display never depends on the PC's timezone.
const TS = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/;

export function fmtTs(s: string | null | undefined): string {
  if (!s) return "—";
  const m = TS.exec(s);
  return m ? `${m[3]}/${m[2]}/${m[1].slice(2)} ${m[4]}:${m[5]}` : s;
}

/** RFC 3339 -> value for <input type="datetime-local"> */
export function toLocalInput(s: string | null | undefined): string {
  const m = s ? TS.exec(s) : null;
  return m ? `${m[1]}-${m[2]}-${m[3]}T${m[4]}:${m[5]}` : "";
}

export function fmtDate(d: string): string {
  const [y, m, day] = d.split("-");
  return `${day}/${m}/${y}`;
}

export function fmtMinutes(min: number | null | undefined): string {
  if (min == null) return "—";
  const sign = min < 0 ? "-" : "";
  const a = Math.abs(min);
  return `${sign}${Math.floor(a / 60)}h ${String(a % 60).padStart(2, "0")}m`;
}

export function fmtDiff(min: number | null | undefined): string {
  if (min == null) return "—";
  if (min === 0) return "0m";
  return `${min > 0 ? "+" : "-"}${fmtMinutes(Math.abs(min)).replace(/^0h /, "")}`;
}

export const STATUS_TONE: Record<ReconStatus, "blue" | "green" | "amber" | "red" | "purple" | "gray" | "default"> = {
  PENDING: "gray",
  MATCHED: "blue",
  APPROVED: "green",
  REJECTED: "red",
  AMBIGUOUS: "purple",
  NEEDS_REVIEW: "amber",
  REOPENED: "amber",
};

export const STATUS_LABEL: Record<string, string> = {
  PENDING: "Chờ xử lý",
  MATCHED: "Khớp",
  APPROVED: "Đã duyệt",
  REJECTED: "Không hợp lệ",
  AMBIGUOUS: "Chưa rõ",
  NEEDS_REVIEW: "Cần xem lại",
  REOPENED: "Mở lại",
  SUPERSEDED: "Đã thay thế",
};

const ISSUE_LABEL: Record<string, string> = {
  MISSING_EMPLOYEE_ID: "Thiếu mã nhân viên",
  INVALID_EMPLOYEE_ID: "Mã nhân viên không hợp lệ",
  INVALID_DATE: "Ngày không hợp lệ",
  INVALID_CHECK_IN: "Giờ vào không hợp lệ",
  INVALID_CHECK_OUT: "Giờ ra không hợp lệ",
  CHECK_OUT_NOT_AFTER_CHECK_IN: "Giờ ra không sau giờ vào",
  UNKNOWN_RECORD_TYPE: "Loại đơn không rõ",
  DUPLICATE_IN_FILE: "Trùng dòng trong file",
};

/** Import issue codes are stored as-is (e.g. "INVALID_DATE: '31/02'"); show them in Vietnamese. */
export function issueText(m: string): string {
  const [code, ...rest] = m.split(": ");
  const detail = rest.join(": ").replace(/^same data as (.+) row (\d+)$/, "giống $1 dòng $2");
  return (ISSUE_LABEL[code] ?? code) + (detail ? `: ${detail}` : "");
}

export const STATUSES: ReconStatus[] = ["PENDING", "MATCHED", "AMBIGUOUS", "NEEDS_REVIEW", "REOPENED", "APPROVED", "REJECTED"];

export const SOURCE_LABEL: Record<string, string> = {
  QR: "QR",
  CHECKIN_OUT: "CHECKIN/OUT",
  WORK_CONFIRMATION: "Đơn XNCT",
  UNCLASSIFIED: "Chưa phân loại",
  LEAVE: "Đơn phép",
  EMPTY: "Dòng trống",
  MANUAL: "Nhập tay",
  NONE: "—",
};

export const METHOD_LABEL: Record<string, string> = {
  QR_CHECKIN_PAIR: "QR + CHECKIN/OUT",
  QR_ONLY: "Chỉ có QR",
  CHECKIN_ONLY: "Chỉ có CHECKIN/OUT",
  MULTIPLE_CANDIDATES: "Nhiều bản ghi",
  NO_TIME_DATA: "Không có giờ",
  WORK_CONFIRMATION: "Đơn XNCT",
  UNCLASSIFIED: "Chưa phân loại",
};

export const currentMonth = () => new Date().toISOString().slice(0, 7);

/** UTC instants (audit timestamps) in the PC's local time. */
export const fmtInstant = (s: string) => new Date(s).toLocaleString("vi-VN");

export const ROLE_LABEL: Record<string, string> = { ADMIN: "Quản trị", MANAGER: "Quản lý", VIEWER: "Chỉ xem" };
