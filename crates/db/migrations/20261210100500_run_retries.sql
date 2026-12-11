ALTER TABLE runs
    ADD COLUMN settings jsonb NOT NULL DEFAULT '{}',
    ADD COLUMN retry_of uuid;

ALTER TABLE node_runs
    ADD COLUMN attempts integer NOT NULL DEFAULT 0,
    ADD COLUMN error_count integer NOT NULL DEFAULT 0,
    ADD COLUMN retry_at timestamptz;

ALTER TABLE webhook_listeners ADD COLUMN settings jsonb;
