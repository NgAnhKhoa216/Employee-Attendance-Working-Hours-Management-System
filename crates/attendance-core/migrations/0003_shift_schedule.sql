-- Work-shift templates (start/end times) and the per-day shift each employee is scheduled for.
-- Late arrival is measured against the assigned shift; one shift per employee per day (rotating rosters).

CREATE TABLE shift_templates (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name          VARCHAR(100) NOT NULL UNIQUE,
    start_time    TIME         NOT NULL,
    -- An end time at or before the start time means the shift ends the next day.
    end_time      TIME         NOT NULL,
    grace_minutes INTEGER      NOT NULL DEFAULT 0 CHECK (grace_minutes BETWEEN 0 AND 240),
    is_active     BOOLEAN      NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ  NOT NULL DEFAULT now()
);

CREATE TABLE shift_assignments (
    employee_id VARCHAR(32) NOT NULL REFERENCES employees (employee_id),
    work_date   DATE        NOT NULL,
    template_id UUID        NOT NULL REFERENCES shift_templates (id),
    assigned_by UUID        NOT NULL REFERENCES app_users (id),
    assigned_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (employee_id, work_date)
);

CREATE INDEX idx_shift_assignments_date ON shift_assignments (work_date);
