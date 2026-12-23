-- The store's baseline, while its schema is in development. A database from an older baseline is
-- copied beside itself and rebuilt, never upgraded, so a change here renames this folder to a
-- later version. Every table is STRICT: a column holds only its declared type.

-- Tracker items TJ knows, by provider, scope and the tracker's own id.
CREATE TABLE tracker_references(
    id INTEGER PRIMARY KEY,
    provider TEXT NOT NULL, scope TEXT NOT NULL, native_id TEXT NOT NULL,
    UNIQUE(provider, scope, native_id)
) STRICT;

-- Sessions: native conversations, TJ launches, their tracker links, takeovers and worktree claims.
CREATE TABLE sessions(
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    native_id TEXT NOT NULL,
    cwd TEXT NOT NULL, worktree TEXT, terminal_kind TEXT, terminal_id TEXT,
    wrapper_pid INTEGER, wrapper_started_at TEXT,
    title TEXT, parent TEXT, launch_id TEXT,
    started_at TEXT NOT NULL,
    closing_requested_at TEXT, ended_at TEXT, end_reason TEXT,
    UNIQUE(host, native_id),
    CHECK((wrapper_pid IS NULL) = (wrapper_started_at IS NULL)),
    CHECK((ended_at IS NULL) = (end_reason IS NULL)),
    CHECK(closing_requested_at IS NULL OR ended_at IS NULL)
) STRICT;
CREATE INDEX sessions_launch ON sessions(launch_id);
CREATE TABLE session_links(
    session INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    reference INTEGER NOT NULL REFERENCES tracker_references(id),
    role TEXT NOT NULL, linked_at TEXT NOT NULL,
    PRIMARY KEY(session, reference)
) STRICT;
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
    CHECK((ended_at IS NULL) = (end_reason IS NULL)),
    CHECK(closing_requested_at IS NULL OR ended_at IS NULL)
) STRICT;
CREATE INDEX launches_reference ON launches(reference);
-- Ownership survives registration and ending; only the owner releases it.
CREATE TABLE worktree_claims(
    path TEXT PRIMARY KEY,
    session INTEGER NOT NULL REFERENCES sessions(id),
    launch_id TEXT REFERENCES launches(launch_id),
    claimed_at TEXT NOT NULL
) STRICT;
CREATE INDEX worktree_claims_owner ON worktree_claims(session, launch_id);
-- One row for each guarded takeover of a session from one launch to the next.
CREATE TABLE session_resumes(
    session INTEGER NOT NULL REFERENCES sessions(id),
    source TEXT NOT NULL REFERENCES launches(launch_id),
    destination TEXT NOT NULL REFERENCES launches(launch_id),
    PRIMARY KEY(session, source, destination)
) STRICT;

-- Items: the work a session owns, by its name in one worktree, and the tab title it was given.
-- An item is open until its pull request's wait closes it.
CREATE TABLE items(
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    thread TEXT NOT NULL,
    worktree TEXT NOT NULL, git_dir TEXT NOT NULL,
    title TEXT,
    state TEXT NOT NULL DEFAULT 'open' CHECK(state IN ('open','closed')),
    UNIQUE(worktree, name)
) STRICT;
-- The filesystem identity of an item's worktree when it was first bound.
CREATE TABLE worktree_ids(
    item TEXT PRIMARY KEY REFERENCES items(id),
    device TEXT NOT NULL, inode TEXT NOT NULL
) STRICT;

-- Before contacting a tracker, persist the caller's request UUID or the default UUID
-- derived from the destination and content. A retry reuses that identity.
CREATE TABLE item_requests(
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL, scope TEXT NOT NULL, destination TEXT NOT NULL,
    -- The work item: every field TJ requires, as TJ names them.
    title TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('Bug','Task','Feature')),
    priority TEXT NOT NULL CHECK(priority IN ('P1','P2','P3')),
    -- JSON arrays of part names: at least one affected, and any needed.
    affects TEXT NOT NULL, broken INTEGER NOT NULL CHECK(broken IN (0,1)), needs TEXT NOT NULL,
    problem TEXT NOT NULL,
    -- A JSON array of lines, at least one.
    done_when TEXT NOT NULL,
    design TEXT, details TEXT,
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
) STRICT;

