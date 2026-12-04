-- Upgrades a version 7 database to version 8, keeping every session and launch.
-- Each column added here is defined as `schema.sql` defines it, and each table is created as it
-- creates it, so an upgraded database and a new one hold the same tables.

ALTER TABLE sessions ADD COLUMN wrapper_boot_id TEXT;
ALTER TABLE sessions ADD COLUMN wrapper_start_ticks INTEGER
        CHECK((wrapper_boot_id IS NULL) = (wrapper_start_ticks IS NULL)
              AND (wrapper_boot_id IS NULL OR wrapper_pid IS NOT NULL));
ALTER TABLE sessions ADD COLUMN work TEXT NOT NULL DEFAULT 'untracked'
        CHECK(work IN ('unknown','untracked','unfinished','finished'));
ALTER TABLE sessions ADD COLUMN outcome TEXT
        CHECK((outcome IS NULL) = (work <> 'finished')
              AND (outcome IS NULL OR outcome IN ('merged','item-closed','declared')));
ALTER TABLE sessions ADD COLUMN outcome_item INTEGER REFERENCES tracker_references(id)
        CHECK((outcome_item IS NOT NULL) = (outcome IS 'item-closed'));
ALTER TABLE sessions ADD COLUMN outcome_head TEXT
        CHECK((outcome_head IS NOT NULL) = (outcome IS 'merged'));
ALTER TABLE sessions ADD COLUMN declarer TEXT
        CHECK((declarer IS NOT NULL) = (outcome IS 'declared')
              AND (declarer IS NULL OR declarer IN ('you','agent')));
ALTER TABLE sessions ADD COLUMN summary TEXT CHECK(summary IS NULL OR outcome IS 'declared');
ALTER TABLE sessions ADD COLUMN finished_at TEXT CHECK((finished_at IS NULL) = (outcome IS NULL));

ALTER TABLE session_links ADD COLUMN item_was_open INTEGER CHECK(item_was_open IN (0,1));
ALTER TABLE session_links ADD COLUMN item_open INTEGER CHECK(item_open IN (0,1));

ALTER TABLE launches ADD COLUMN wrapper_boot_id TEXT;
ALTER TABLE launches ADD COLUMN wrapper_start_ticks INTEGER
        CHECK((wrapper_boot_id IS NULL) = (wrapper_start_ticks IS NULL));
ALTER TABLE launches ADD COLUMN cutover INTEGER NOT NULL DEFAULT 0 CHECK(cutover IN (0,1));
ALTER TABLE launches ADD COLUMN branch TEXT;
ALTER TABLE launches ADD COLUMN client_started_at TEXT;

-- A launch still unended belongs to the cutover: its old launcher records `closed` however it
-- ends. A session whose own launch, the one it moved into last, belongs to the cutover is
-- untracked work. Any other session is unknown work, including one that ended after a takeover
-- left an earlier launch detached and unended.
UPDATE launches SET cutover=1 WHERE ended_at IS NULL;
UPDATE sessions SET work = CASE
    WHEN EXISTS(SELECT 1 FROM launches l WHERE l.launch_id=sessions.launch_id AND l.cutover=1)
    THEN 'untracked' ELSE 'unknown' END;

DROP TABLE worktree_claims;

CREATE TABLE worktrees(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    git_dir TEXT NOT NULL, git_dir_created_at TEXT NOT NULL,
    -- Its repository's common Git folder, which outlives the worktree.
    common_dir TEXT NOT NULL,
    branch TEXT, head TEXT,
    starter INTEGER REFERENCES sessions(id),
    made_for TEXT REFERENCES launches(launch_id),
    head_log_at TEXT, head_log_oid TEXT,
    seen_at TEXT NOT NULL,
    UNIQUE(git_dir, git_dir_created_at),
    CHECK((head_log_at IS NULL) = (head_log_oid IS NULL))
);
CREATE TABLE session_commits(
    session INTEGER NOT NULL REFERENCES sessions(id),
    checkout INTEGER NOT NULL REFERENCES worktrees(id),
    oid TEXT NOT NULL, branch TEXT, committed_at TEXT NOT NULL,
    shared INTEGER NOT NULL CHECK(shared IN (0,1)),
    -- When the reading that found it was taken.
    recorded_at TEXT NOT NULL,
    PRIMARY KEY(session, checkout, oid)
);
CREATE INDEX session_commits_checkout ON session_commits(checkout);
CREATE TABLE session_branches(
    session INTEGER NOT NULL REFERENCES sessions(id),
    checkout INTEGER NOT NULL REFERENCES worktrees(id),
    branch TEXT NOT NULL, first_seen_at TEXT NOT NULL,
    PRIMARY KEY(session, checkout, branch)
);
CREATE TABLE checkout_changes(
    checkout INTEGER NOT NULL REFERENCES worktrees(id),
    path TEXT NOT NULL, content TEXT NOT NULL,
    seen_at TEXT NOT NULL,
    session INTEGER REFERENCES sessions(id),
    PRIMARY KEY(checkout, path, content)
);
-- Commits a look found merged, by their repository's common Git folder: GitHub showed each in
-- a merged pull request whose fetched head contains it. No look asks about them again.
CREATE TABLE merged_commits(
    common_dir TEXT NOT NULL,
    oid TEXT NOT NULL,
    PRIMARY KEY(common_dir, oid)
);
CREATE TABLE session_pulls(
    session INTEGER NOT NULL REFERENCES sessions(id),
    repository TEXT NOT NULL, number INTEGER NOT NULL CHECK(number > 0),
    link TEXT NOT NULL CHECK(link IN ('pull-request','watch-pull-request','corroborated')),
    oid TEXT, linked_at TEXT NOT NULL,
    PRIMARY KEY(session, repository, number),
    CHECK((oid IS NOT NULL) = (link = 'corroborated'))
);
CREATE TABLE work_events(
    id INTEGER PRIMARY KEY,
    session INTEGER NOT NULL REFERENCES sessions(id),
    kind TEXT NOT NULL CHECK(kind IN ('finished','reopened')),
    recorded_at TEXT NOT NULL,
    session_received_at TEXT CHECK(session_received_at IS NULL OR kind = 'finished'),
    runtime_received_at TEXT
);
