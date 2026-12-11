-- The original palette (enum value 1) is used when a logo is saved before any
-- color scheme has been configured.
ALTER TABLE appearance_defaults
    ALTER COLUMN light_scheme SET DEFAULT 1,
    ALTER COLUMN dark_scheme SET DEFAULT 1,
    ADD COLUMN logo_mime_type TEXT,
    ADD COLUMN logo_data BYTEA,
    ADD CONSTRAINT appearance_logo CHECK (
        (logo_mime_type IS NULL AND logo_data IS NULL)
        OR (
            logo_mime_type IS NOT NULL AND logo_mime_type IN ('image/jpeg', 'image/png', 'image/webp')
            AND logo_data IS NOT NULL AND octet_length(logo_data) BETWEEN 1 AND 524288
        )
    );
