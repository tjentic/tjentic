-- The listener's tables, built on Python's workflow tables in `src/tjentic/workflows/schema.sql`.
-- A database at version 7 or later is copied beside itself and upgraded by the `upgrade-vN.sql`
-- steps, which must leave the tables this file builds. One from an older schema is copied and
-- replaced.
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

-- Native sessions, TJ launches and tracker links.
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
    title TEXT, parent TEXT, launch_id TEXT,
    started_at TEXT NOT NULL,
    closing_requested_at TEXT, ended_at TEXT, end_reason TEXT,
    -- On Linux, the boot the wrapper started in and its start in clock ticks after it.
    wrapper_boot_id TEXT,
    wrapper_start_ticks INTEGER
        CHECK((wrapper_boot_id IS NULL) = (wrapper_start_ticks IS NULL)
              AND (wrapper_boot_id IS NULL OR wrapper_pid IS NOT NULL)),
    -- Whether the session's work is finished, and how. The upgrade from version 7 makes a
    -- session `untracked` when its current launch had no ending, and `unknown` otherwise.
    work TEXT NOT NULL DEFAULT 'untracked'
        CHECK(work IN ('unknown','untracked','unfinished','finished')),
    outcome TEXT
        CHECK((outcome IS NULL) = (work <> 'finished')
              AND (outcome IS NULL OR outcome IN ('merged','item-closed','declared'))),
    -- The closed item, for `item-closed`.
    outcome_item INTEGER REFERENCES tracker_references(id)
        CHECK((outcome_item IS NOT NULL) = (outcome IS 'item-closed')),
    -- The merged head, for `merged`.
    outcome_head TEXT CHECK((outcome_head IS NOT NULL) = (outcome IS 'merged')),
    declarer TEXT
        CHECK((declarer IS NOT NULL) = (outcome IS 'declared')
              AND (declarer IS NULL OR declarer IN ('you','agent'))),
    summary TEXT CHECK(summary IS NULL OR outcome IS 'declared'),
    finished_at TEXT CHECK((finished_at IS NULL) = (outcome IS NULL)),
    UNIQUE(host, native_id),
    CHECK((wrapper_pid IS NULL) = (wrapper_started_at IS NULL)),
    CHECK((ended_at IS NULL) = (end_reason IS NULL)),
    CHECK(closing_requested_at IS NULL OR ended_at IS NULL)
);
CREATE INDEX sessions_launch ON sessions(launch_id);
CREATE TABLE session_links(
    session INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    reference INTEGER NOT NULL REFERENCES tracker_references(id),
    role TEXT NOT NULL, linked_at TEXT NOT NULL,
    -- Whether the item was open at TJ's first look after the link, until then NULL.
    item_was_open INTEGER CHECK(item_was_open IN (0,1)),
    -- Whether the item was open at TJ's latest look that asked about it, until then NULL.
    item_open INTEGER CHECK(item_open IN (0,1)),
    PRIMARY KEY(session, reference)
);
CREATE INDEX session_links_reference ON session_links(reference);
CREATE TABLE launches(
    id INTEGER PRIMARY KEY,
    launch_id TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    title TEXT, cwd TEXT NOT NULL, worktree TEXT, terminal_kind TEXT, terminal_id TEXT,
    wrapper_pid INTEGER NOT NULL, wrapper_started_at TEXT NOT NULL,
    reference INTEGER REFERENCES tracker_references(id),
    parent TEXT, created_at TEXT NOT NULL,
    session INTEGER REFERENCES sessions(id),
    closing_requested_at TEXT, ended_at TEXT, end_reason TEXT,
    open INTEGER NOT NULL DEFAULT 0 CHECK(open IN (0,1)),
    -- On Linux, the boot the wrapper started in and its start in clock ticks after it.
    wrapper_boot_id TEXT,
    wrapper_start_ticks INTEGER CHECK((wrapper_boot_id IS NULL) = (wrapper_start_ticks IS NULL)),
    -- Whether the launch was still unended when endings began to be recorded.
    cutover INTEGER NOT NULL DEFAULT 0 CHECK(cutover IN (0,1)),
    -- The branch its folder held when it bound, never changed after. NULL before it bound, or when
    -- the folder was no checkout or its `HEAD` was detached.
    branch TEXT,
    -- When the launcher marked the client started: after its standards check and its own start,
    -- Codex's `acquire` included, never at bind. NULL until then.
    client_started_at TEXT,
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

-- Each checkout TJ reads, identified by its Git folder and that folder's creation time. A
-- worktree under `.worktrees/` has one starter, set once.
CREATE TABLE worktrees(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    git_dir TEXT NOT NULL, git_dir_created_at TEXT NOT NULL,
    -- Its repository's common Git folder, which outlives the worktree.
    common_dir TEXT NOT NULL,
    branch TEXT, head TEXT,
    starter INTEGER REFERENCES sessions(id),
    -- The launch TJ's `worktree` tool made it for.
    made_for TEXT REFERENCES launches(launch_id),
    -- The last `HEAD` log entry read, by its time and commit.
    head_log_at TEXT, head_log_oid TEXT,
    seen_at TEXT NOT NULL,
    UNIQUE(git_dir, git_dir_created_at),
    CHECK((head_log_at IS NULL) = (head_log_oid IS NULL))
);
-- Commits a session made in a checkout: its own while it was alone there, shared otherwise.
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
-- Branches a session checked out or made in a checkout.
CREATE TABLE session_branches(
    session INTEGER NOT NULL REFERENCES sessions(id),
    checkout INTEGER NOT NULL REFERENCES worktrees(id),
    branch TEXT NOT NULL, first_seen_at TEXT NOT NULL,
    PRIMARY KEY(session, checkout, branch)
);
-- Changes seen in a checkout outside `.worktrees/`, by path and content hash, with the snapshot
-- that first saw each and the session running there alone since the one before, if any.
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
-- A session's pull requests: recorded through one of TJ's tools, or corroborated by a commit.
CREATE TABLE session_pulls(
    session INTEGER NOT NULL REFERENCES sessions(id),
    repository TEXT NOT NULL, number INTEGER NOT NULL CHECK(number > 0),
    link TEXT NOT NULL CHECK(link IN ('pull-request','watch-pull-request','corroborated')),
    oid TEXT, linked_at TEXT NOT NULL,
    PRIMARY KEY(session, repository, number),
    CHECK((oid IS NOT NULL) = (link = 'corroborated'))
);

-- The outbox of finished and reopened work: the session process takes `finished`, to end its
-- session, and the runtime takes both. Each records when it took one.
CREATE TABLE work_events(
    id INTEGER PRIMARY KEY,
    session INTEGER NOT NULL REFERENCES sessions(id),
    kind TEXT NOT NULL CHECK(kind IN ('finished','reopened')),
    recorded_at TEXT NOT NULL,
    session_received_at TEXT CHECK(session_received_at IS NULL OR kind = 'finished'),
    runtime_received_at TEXT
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

-- Errors TJ recorded, numbered by SQLite's row number. Nothing deletes one, and an upgrade keeps
-- them, so no number is reused. A report can come before its session's row, so it holds the session's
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
