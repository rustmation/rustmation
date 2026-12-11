ALTER TABLE trigger_registrations
    DROP CONSTRAINT trigger_registrations_kind_check,
    ADD CONSTRAINT trigger_registrations_kind_check CHECK (kind IN ('webhook', 'cron', 'poll')),
    ADD COLUMN generation uuid NOT NULL DEFAULT gen_random_uuid(),
    ADD COLUMN state jsonb NOT NULL DEFAULT '{}'::jsonb;

CREATE INDEX trigger_poll_due_idx ON trigger_registrations (next_fire_at)
    WHERE kind = 'poll' AND next_fire_at IS NOT NULL;

CREATE TABLE trigger_deliveries (
    tenant_id uuid NOT NULL,
    flow_id uuid NOT NULL,
    generation uuid NOT NULL,
    event_key bytea NOT NULL CHECK (octet_length(event_key) = 32),
    PRIMARY KEY (tenant_id, flow_id, generation, event_key),
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE
);
