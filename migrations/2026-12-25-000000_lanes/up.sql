-- Judgements: who does each piece of work an agent would start, and on which lane. The columns
-- from `place` on hold its answer, and are empty until it has one. What the answer starts takes the
-- judgement's own id, so the store takes it once.
CREATE TABLE judgements(
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    native_id TEXT NOT NULL,
    door TEXT NOT NULL, digest BLOB CHECK(digest IS NULL OR length(digest) = 32),
    work_kind TEXT NOT NULL CHECK(work_kind IN ('task')),
    work TEXT NOT NULL,
    asked_at TEXT NOT NULL,
    place TEXT CHECK(place IN ('here','subagent','tab')),
    lane TEXT CHECK(lane IN ('L1','L2','L3','L4','L5','L6')),
    reason TEXT, tab_title TEXT,
    fork INTEGER NOT NULL DEFAULT 0 CHECK(fork IN (0,1)),
    -- What TJ did with it: for `here`, whether the conversation moves to this model and effort.
    moves INTEGER NOT NULL DEFAULT 0 CHECK(moves IN (0,1)),
    model TEXT, effort TEXT, answered_at TEXT,
    CHECK((place IS NULL) = (answered_at IS NULL)),
    CHECK((place IS NULL) = (lane IS NULL)),
    CHECK((place IS NULL) = (reason IS NULL)),
    CHECK((place IS NULL) = (model IS NULL)),
    CHECK((place IS NULL) = (effort IS NULL)),
    CHECK((place IS 'tab') = (tab_title IS NOT NULL))
) STRICT;
CREATE INDEX judgements_asker ON judgements(host, native_id);

-- Restarts: a conversation's client opened again between two turns. A conversation is due at most
-- one. `model` and `effort` are a lane's, and one its judgement asked for has the judgement's id.
CREATE TABLE restarts(
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL CHECK(host IN ('claude','codex')),
    native_id TEXT NOT NULL,
    reason TEXT NOT NULL CHECK(reason IN ('lane','agent','person')),
    model TEXT, effort TEXT,
    asked_at TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'due' CHECK(state IN ('due','done','failed','dropped')),
    failure TEXT, ended_at TEXT,
    -- Whether the session's agent has been told of the failure.
    told INTEGER NOT NULL DEFAULT 0 CHECK(told IN (0,1)),
    CHECK((reason = 'lane') = (model IS NOT NULL)),
    CHECK((reason = 'lane') = (effort IS NOT NULL)),
    CHECK((state = 'due') = (ended_at IS NULL)),
    CHECK((state = 'failed') = (failure IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX restarts_due ON restarts(host, native_id) WHERE state = 'due';
