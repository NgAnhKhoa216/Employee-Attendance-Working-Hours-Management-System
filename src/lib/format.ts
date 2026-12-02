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

export const STATUSES: ReconStatus[] = ["PENDING", "MATCHED", "AMBIGUOUS", "NEEDS_REVIEW", "REOPENED", "APPROVED", "REJECTED"];

export const SOURCE_LABEL: Record<string, string> = {
  QR: "QR",
  CHECKIN_OUT: "CHECKIN/OUT",
  WORK_CONFIRMATION: "Work confirmation",
  UNCLASSIFIED: "Unclassified",
  MANUAL: "Manual",
  NONE: "—",
};

export const METHOD_LABEL: Record<string, string> = {
  QR_CHECKIN_PAIR: "QR + CHECKIN/OUT",
  QR_ONLY: "QR only",
  CHECKIN_ONLY: "CHECKIN/OUT only",
  MULTIPLE_CANDIDATES: "Multiple records",
  NO_TIME_DATA: "No times",
  WORK_CONFIRMATION: "Work confirmation",
  UNCLASSIFIED: "Unclassified",
};

export const currentMonth = () => new Date().toISOString().slice(0, 7);

/** UTC instants (audit timestamps) in the PC's local time. */
export const fmtInstant = (s: string) => new Date(s).toLocaleString("vi-VN");
