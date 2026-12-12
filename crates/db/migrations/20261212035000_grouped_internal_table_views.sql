ALTER TABLE internal_table_views
    DROP CONSTRAINT internal_table_views_filters_check,
    ADD CONSTRAINT internal_table_views_filters_check
        CHECK (jsonb_typeof(filters) IN ('array', 'object'));
