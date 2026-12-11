CREATE TYPE execution_data_policy AS ENUM ('full', 'on_error', 'none');

ALTER TABLE flows ADD COLUMN settings jsonb NOT NULL DEFAULT '{}';

CREATE TABLE tenant_settings (
    tenant_id          uuid PRIMARY KEY REFERENCES tenants (id) ON DELETE CASCADE,
    data_policy        execution_data_policy NOT NULL DEFAULT 'on_error',
    retention_days     integer NOT NULL DEFAULT 14 CHECK (retention_days > 0),
    max_runs_per_flow  integer NOT NULL DEFAULT 10000 CHECK (max_runs_per_flow > 0)
);

-- Existing run snapshots retain their execution data. Enqueueing new runs
-- resolves the effective policy from the flow, tenant, and run mode.
ALTER TABLE runs ADD COLUMN data_policy execution_data_policy NOT NULL DEFAULT 'full';

CREATE INDEX runs_retention_age_idx ON runs (tenant_id, finished_at, id)
    WHERE finished_at IS NOT NULL;

CREATE FUNCTION apply_execution_data_policy() RETURNS trigger AS $$
BEGIN
    IF NEW.data_policy = 'none' OR (NEW.data_policy = 'on_error' AND NEW.status = 'succeeded') THEN
        DELETE FROM node_run_outputs WHERE run_id = NEW.id;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Covers finish, immediate cancellation, and terminal stale-worker recovery
-- in the same transaction that changes the run status.
CREATE TRIGGER runs_apply_execution_data_policy
    AFTER UPDATE OF status ON runs
    FOR EACH ROW WHEN (OLD.status IS DISTINCT FROM NEW.status
        AND NEW.status IN ('succeeded', 'failed', 'cancelled'))
    EXECUTE FUNCTION apply_execution_data_policy();
