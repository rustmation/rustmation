ALTER TABLE credentials ADD COLUMN external_fields jsonb NOT NULL DEFAULT '{}'::jsonb
    CHECK (jsonb_typeof(external_fields) = 'object');
