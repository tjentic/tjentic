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
