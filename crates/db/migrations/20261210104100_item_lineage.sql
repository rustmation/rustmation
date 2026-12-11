-- One optional ancestry map per output item, in the same order as items.
ALTER TABLE node_run_outputs ADD COLUMN lineage JSONB;
