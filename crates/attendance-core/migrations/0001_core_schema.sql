-- Core schema: users, employees, shifts, import batches and immutable raw attendance records.

CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE app_users (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    username     VARCHAR(64)  NOT NULL UNIQUE,
    display_name VARCHAR(200) NOT NULL,
    role         VARCHAR(16)  NOT NULL CHECK (role IN ('ADMIN', 'MANAGER', 'VIEWER')),
    is_active    BOOLEAN      NOT NULL DEFAULT TRUE,
    created_at   TIMESTAMPTZ  NOT NULL DEFAULT now()
);

-- Default administrator so a fresh install can approve attendance.
INSERT INTO app_users (id, username, display_name, role)
VALUES ('00000000-0000-0000-0000-000000000001', 'admin', 'Quản trị viên', 'ADMIN');

CREATE TABLE employees (
    employee_id VARCHAR(32)  PRIMARY KEY,
    full_name   VARCHAR(200) NOT NULL,
    workplace   VARCHAR(200),
    department  VARCHAR(200),
    updated_at  TIMESTAMPTZ  NOT NULL DEFAULT now()
);

CREATE TABLE shifts (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    code          VARCHAR(64)  NOT NULL UNIQUE,
    name          VARCHAR(200) NOT NULL,
    break_minutes INTEGER      NOT NULL DEFAULT 0 CHECK (break_minutes >= 0),
    created_at    TIMESTAMPTZ  NOT NULL DEFAULT now()
);

CREATE TABLE import_batches (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    file_name   TEXT        NOT NULL,
    file_hash   VARCHAR(64) NOT NULL,
    imported_by UUID        NOT NULL REFERENCES app_users (id),
    imported_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    total_rows  INTEGER     NOT NULL,
    error_rows  INTEGER     NOT NULL,
    summary     JSONB       NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE raw_attendance_records (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    import_batch_id     UUID        NOT NULL REFERENCES import_batches (id),
    worksheet           TEXT        NOT NULL,
    row_number          INTEGER     NOT NULL,
    -- Original values exactly as read from the file.
    employee_id         VARCHAR(32),
    employee_name       TEXT,
    workplace           TEXT,
    attendance_date_raw TEXT,
    weekday_raw         TEXT,
    shift_raw           TEXT,
    check_in_raw        TEXT,
    check_out_raw       TEXT,
    check_in_location   TEXT,
    check_out_location  TEXT,
    record_type_raw     TEXT,
    reason              TEXT,
    original_cells      JSONB       NOT NULL,
    -- Parsed values (NULL when the original could not be parsed).
    attendance_date     DATE,
    shift_id            UUID REFERENCES shifts (id),
    check_in_at         TIMESTAMPTZ,
    check_out_at        TIMESTAMPTZ,
    record_type         VARCHAR(32) NOT NULL CHECK (record_type IN
                          ('QR', 'CHECKIN_OUT', 'LEAVE', 'WORK_CONFIRMATION', 'UNCLASSIFIED', 'EMPTY')),
    validation_errors   TEXT[]      NOT NULL DEFAULT '{}',
    warnings            TEXT[]      NOT NULL DEFAULT '{}',
    content_hash        VARCHAR(64) NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (import_batch_id, worksheet, row_number)
);

CREATE INDEX idx_raw_group ON raw_attendance_records (employee_id, attendance_date, shift_id);
CREATE INDEX idx_raw_batch ON raw_attendance_records (import_batch_id);

-- Raw records are immutable: no update or delete, ever.
CREATE FUNCTION forbid_modification() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION '% is immutable (% blocked)', TG_TABLE_NAME, TG_OP;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER raw_attendance_records_immutable
    BEFORE UPDATE OR DELETE ON raw_attendance_records
    FOR EACH ROW EXECUTE FUNCTION forbid_modification();

CREATE TRIGGER import_batches_immutable
    BEFORE UPDATE OR DELETE ON import_batches
    FOR EACH ROW EXECUTE FUNCTION forbid_modification();
