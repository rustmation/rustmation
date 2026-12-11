CREATE TABLE trigger_registrations (
    tenant_id     uuid NOT NULL,
    flow_id       uuid NOT NULL,
    node_id       text NOT NULL,
    kind          text NOT NULL CHECK (kind IN ('webhook', 'cron')),
    key           text NOT NULL,
    config        jsonb NOT NULL,
    next_fire_at  timestamptz,
    PRIMARY KEY (tenant_id, flow_id, node_id),
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX trigger_webhook_path_idx ON trigger_registrations (tenant_id, key)
    WHERE kind = 'webhook';
CREATE INDEX trigger_cron_due_idx ON trigger_registrations (next_fire_at)
    WHERE kind = 'cron' AND next_fire_at IS NOT NULL;

ALTER TABLE runs
    ADD COLUMN trigger_node text,
    ADD COLUMN response_mode text,
    ADD COLUMN response jsonb,
    ADD COLUMN response_until timestamptz;

CREATE INDEX runs_webhook_response_expiry_idx ON runs (response_until) WHERE response IS NOT NULL;

CREATE TRIGGER runs_response_notify
    AFTER UPDATE OF response ON runs
    FOR EACH ROW WHEN (NEW.response IS NOT NULL AND OLD.response IS DISTINCT FROM NEW.response)
    EXECUTE FUNCTION notify_run_event();

ALTER TABLE credentials ADD COLUMN inbound_verifier text;
ALTER TABLE flows ADD COLUMN legacy_webhook_secret_hash bytea;

CREATE TABLE webhook_listeners (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id uuid NOT NULL,
    flow_id uuid NOT NULL,
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    node_id text NOT NULL,
    token_hash bytea NOT NULL UNIQUE,
    config jsonb NOT NULL,
    definition jsonb,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '2 minutes',
    run_id uuid,
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX webhook_listeners_expiry_idx ON webhook_listeners (expires_at);
