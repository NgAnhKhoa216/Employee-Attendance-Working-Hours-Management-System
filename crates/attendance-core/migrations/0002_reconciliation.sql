-- Dual-source reconciliation (layer 2) and manager-approved attendance (layer 3).

CREATE TABLE attendance_reconciliation (
    id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    employee_id      VARCHAR(32) NOT NULL REFERENCES employees (employee_id),
    attendance_date  DATE        NOT NULL,
    shift_id         UUID        NOT NULL REFERENCES shifts (id),
    -- ATTENDANCE = QR/CHECKIN-OUT session; WORK_CONFIRMATION and UNCLASSIFIED records are never
    -- merged into an ordinary session, each gets its own candidate (session_seq = 1, 2, ...).
    session_kind     VARCHAR(32) NOT NULL CHECK (session_kind IN ('ATTENDANCE', 'WORK_CONFIRMATION', 'UNCLASSIFIED')),
    session_seq      INTEGER     NOT NULL DEFAULT 1 CHECK (session_seq >= 1),
    status           VARCHAR(16) NOT NULL CHECK (status IN
                       ('PENDING', 'MATCHED', 'APPROVED', 'REJECTED', 'AMBIGUOUS', 'NEEDS_REVIEW', 'REOPENED')),
    matching_method  VARCHAR(32) NOT NULL CHECK (matching_method IN
                       ('QR_CHECKIN_PAIR', 'QR_ONLY', 'CHECKIN_ONLY', 'MULTIPLE_CANDIDATES',
                        'NO_TIME_DATA', 'WORK_CONFIRMATION', 'UNCLASSIFIED')),
    -- Set when a re-import changed the source data of an already approved session.
    source_changed   BOOLEAN     NOT NULL DEFAULT FALSE,
    rejection_reason TEXT,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (employee_id, attendance_date, shift_id, session_kind, session_seq)
);

CREATE INDEX idx_recon_date ON attendance_reconciliation (attendance_date);
CREATE INDEX idx_recon_status ON attendance_reconciliation (status);

CREATE TABLE reconciliation_sources (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    reconciliation_id UUID        NOT NULL REFERENCES attendance_reconciliation (id),
    raw_record_id     UUID        NOT NULL REFERENCES raw_attendance_records (id),
    source_type       VARCHAR(32) NOT NULL CHECK (source_type IN ('QR', 'CHECKIN_OUT', 'WORK_CONFIRMATION', 'UNCLASSIFIED')),
    is_selected       BOOLEAN     NOT NULL DEFAULT FALSE,
    -- Sources replaced by a later import stay linked but inactive (never deleted).
    is_active         BOOLEAN     NOT NULL DEFAULT TRUE,
    superseded_at     TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (reconciliation_id, raw_record_id)
);

CREATE INDEX idx_sources_recon ON reconciliation_sources (reconciliation_id);
CREATE INDEX idx_sources_raw ON reconciliation_sources (raw_record_id);

CREATE TRIGGER reconciliation_sources_no_delete
    BEFORE DELETE ON reconciliation_sources
    FOR EACH ROW EXECUTE FUNCTION forbid_modification();

CREATE TABLE approved_attendance (
    id                 UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    reconciliation_id  UUID         NOT NULL REFERENCES attendance_reconciliation (id),
    employee_id        VARCHAR(32)  NOT NULL REFERENCES employees (employee_id),
    attendance_date    DATE         NOT NULL,
    shift_id           UUID         NOT NULL REFERENCES shifts (id),
    approved_check_in  TIMESTAMPTZ  NOT NULL,
    approved_check_out TIMESTAMPTZ  NOT NULL,
    check_in_source    VARCHAR(32)  NOT NULL,
    check_out_source   VARCHAR(32)  NOT NULL,
    check_in_location  VARCHAR(255),
    check_out_location VARCHAR(255),
    -- APPROVED = current official version; SUPERSEDED = earlier version kept for audit.
    status             VARCHAR(16)  NOT NULL CHECK (status IN ('APPROVED', 'SUPERSEDED')),
    approved_by        UUID         NOT NULL REFERENCES app_users (id),
    approved_at        TIMESTAMPTZ  NOT NULL DEFAULT now(),
    manager_note       TEXT,
    version            INTEGER      NOT NULL CHECK (version >= 1),
    UNIQUE (reconciliation_id, version),
    CHECK (approved_check_out > approved_check_in),
    CHECK (approved_check_out - approved_check_in <= INTERVAL '24 hours'),
    -- One official session can never overlap another for the same employee: prevents double counting.
    EXCLUDE USING gist (
        employee_id WITH =,
        tstzrange(approved_check_in, approved_check_out) WITH &&
    ) WHERE (status = 'APPROVED')
);

