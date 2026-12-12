-- Scoped package tests use a fresh installed snapshot for each run. These
-- fields identify the editable member and the upstream graph across snapshots.
ALTER TABLE runs
    ADD COLUMN package_node_source uuid,
    ADD COLUMN package_node_upstream text,
    ADD CHECK ((package_node_source IS NULL) = (package_node_upstream IS NULL));
