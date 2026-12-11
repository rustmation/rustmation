ALTER TABLE credential_jobs
    ADD COLUMN model_list_embeddings boolean
    CHECK (model_list_embeddings IS NULL OR kind = 'models');
