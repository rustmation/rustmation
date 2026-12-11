CREATE INDEX runs_tenant_created_idx ON runs (tenant_id, created_at DESC, id DESC);
