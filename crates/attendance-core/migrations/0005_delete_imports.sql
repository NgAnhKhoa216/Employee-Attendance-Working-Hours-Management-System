-- Deleting an imported file: the batch row is kept as an audit record (deleted_at / deleted_by),
-- its raw rows and everything derived only from them are removed. The immutability triggers stay,
-- but let one transaction through when it sets app.purge_import = 'on' (only service::import::delete_batch does).

ALTER TABLE import_batches
    ADD COLUMN deleted_at TIMESTAMPTZ,
    ADD COLUMN deleted_by UUID REFERENCES app_users (id);

CREATE OR REPLACE FUNCTION forbid_modification() RETURNS trigger AS $$
BEGIN
    IF current_setting('app.purge_import', true) = 'on' THEN
        IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION '% is immutable (% blocked)', TG_TABLE_NAME, TG_OP;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE FUNCTION protect_approved_attendance() RETURNS trigger AS $$
BEGIN
    IF current_setting('app.purge_import', true) = 'on' AND TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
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
