-- Judgements: who does each piece of work an agent would start, and on which lane. The columns
-- from `place` on hold its answer, and are empty until it has one. What the answer starts takes the
-- judgement's own id, so the store takes it once. An item another session gave this one is noticed
-- first, and asked about once its agent reads what to judge it by.
CREATE TABLE judgements(
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    native_id TEXT NOT NULL,
    door TEXT NOT NULL, digest BLOB CHECK(digest IS NULL OR length(digest) = 32),
    work_kind TEXT NOT NULL,
    work TEXT NOT NULL,
    noticed_at TEXT, asked_at TEXT,
    place TEXT CHECK(place IN ('here','subagent','tab')),
    lane TEXT CHECK(lane IN ('L1','L2','L3','L4','L5','L6')),
    reason TEXT, tab_title TEXT,
    fork INTEGER NOT NULL DEFAULT 0 CHECK(fork IN (0,1)),
    -- What TJ did with it: for `here`, whether the conversation moves to this model and effort.
    moves INTEGER NOT NULL DEFAULT 0 CHECK(moves IN (0,1)),
    model TEXT, effort TEXT, answered_at TEXT,
    CHECK(noticed_at IS NOT NULL OR asked_at IS NOT NULL),
    CHECK(place IS NULL OR asked_at IS NOT NULL),
    CHECK((place IS NULL) = (answered_at IS NULL)),
    CHECK((place IS NULL) = (lane IS NULL)),
    CHECK((place IS NULL) = (reason IS NULL)),
    CHECK((place IS NULL) = (model IS NULL)),
    CHECK((place IS NULL) = (effort IS NULL)),
    CHECK((place IS 'tab') = (tab_title IS NOT NULL))
) STRICT;
CREATE INDEX judgements_asker ON judgements(host, native_id);

-- Restarts: a launch's client closed between two turns and its conversation opened again in the
-- same tab, as a new launch. A launch is due at most one. `model` and `effort` are a lane's, and one its judgement asked for has the judgement's id.
CREATE TABLE restarts(
    id TEXT PRIMARY KEY,
    launch TEXT NOT NULL,
    host TEXT NOT NULL,
    native_id TEXT NOT NULL,
    reason TEXT NOT NULL CHECK(reason IN ('lane','agent','person')),
    model TEXT, effort TEXT,
    asked_at TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'due' CHECK(state IN ('due','done','failed','replaced')),
    failure TEXT, ended_at TEXT,
    -- Whether the session's agent has been told of the failure.
    told INTEGER NOT NULL DEFAULT 0 CHECK(told IN (0,1)),
    CHECK((reason = 'lane') = (model IS NOT NULL)),
    CHECK((reason = 'lane') = (effort IS NOT NULL)),
    CHECK((state = 'due') = (ended_at IS NULL)),
    CHECK((state = 'failed') = (failure IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX restarts_due ON restarts(launch) WHERE state = 'due';

-- Subagents: a judgement's work, done without a screen for the tab whose agent asked. One takes its judgement's id, and the judgement holds its task, model and effort.
CREATE TABLE subagents(
    id TEXT PRIMARY KEY REFERENCES judgements(id),
    -- The `tj` process of the tab, which starts it and ends it.
    tab INTEGER NOT NULL, tab_started_at TEXT NOT NULL,
    -- The conversation it reports to.
    host TEXT NOT NULL,
    native_id TEXT NOT NULL,
    folder TEXT NOT NULL,
    asked_at TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'waiting' CHECK(state IN ('waiting','running','finished','failed','stopped')),
    -- What it said, and a JSON list of the calls it was refused.
    message TEXT, refused TEXT CHECK(refused IS NULL OR json_valid(refused)),
    failure TEXT, ended_at TEXT,
    -- Whether anyone read what came of it.
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)),
    CHECK((state = 'finished') = (message IS NOT NULL)),
    CHECK((state = 'finished') = (refused IS NOT NULL)),
    CHECK((state = 'failed') = (failure IS NOT NULL)),
    CHECK((state IN ('waiting','running')) = (ended_at IS NULL))
) STRICT;
CREATE INDEX subagents_waiting ON subagents(tab, tab_started_at) WHERE state = 'waiting';

-- Each conversation that called TJ from a tab, which is the `tj` process that runs its client. What
-- one began there goes on in the conversation the tab has open next, as after `/clear`, unless
-- another tab has had it since.
CREATE TABLE callers(
    tab INTEGER NOT NULL, tab_started_at TEXT NOT NULL,
    host TEXT NOT NULL, native_id TEXT NOT NULL,
    -- When it was last seen to come to the tab.
    came_at TEXT NOT NULL,
    PRIMARY KEY(tab, tab_started_at, host, native_id)
) STRICT;

-- The conversation, as `host:id`, that a launch opened a copy of, and that an offer's tab will.
ALTER TABLE launches ADD COLUMN copy_of TEXT;
ALTER TABLE recipient_launches ADD COLUMN copy_of TEXT;