-- Messages to a session, in the order they were first sent. The sender names each one before
-- sending, so sending it again stores nothing new. A message holds its session's handle, not a
-- reference to `sessions`, so storing one never waits for the session's row. Sending and
-- receipts find a row by its UUIDs' text, so both must be spelled as `tj` writes them: 36
-- lowercase characters, which only the hyphenated form has.
CREATE TABLE messages(
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK(length(id) = 36 AND id = lower(id)),
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    native_id TEXT NOT NULL CHECK(length(native_id) = 36 AND native_id = lower(native_id)),
    body TEXT NOT NULL
) STRICT;
CREATE INDEX messages_recipient ON messages(host, native_id);
-- What became of a message. A delivery records its claim before it contacts the client, so a
-- message with any receipt is never sent again on its own. An outcome TJ can't confirm stays
-- uncertain; a delivered one keeps the client's reply when it gives one.
CREATE TABLE receipts(
    message TEXT NOT NULL PRIMARY KEY REFERENCES messages(id),
    state TEXT NOT NULL CHECK(state IN ('claimed','uncertain','delivered')),
    reply TEXT,
    CHECK(state = 'delivered' OR reply IS NULL)
) STRICT;

-- Handoff: an item offered to a recipient, the offer's tab, the recipient's launch and the lane
-- TJ chose for it. A transfer's next action is a message to the recipient.
CREATE TABLE transfers(
    id TEXT PRIMARY KEY,
    item TEXT NOT NULL REFERENCES items(id),
    sender TEXT NOT NULL, requested_thread TEXT, receiver TEXT,
    next_action TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'offered' CHECK(state IN ('offered','accepted','cancelled')),
    detail TEXT,
    action_message TEXT REFERENCES messages(id), action_error TEXT,
    CHECK(state <> 'accepted' OR receiver IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX one_offer ON transfers(item) WHERE state = 'offered';
-- A transfer offered in a new tab, and whether the handoff created its item for a new task.
CREATE TABLE offers(
    transfer TEXT PRIMARY KEY REFERENCES transfers(id),
    new_item INTEGER NOT NULL CHECK(new_item IN (0,1))
) STRICT;
CREATE TABLE recipient_launches(
    transfer TEXT PRIMARY KEY REFERENCES transfers(id),
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    prompt TEXT NOT NULL, directory TEXT NOT NULL, history TEXT NOT NULL
) STRICT;
CREATE TABLE lane_decisions(
    id TEXT PRIMARY KEY,
    lane TEXT NOT NULL CHECK(lane IN ('L1','L2','L3','L4','L5','L6')),
    model TEXT NOT NULL, effort TEXT NOT NULL, reason TEXT NOT NULL,
    input_hash TEXT NOT NULL, thread TEXT
) STRICT;

-- Linked pull request waits and their decision receipts.
CREATE TABLE pr_waits(
    item TEXT PRIMARY KEY REFERENCES items(id),
    issue TEXT NOT NULL, pr TEXT NOT NULL, revision TEXT NOT NULL,
    host TEXT NOT NULL CHECK(host IN ('codex','claude')), profile TEXT NOT NULL,
    thread TEXT NOT NULL, generation INTEGER NOT NULL DEFAULT 1,
    condition TEXT NOT NULL DEFAULT 'merged',
    state TEXT NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','rebind','decided')),
    last_error TEXT
) STRICT;
CREATE TABLE pr_decisions(
    id INTEGER PRIMARY KEY, item TEXT NOT NULL REFERENCES pr_waits(item),
    pr TEXT NOT NULL, revision TEXT NOT NULL, merge_oid TEXT,
    host TEXT NOT NULL, profile TEXT NOT NULL, thread TEXT NOT NULL,
    generation INTEGER NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('closeout','review')),
    reason TEXT NOT NULL, delivery TEXT NOT NULL, dispatch_token TEXT,
    UNIQUE(item, pr, revision, generation, kind)
) STRICT;
CREATE UNIQUE INDEX pr_closeout_once ON pr_decisions(item, pr, revision) WHERE kind = 'closeout';
-- An owner change moves the item's undecided waits to the new owner, who must bind again.
CREATE TRIGGER pr_owner_changed AFTER UPDATE OF thread, host ON items
WHEN NEW.thread != OLD.thread OR NEW.host != OLD.host
BEGIN
    UPDATE pr_waits SET generation = generation + 1, state = 'rebind'
        WHERE item = NEW.id AND state != 'decided';
END;

-- Errors and events TJ recorded, numbered by SQLite's row number. Nothing deletes one, so no
-- number is reused until a reset rebuilds the store, which starts again at 1 and keeps the old
-- reports in its copy. A report can come before its session's row, so it holds the session's
-- handle, not a reference to `sessions`.
CREATE TABLE reports(
    id INTEGER PRIMARY KEY,
    recorded_at TEXT NOT NULL,
    host TEXT CHECK(host IN ('claude','codex')), native_id TEXT,
    tj_version TEXT NOT NULL, client_version TEXT,
    command TEXT NOT NULL, output TEXT NOT NULL,
    CHECK((host IS NULL) = (native_id IS NULL))
) STRICT;

-- Each folder you answered Codex's trust question for, in each Codex profile.
CREATE TABLE trusted_folders(
    profile TEXT NOT NULL, path TEXT NOT NULL,
    trusted INTEGER NOT NULL CHECK(trusted IN (0,1)),
    answered_at TEXT NOT NULL,
    PRIMARY KEY(profile, path)
) STRICT;

-- Each process group a session process started and hasn't yet ended, under that process, so the
-- runtime ends a group whose session process was killed. Both are named by a process ID and when
-- that process started, so a reused ID is never taken for either. `session` is the Unix session
-- the group is in, which every member shares, so a group whose leader has gone is signalled only
-- while a member is still in it; Windows has none.
CREATE TABLE process_groups(
    leader INTEGER NOT NULL, leader_started_at TEXT NOT NULL,
    owner INTEGER NOT NULL, owner_started_at TEXT NOT NULL,
    session INTEGER,
    PRIMARY KEY(leader, leader_started_at)
) STRICT;

-- Plugins at their pins. The marketplace's default-branch commit TJ last read, its ETag and its
-- manifest, used when GitHub can't be reached.
CREATE TABLE marketplace(
    id INTEGER PRIMARY KEY CHECK(id = 1),
    revision TEXT NOT NULL, etag TEXT, manifest TEXT NOT NULL,
    read_at TEXT NOT NULL
) STRICT;
-- Each plugin copy the runtime wrote: in TJ's own folder when `codex_home` is NULL, else in that
-- Codex profile's plugin cache. Its number, which AUTOINCREMENT never reuses, is its generation.
-- `repository` (`owner/name`) and `subfolder` name where its files came from, so a source the
-- marketplace corrects at the same commit is fetched again.
CREATE TABLE copies(
    generation INTEGER PRIMARY KEY AUTOINCREMENT,
    plugin TEXT NOT NULL, revision TEXT NOT NULL,
    repository TEXT NOT NULL, subfolder TEXT,
    codex_home TEXT, folder TEXT NOT NULL UNIQUE,
    written_at TEXT NOT NULL
) STRICT;
CREATE INDEX copies_revision ON copies(plugin, revision);
-- What each copy holds: every file, its SHA-256 and whether it is executable.
CREATE TABLE copy_files(
    copy INTEGER NOT NULL REFERENCES copies(generation) ON DELETE CASCADE,
    path TEXT NOT NULL, digest BLOB NOT NULL,
    executable INTEGER NOT NULL CHECK(executable IN (0,1)),
    PRIMARY KEY(copy, path)
) STRICT;
-- Each copy a running process uses, by its process ID and start time, so a reused ID holds
-- nothing.
CREATE TABLE loaded(
    copy INTEGER NOT NULL REFERENCES copies(generation),
    process INTEGER NOT NULL, started INTEGER NOT NULL,
    held_at TEXT NOT NULL,
    PRIMARY KEY(copy, process, started)
) STRICT;
