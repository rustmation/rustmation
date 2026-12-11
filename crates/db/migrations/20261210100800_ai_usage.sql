ALTER TABLE node_runs ADD COLUMN usage jsonb;

ALTER TABLE tenant_settings ADD COLUMN ai_token_budget bigint CHECK (ai_token_budget >= 0);

CREATE TABLE ai_usage_monthly (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    month date NOT NULL,
    input_tokens numeric NOT NULL DEFAULT 0,
    output_tokens numeric NOT NULL DEFAULT 0,
    cost_micros numeric NOT NULL DEFAULT 0,
    PRIMARY KEY (tenant_id, month)
);