CREATE UNIQUE INDEX uq_one_current_approval ON approved_attendance (reconciliation_id) WHERE status = 'APPROVED';
CREATE INDEX idx_approved_date ON approved_attendance (attendance_date) WHERE status = 'APPROVED';

-- Approved rows are protected: the only allowed change is APPROVED -> SUPERSEDED (reopen / re-approve).
CREATE FUNCTION protect_approved_attendance() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'approved_attendance rows cannot be deleted';
    END IF;
    IF OLD.status = 'APPROVED' AND NEW.status = 'SUPERSEDED'
       AND (to_jsonb(NEW) - 'status') = (to_jsonb(OLD) - 'status') THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'approved_attendance rows are read-only (reopen the reconciliation instead)';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER approved_attendance_protect
    BEFORE UPDATE OR DELETE ON approved_attendance
    FOR EACH ROW EXECUTE FUNCTION protect_approved_attendance();

CREATE TABLE attendance_field_selections (
    id                     UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    approved_attendance_id UUID        NOT NULL REFERENCES approved_attendance (id),
    field_name             VARCHAR(32) NOT NULL CHECK (field_name IN
                             ('check_in', 'check_out', 'check_in_location', 'check_out_location')),
    selected_source        VARCHAR(32) NOT NULL CHECK (selected_source IN
                             ('QR', 'CHECKIN_OUT', 'WORK_CONFIRMATION', 'UNCLASSIFIED', 'MANUAL', 'NONE')),
    source_raw_record_id   UUID REFERENCES raw_attendance_records (id),
    original_value         TEXT,
    approved_value         TEXT,
    modified_by            UUID        NOT NULL REFERENCES app_users (id),
    modification_reason    TEXT,
    UNIQUE (approved_attendance_id, field_name),
    CHECK (selected_source <> 'MANUAL' OR length(trim(coalesce(modification_reason, ''))) > 0)
);

CREATE TRIGGER attendance_field_selections_immutable
    BEFORE UPDATE OR DELETE ON attendance_field_selections
    FOR EACH ROW EXECUTE FUNCTION forbid_modification();

CREATE TABLE attendance_approval_history (
    id                     UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    reconciliation_id      UUID        NOT NULL REFERENCES attendance_reconciliation (id),
    approved_attendance_id UUID REFERENCES approved_attendance (id),
    action                 VARCHAR(40) NOT NULL CHECK (action IN
                             ('CANDIDATE_CREATED', 'SOURCES_UPDATED', 'SOURCE_CHANGED_AFTER_APPROVAL',
                              'APPROVE', 'KEEP_PENDING', 'REJECT', 'REOPEN')),
    previous_status        VARCHAR(16),
    new_status             VARCHAR(16) NOT NULL,
    performed_by           UUID REFERENCES app_users (id),
    reason                 TEXT,
    import_batch_id        UUID REFERENCES import_batches (id),
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_history_recon ON attendance_approval_history (reconciliation_id, created_at);

CREATE TRIGGER attendance_approval_history_append_only
    BEFORE UPDATE OR DELETE ON attendance_approval_history
    FOR EACH ROW EXECUTE FUNCTION forbid_modification();

-- Candidates are never silently discarded.
CREATE TRIGGER attendance_reconciliation_no_delete
    BEFORE DELETE ON attendance_reconciliation
    FOR EACH ROW EXECUTE FUNCTION forbid_modification();
