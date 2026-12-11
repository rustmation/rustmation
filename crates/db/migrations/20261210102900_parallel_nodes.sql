-- NULL until the worker resolves the requested execution mode for this run.
ALTER TABLE runs ADD COLUMN parallel_nodes boolean;
