-- The listener's tables, built on Python's workflow tables in `src/tjentic/workflows/schema.sql`.
-- A database built from an older schema is copied beside itself and replaced, never upgraded.
CREATE UNIQUE INDEX IF NOT EXISTS item_name_in_worktree ON items(worktree,name);

-- Linked pull request waits and their decision receipts.
CREATE TABLE pr_waits(
    item TEXT PRIMARY KEY REFERENCES items(id),
    issue TEXT NOT NULL, pr TEXT NOT NULL, revision TEXT NOT NULL,
    host TEXT NOT NULL CHECK(host IN ('codex','claude')), profile TEXT NOT NULL,
    thread TEXT NOT NULL, generation INTEGER NOT NULL DEFAULT 1,
    condition TEXT NOT NULL DEFAULT 'merged',
    state TEXT NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','rebind','decided')),
    last_error TEXT
);
CREATE TABLE pr_decisions(
    id INTEGER PRIMARY KEY, item TEXT NOT NULL REFERENCES pr_waits(item),
    pr TEXT NOT NULL, revision TEXT NOT NULL, merge_oid TEXT,
    host TEXT NOT NULL, profile TEXT NOT NULL, thread TEXT NOT NULL,
    generation INTEGER NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('closeout','review')),
    reason TEXT NOT NULL, delivery TEXT NOT NULL, dispatch_token TEXT,
    UNIQUE(item,pr,revision,generation,kind)
);
CREATE UNIQUE INDEX pr_closeout_once
    ON pr_decisions(item,pr,revision) WHERE kind='closeout';
CREATE TRIGGER pr_owner_changed AFTER UPDATE OF thread,host ON items
WHEN NEW.thread != OLD.thread OR NEW.host != OLD.host
BEGIN
    UPDATE pr_waits SET generation=generation+1,state='rebind'
        WHERE item=NEW.id AND state!='decided';
END;

CREATE VIEW pr_wait_snapshot AS
SELECT w.item, w.issue, w.pr, w.revision, w.generation, w.state, w.condition,
       review.id IS NOT NULL AS review_requested, closeout.merge_oid
FROM pr_waits w
LEFT JOIN pr_decisions review
  ON review.item=w.item AND review.pr=w.pr AND review.revision=w.revision
 AND review.generation=w.generation AND review.kind='review'
 AND review.host=w.host AND review.profile=w.profile AND review.thread=w.thread
LEFT JOIN pr_decisions closeout
  ON closeout.item=w.item AND closeout.pr=w.pr AND closeout.revision=w.revision
 AND closeout.kind='closeout';

CREATE VIEW pr_eligible AS
SELECT w.item, i.name, w.issue, w.pr, w.revision, w.generation, w.host, w.profile, w.thread
FROM pr_waits w
JOIN items i ON i.id=w.item AND i.host=w.host AND i.thread=w.thread
WHERE w.state='pending' AND w.condition='merged' AND i.hold IS NULL AND i.phase IN ('assigned','ready')
AND (i.phase!='ready' OR EXISTS (
    SELECT 1 FROM checks c
    WHERE c.item=i.id AND c.revision=w.revision AND c.exit_code=0
      AND c.attempt=(SELECT MAX(attempt) FROM checks WHERE item=i.id)
))
AND NOT EXISTS (
    SELECT 1 FROM transfers t LEFT JOIN deliveries a ON a.id=t.action_delivery
    WHERE t.item=i.id AND (t.state='offered' OR
          (t.state='accepted' AND t.action_delivery IS NOT NULL AND a.state IS NOT 'done'))
);

CREATE VIEW pr_deliverable AS
SELECT d.id, w.item AS item_key, w.name AS item, d.pr, d.revision, d.reason,
       d.host, d.profile, d.thread, d.delivery
FROM pr_eligible w JOIN pr_decisions d
  ON d.item=w.item AND d.generation=w.generation AND d.pr=w.pr AND d.revision=w.revision
 AND d.host=w.host AND d.profile=w.profile AND d.thread=w.thread
WHERE d.kind='review';

