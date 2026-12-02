-- A manager accepts the reason for a late / missed check-in day: it stays visible but is no longer
-- counted as a violation. Removing the excuse counts it again.
CREATE TABLE attendance_excuses (
    employee_id VARCHAR(32) NOT NULL REFERENCES employees (employee_id),
    work_date   DATE        NOT NULL,
    note        TEXT        NOT NULL CHECK (btrim(note) <> ''),
    excused_by  UUID        NOT NULL REFERENCES app_users (id),
    excused_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (employee_id, work_date)
);
