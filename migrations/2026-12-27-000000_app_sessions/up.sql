-- Codex's old answers cannot authorize loading another client's files.
DROP TABLE trusted_folders;

-- A relay can own several conversations using the same revision. The empty key is
-- for a process that never shares a launch, including an earlier build's holds.
ALTER TABLE loaded RENAME TO process_holds;
CREATE TABLE loaded(
    copy INTEGER NOT NULL REFERENCES copies(generation),
    process INTEGER NOT NULL, started INTEGER NOT NULL,
    held_at TEXT NOT NULL, launch TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(copy, process, started, launch)
) STRICT;
INSERT INTO loaded(copy,process,started,held_at)
SELECT copy,process,started,held_at FROM process_holds;
DROP TABLE process_holds;

-- A resume or fork can inherit instructions older than its current project selection.
-- Keep only a digest of what the conversation has seen.
CREATE TABLE session_standards(
    host TEXT NOT NULL, native_id TEXT NOT NULL,
    digest BLOB NOT NULL,
    PRIMARY KEY(host, native_id),
    FOREIGN KEY(host, native_id) REFERENCES sessions(host, native_id) ON DELETE CASCADE
) STRICT;
