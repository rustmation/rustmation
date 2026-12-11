CREATE INDEX runs_flow_last_production_idx
    ON runs (tenant_id, flow_id, created_at DESC, id DESC)
    INCLUDE (status, flow_version)
    WHERE mode = 'trigger';
