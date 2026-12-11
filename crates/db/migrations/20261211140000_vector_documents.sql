ALTER TABLE ai_vectors ADD COLUMN source_id text;

CREATE INDEX ai_vectors_document_idx
    ON ai_vectors (tenant_id, collection, source_id)
    WHERE source_id IS NOT NULL;
