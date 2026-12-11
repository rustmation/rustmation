CREATE TABLE mcp_oauth_clients (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name text NOT NULL,
    redirect_uris text[] NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '30 days'
);

CREATE TABLE mcp_oauth_codes (
    code_hash bytea PRIMARY KEY,
    client_id uuid NOT NULL REFERENCES mcp_oauth_clients (id) ON DELETE CASCADE,
    tenant_id uuid NOT NULL,
    user_id uuid NOT NULL,
    redirect_uri text NOT NULL,
    resource text NOT NULL,
    challenge text NOT NULL,
    scopes text[] NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '2 minutes',
    FOREIGN KEY (tenant_id, user_id) REFERENCES memberships (tenant_id, user_id) ON DELETE CASCADE
);
CREATE INDEX mcp_oauth_codes_expiry_idx ON mcp_oauth_codes (expires_at);
CREATE INDEX mcp_oauth_clients_expiry_idx ON mcp_oauth_clients (expires_at);

ALTER TABLE api_tokens ADD COLUMN resource text;
