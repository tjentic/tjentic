# Requirements: an update of `tj` brings its store with it

| Fact | Value |
| --- | --- |
| Status | Built, as accepted by Tommy on 25 Dec 2026 |
| Level | Full ([blast radius](#6-blast-radius-and-level)) |
| Work item | [#641](https://github.com/tjentic/tjentic/issues/641) |
| Decided | Tommy, 25 Dec 2026: "surely the auto refresh should update the schemas. That's the whole point of a schema update. If it needs to do a quick migration update and then point to the new database, how is that a [...] issue? I think starting empty would be really silly." |
| Design | [Design](design.md) |

### In 30 seconds

- `tj` updates itself. When the new build's store has a different schema, that build updates the store too, keeps your records and carries on.
- Open sessions never hold it up, and nobody closes anything first.
- A session still running the old build keeps its conversation, and you're told which ones to restart.

---

## 1. The problem

- **23 Dec 2026:** [#611](https://github.com/tjentic/tjentic/pull/611) changed the store's schema. The updated `tj` then refused every store command, because open sessions, some 15 days old, held the store open for their whole lives.
- **24 Dec 2026:** `tj claude` didn't start at all. The terminal said only "no runtime answered within 5 seconds". The reason was in a log.
- Had every session been closed, the store would have started empty: item links, pull-request waits, handoffs and messages would have stayed only in a copy.

**Who it's for:** anyone who runs `tj` with sessions open while it updates, and the agents in those sessions.

---

## 2. Goals

1. An update that changes the schema updates the store by itself, whichever earlier schema the store has.
2. No open session delays it, and it ends none.
3. Your records are still there afterwards.
4. You're told which sessions are left on the old build. None waits in silence for news that can't reach it.
5. When `tj` can't start, the terminal says why.

---

## 3. Non-goals

- Moving a running session onto the new build without a restart, which [#614](https://github.com/tjentic/tjentic/pull/614) designs.
- How `tj` finds and installs its own update ([self-update](../self-update.md)).
- Merging two state folders, or undoing an update without losing what was recorded after it.

---

## 4. Constraints

- It works with the builds already running, which can't be changed.
- An old build never changes the new store.
- A failed update leaves the old store in use and whole.
- Linux, macOS and Windows. On Windows `tj` can't replace itself while any `tj` runs, so sessions are closed for the program's own update, as today.

---

## 5. Done when

1. With sessions of an older build open and holding the store, a `tj` with a new schema runs `tj review`, `tj claude` and every other store command, and nobody ends a process.
2. Afterwards every session, item link, wait, handoff, message, report and held plugin copy is in the new store. Requests to create a tracker item made before #611 lack fields it requires, so they stay in the old store, which is kept.
3. The same holds for a store that missed one or more schema changes.
4. A session of an older build keeps its conversation. Its writes to the store are refused, an agent waiting for news is woken, and the command that updated the store names the session as one to restart, and you can list them again later.
5. An update stopped at any point leaves one store in use, with every record, and the next `tj` finishes it. Pull requests are still watched afterwards, whichever command did the update.
6. When the background runtime can't start, the terminal shows the runtime's own error.

---

## 6. Blast radius and level

Full. It changes how the store that every `tj` command and running session depends on is replaced (B2, B3), and `git revert` doesn't undo an updated store (B1). It replaces the reset that the [Rust-only design](../rust-only/design.md#28-the-store) accepted.

---

## 7. Open questions

None.