-- Native sessions, TJ launches and tracker links. A launch's `end_reason` holds how it ended, by the
-- names of `session::Ending`; a name from an older build reads as unrecorded. A wrapper's boot ID
-- and start ticks are the kernel's own count of when it started, read on Linux and NULL together.
CREATE TABLE tracker_references(
    id INTEGER PRIMARY KEY,
    provider TEXT NOT NULL, scope TEXT NOT NULL, native_id TEXT NOT NULL,
    UNIQUE(provider, scope, native_id)
);
CREATE TABLE sessions(
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    native_id TEXT NOT NULL,
    cwd TEXT NOT NULL, worktree TEXT, terminal_kind TEXT, terminal_id TEXT,
    wrapper_pid INTEGER, wrapper_started_at TEXT,
    wrapper_boot_id TEXT, wrapper_start_ticks INTEGER,
    title TEXT, parent TEXT, launch_id TEXT,
    started_at TEXT NOT NULL,
    closing_requested_at TEXT, ended_at TEXT, end_reason TEXT,
    UNIQUE(host, native_id),
    CHECK((wrapper_pid IS NULL) = (wrapper_started_at IS NULL)),
    CHECK((wrapper_boot_id IS NULL) = (wrapper_start_ticks IS NULL)),
    CHECK((ended_at IS NULL) = (end_reason IS NULL)),
    CHECK(closing_requested_at IS NULL OR ended_at IS NULL)
);
CREATE INDEX sessions_launch ON sessions(launch_id);
CREATE TABLE session_links(
    session INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    reference INTEGER NOT NULL REFERENCES tracker_references(id),
    role TEXT NOT NULL, linked_at TEXT NOT NULL,
    PRIMARY KEY(session, reference)
);
CREATE INDEX session_links_reference ON session_links(reference);
CREATE TABLE launches(
    id INTEGER PRIMARY KEY,
    launch_id TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    title TEXT, cwd TEXT NOT NULL, worktree TEXT, terminal_kind TEXT, terminal_id TEXT,
    wrapper_pid INTEGER NOT NULL, wrapper_started_at TEXT NOT NULL,
    wrapper_boot_id TEXT, wrapper_start_ticks INTEGER,
    reference INTEGER REFERENCES tracker_references(id),
    parent TEXT, created_at TEXT NOT NULL,
    session INTEGER REFERENCES sessions(id),
    closing_requested_at TEXT, ended_at TEXT, end_reason TEXT,
    open INTEGER NOT NULL DEFAULT 0 CHECK(open IN (0,1)),
    CHECK((wrapper_boot_id IS NULL) = (wrapper_start_ticks IS NULL)),
    CHECK((ended_at IS NULL) = (end_reason IS NULL)),
    CHECK(closing_requested_at IS NULL OR ended_at IS NULL)
);
CREATE INDEX launches_reference ON launches(reference);
-- One row for each guarded takeover of a session from one launch to the next.
CREATE TABLE session_resumes(
    session INTEGER NOT NULL REFERENCES sessions(id),
    source TEXT NOT NULL REFERENCES launches(launch_id),
    destination TEXT NOT NULL REFERENCES launches(launch_id),
    PRIMARY KEY(session, source, destination)
);

-- Before contacting a tracker, persist the caller's request UUID or the default UUID
-- derived from the destination and content. A retry reuses that identity.
CREATE TABLE item_requests(
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL, scope TEXT NOT NULL, destination TEXT NOT NULL,
    title TEXT NOT NULL, description TEXT NOT NULL,
    -- A JSON object of the destination's declared field names and their values.
    fields TEXT NOT NULL,
    parent INTEGER REFERENCES tracker_references(id),
    requested_at TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('requested','attempted','created','complete')),
    -- When the attempt whose outcome is unknown started.
    attempted_at TEXT,
    -- The last refusal, interruption or failed later step.
    detail TEXT,
    -- One tracker item belongs to at most one request.
    reference INTEGER UNIQUE REFERENCES tracker_references(id),
    url TEXT,
    CHECK((state = 'attempted') = (attempted_at IS NOT NULL)),
    CHECK((state IN ('created','complete')) = (reference IS NOT NULL)),
    CHECK(state <> 'complete' OR detail IS NULL)
);

-- Errors TJ recorded, numbered by SQLite's row number. Nothing deletes one, so no number is
-- reused until a schema change rebuilds the database, which starts again at 1 and keeps the old
-- reports in its copy. A report can come before its session's row, so it holds the session's
-- handle, not a reference to `sessions`.
CREATE TABLE reports(
    id INTEGER PRIMARY KEY,
    recorded_at TEXT NOT NULL,
    host TEXT CHECK(host IN ('claude','codex')), native_id TEXT,
    tj_version TEXT NOT NULL, client_version TEXT,
    command TEXT NOT NULL, output TEXT NOT NULL,
    CHECK((host IS NULL) = (native_id IS NULL))
);

-- Messages to a session, in the order they were first sent. The sender names each one before
-- sending, so sending it again stores nothing new. Like a report, a message holds its session's
-- handle, not a reference to `sessions`, so storing one never waits for the session's row.
-- Sending and receipts find a row by its UUIDs' text, so both must be spelled as `tj` writes
-- them: 36 lowercase characters, which only the hyphenated form has.
CREATE TABLE messages(
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK(length(id) = 36 AND id = lower(id)),
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    native_id TEXT NOT NULL CHECK(length(native_id) = 36 AND native_id = lower(native_id)),
    body TEXT NOT NULL
);
CREATE INDEX messages_recipient ON messages(host, native_id);
-- The messages their session's driver has delivered.
CREATE TABLE receipts(
    message TEXT NOT NULL PRIMARY KEY REFERENCES messages(id)
);
