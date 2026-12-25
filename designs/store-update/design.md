# Design: an update of `tj` brings its store with it

| Fact | Value |
| --- | --- |
| Status | Built, as accepted by Tommy on 25 Dec 2026 |
| Requirements | [Requirements](requirements.md) |
| Work item | [#641](https://github.com/tjentic/tjentic/issues/641) |
| Replaces | The store's lock and reset in the [Rust-only design](../rust-only/design.md#28-the-store) |

### In 30 seconds

- Each schema has a store file of its own. The first `tj` with a new schema copies the old store, runs the missing migrations on the copy, and uses that.
- The old store is then **sealed**: nothing can write to it. A session still listening to it is woken, and `tj` names each session to restart.
- No process holds a lock while it merely has the store open, so an open session delays nothing.

---

## 1. How the store moves

```mermaid
sequenceDiagram
    participant S as Open session, old build
    participant O as Old store
    participant T as First tj of the new build
    participant N as New store
    S->>O: listens for news
    T->>O: takes the write lock
    T->>N: copies every record to a draft
    T->>N: runs the missing migrations, checks and saves the draft
    T->>O: seals it, and lets go
    T->>N: gives the draft its final name
    T->>T: starts the new background runtime, names the sessions to restart
    T->>N: carries on with the command
    S->>O: listens again
    O-->>S: fails: tj was updated
```

**Inside:** the store's files, opening them, and the runtime's start. **Outside:** the plugin copies, the clients, and how `tj` installs itself. It talks to SQLite and to `tj` processes of older builds.

**Files**

```text
src/sqlite.rs                     Store::open: opens this build's file, else asks `upgrade` for it. The lock for life, Lease and the reset go
src/sqlite/upgrade.rs             new: finds the older store, copies, migrates, seals and renames
src/sqlite/upgrade/20261205.sql   new: turns the 5 Dec schema into the 20 Dec one
src/sqlite/baseline.rs            the embedded migrations and their newest version
migrations/                       only ever added to; CI fails a change to a merged migration, or a new one dated before the last on `main`
src/ipc/link.rs                   the runtime's own error in place of the bare timeout
src/cli/runtime.rs                puts its process ID on the line it fails with
src/ipc/runtime.rs                Runtime::store(), the one way to open the store: update it, then retire the old runtime
src/cli.rs, src/cli/*.rs          open it that way
src/update/outdated.rs            new: the open sessions to restart, and how each is reopened
src/cli/sessions.rs               new `tj sessions outdated`: the open sessions to restart, in every project
src/update.rs                     its copy before each update stays, and takes the name of the store file it copies
docs/, AGENTS.md                  what they say about resets
```

**Types**

```rust
// sqlite/upgrade.rs
/// The store files in one state folder.
pub(super) struct Stores<'a> { state: &'a Path }

/// What a build finds before it has a store of its own.
enum Found {
    Nothing,
    Older(StoreFile),
    /// Sealed for `successor`, whose finished draft from it still has its draft name.
    Unfinished { sealed: Kept, successor: StoreFile },
    /// Sealed, and its successor is gone.
    Orphaned { backup: Option<PathBuf> },
}

/// This build's store, whether this call made it from an older one, and the other unsealed stores.
pub(super) struct Current { path: PathBuf, updated: bool, left: Vec<PathBuf> }

impl Stores<'_> {
    /// This build's store, updated from the newest one that isn't sealed if it isn't there yet.
    pub(super) fn current(&self) -> Result<Current, OpenError>;
}

// sqlite.rs: InUse, Backup and BackupFile go
pub enum OpenError {
    RelativePath,
    Directory(io::Error),
    Storage(StorageError),
    Newer(Version),
    /// From before the first schema this build updates.
    TooOld { from: Recorded, store: PathBuf },
    Lock(io::Error),
    /// Another `tj` was still updating the store after a minute.
    Updating,
    /// Another `tj` was still creating a tracker item after a minute.
    Creating,
    /// The old store stays in use.
    Upgrade { from: Recorded, source: UpgradeError },
    /// The store that replaced this one is gone; names the backup to restore, if it's still there.
    Orphaned { backup: Option<PathBuf> },
}

// ipc/link.rs
pub enum ConnectError {
    Start { program: PathBuf, source: io::Error },
    /// The runtime this started failed; `reason` is its line in the log, found by its process ID.
    Failed { reason: String },
    /// The runtime that answers uses another store than this build's, and can't be ended.
    Outdated { process: u32, source: EndRuntimeError },
    Timeout,
    Protocol { ours: u32, theirs: u32 },
}
```

**Stored data**

```text
store-20261220000000-3f9a1c02.sqlite3         this build's store: its newest migration, and a digest of the whole list
store-20261220000000-3f9a1c02.sqlite3.store.sqlite3.draft   a copy of store.sqlite3 being migrated
store.sqlite3.20261205000000.<time>.bak       the old store as it was before the seal; it ends in .partial until the seal commits
store.update.lock                             held only while a tj updates the store
store.sqlite3                                 the store of every build before this one, sealed and kept
```

```sql
-- The seal, in one transaction on the old store.
CREATE TRIGGER seal_items_insert BEFORE INSERT ON items BEGIN
  SELECT RAISE(ABORT, 'tj was updated: restart this session with tj recover, or update this tj if it is older'); END;  -- each table; insert, update, delete
ALTER TABLE pr_waits RENAME TO sealed_pr_waits;       -- what a listening session reads every second
CREATE VIEW pr_waits AS SELECT * FROM "tj was updated: restart this session with tj recover, or update this tj if it is older";
INSERT INTO __diesel_schema_migrations(version, run_on)  -- sorts after every date, so older builds refuse the file
  VALUES ('moved to store-20261220000000-3f9a1c02.sqlite3 (restart this session)',
          strftime('%Y-%m-%d %H:%M:%f', 'now'));         -- to the millisecond, so a launch in the same second is told apart
```

**Decisions**

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| The store is updated and its records kept, never reset | Decided by Tommy, 25 Dec 2026 | An empty store loses links, waits and handoffs | Your data |
| From now on a schema change is a migration added to the last, never a rewritten baseline | Accepted | It's what lets any older store catch up | It ends the "in development" reset the Rust-only design accepted |
| One file for each schema | Accepted | An open old session can't see tables it wasn't built for | A new file in the state folder; the old one is kept |
| The old store is sealed, and says so | Accepted | A write to it would be lost, and a session listening to it would wait for ever | An old session keeps its conversation, and `tj` commands in its shell work. Its built-in `tj` tools stop until you restart it |
| Tracker-item requests from before #611 stay in the old store | Accepted | They lack the type, priority and other fields now required, and TJ would have to invent them | A request left unfinished before 23 Dec is made again. Items already created are unaffected |

---

## 2. Worked example

Three sessions are open on the 5 Dec schema when `tj review` updates `tj`.

1. **The new `tj` finds no store of its own.** It takes `store.update.lock` and finds `store.sqlite3`.
2. **It copies and migrates.** The sessions can read meanwhile. A write waits, for up to 10 seconds.
3. **It seals the old store, renames the draft and starts the new runtime.** Your terminal shows:

   ```text
   tj: the store was updated. 3 open sessions run the previous tj; restart each when it suits you:
     tj recover 7c1e9a52-...   #611 Work item fields
     a new Codex session in ~/code/shop: close it, then tj recover finds it
   ```

4. **It reviews.** `tj sessions outdated` lists the three again until they are restarted.
5. **Each agent that was listening is woken.** Claude tells it that its listener failed, and the listener's output holds the reason. Started again, it listens to the new store.
6. **You restart each session when it suits you.** Its links, waits and messages are in the new store.

---

## 3. The rules

| Step | Rule | Why |
| --- | --- | --- |
| Open | A build opens only the file named for its own list of migrations | It never meets another schema |
| Order | Every command opens the store, then reaches the runtime if one runs. The command that updated the store always starts the new one. So does one that finds waits and no runtime, which a `tj` stopped in between leaves. A runtime names the store it uses. Any command that reaches one on another store than its own ends that runtime and starts its own, unless a later build has replaced the command's own store; a command that needs nothing of the runtime has it poll nothing | The update never runs inside the 5 seconds a session waits for the runtime, and the old runtime never outlives it, so waits are still polled |
| Turns | One `tj` updates at a time, under `store.update.lock`; others wait up to a minute, then look again. It also holds the old `store.sqlite3.lock` shared, as open sessions do, then `store.sqlite3.items.lock`, which a `tj` creating a tracker item holds until it has recorded it, for up to a minute each | Two that start together make one store, an old build can't reset the store meanwhile, and no item is created and then forgotten. A `tj` creating an item has its store open already, so it never waits for the update in turn |
| Copy | `BEGIN IMMEDIATE` holds the old store while a second connection runs `VACUUM INTO` twice, for the draft and the backup. The backup gets its name only once the seal commits | No write falls between the copies and the seal, and a failed update leaves no backup behind |
| Migrate | A 5 Dec store first gets `20261205.sql`; then Diesel runs each migration the draft lacks, in order. Foreign keys are off meanwhile and checked after. A message or review event that was being given to a session gets 5 seconds to be recorded; then the draft keeps it as uncertain | A store that missed several changes takes each in turn. What claimed the message can't record it in the new store, and an outcome TJ can't confirm is [never resent blindly](../rust-only/design.md#26-notices): `tj item status` shows it for an item with a handoff or a registered wait |
| Save | Before the seal commits, the draft must have exactly a fresh store's tables, columns, indexes and triggers, whatever their line endings, pass SQLite's checks, and be synced | A sealed store always has a complete successor, and a migration that drops something by accident is caught first |
| Finish | The draft is renamed after the seal. If `tj` stops in between, the next one reads the successor's name from the seal and renames the draft made from that store. A draft names the store it was copied from, so one cut short is never taken for it | At every point exactly one store takes writes |
| Refuse | A build updates only from the 5 Dec store, or one whose every migration it has itself. It refuses any other, naming the migration it lacks, or for one from before 5 Dec, the file to move aside. It refuses its own once sealed. Of several that aren't sealed it updates the newest, and names the others in the terminal, which keep their records. A sealed store whose successor is gone is refused, naming the backup | Records never split between two stores |
| Keep | `tj` deletes no sealed store and no backup | They are your records, and there is one pair for each schema change |
| Tell | A session needs a restart when its launch was recorded before the time on the older store's seal and its process still runs. When the runtime does the update, the list waits for `tj sessions outdated`. From this build on, `tj watch` prints the message as an event when it meets the seal | Claude shows an agent a listener's output only from its events, not its errors |

Held plugin copies need no lock: their rows move with the rest, so the new runtime still sees which process uses each folder.

---

## 4. Options

<details>
<summary>How do the records reach the new schema?</summary>

| Option | Missed changes | Decision |
| --- | --- | --- |
| Copy the store, run ordinary migrations on the copy | Each runs in turn | Chosen |
| Build an empty store and copy table by table, with a script for what changed ([#614](https://github.com/tjentic/tjentic/pull/614)) | Each script knows only one earlier schema | Rejected: #611's own change fails without a script, and the copier is ours to maintain |
| Migrate the file in place | Each runs in turn | Rejected: open sessions would meet tables they weren't built for |

</details>

<details>
<summary>How does an open session learn of the update?</summary>

| Option | An old `tj watch` | Decision |
| --- | --- | --- |
| Triggers that refuse writes ([#614](https://github.com/tjentic/tjentic/pull/614)) | Keeps listening, in silence | Not enough alone |
| Triggers, and a view in place of the table it reads | Ends, which wakes the agent | Chosen, with the list in your terminal, since the agent sees only that it failed |
| A message row in the old store | The 5 Dec build's `tj watch` doesn't read messages | Rejected |

</details>

---

## 5. What could go wrong

| Risk | What happens |
| --- | --- |
| A migration fails | The old store is never sealed and stays in use. The new `tj` says which schema it couldn't update and why; older sessions carry on |
| `tj` is stopped before the seal | The old store is unchanged. The next `tj` replaces the draft |
| `tj` is stopped after the seal | The next `tj` renames the finished draft |
| An old session holds a write for over 10 seconds | The update fails, saying the store is locked, and the next `tj` tries again |
| A leftover old `tj` opens the sealed store | It refuses it as newer. Without the version row it would reset it |
| An old session ends after the update | It can't record that, and prints two store errors. It then shows as `[interrupted]` in `tj recover`, which reopens it as usual |
| An old Codex session was opened by a handoff | It can't take the item when it exits, so the handoff stays on offer and `tj item status` shows it. `tj` never offers it again by itself |
| A session has no `tj watch` running | Your terminal and `tj sessions outdated` name it, and its next `tj` tool call says so |
| Another install's runtime still runs, whether or not its store was sealed | The next command that reaches it ends that runtime, and no session, then starts its own. A command whose own store was since replaced ends none. A build before this one can't tell that its store was sealed, so it would stay and refuse every plugin. From this build on, a runtime leaves by itself once it reads its sealed store |
| The runtime fails to start | The terminal shows that runtime's own line. One that loses its turn to another exits cleanly and isn't a failure |
| A development build opens your real store | It updates and seals it, so scratch folders stay the rule |
| On Windows, sessions still hold the pipe of a runtime that has gone | Windows makes no new pipe of that name until they end, so the new runtime listens under a name of its own and records it in `store-runtime.pipe` |
| The disk is full | The draft can't be written, and the old store stays in use |

---

## 6. Tests

All use real SQLite files and processes. **Old build** means a store made from the checked-in 5 Dec schema, held open and locked as that build does.

| Case | Done when |
| --- | --- |
| With an old build's store open and its lock held, `tj review`, `tj sessions items` and `tj claude` with a stand-in client run at once | 1 |
| A 5 Dec store with a row in every table keeps every row and its counters, apart from item requests; a held plugin copy survives the new runtime's sweep | 2 |
| A 5 Dec store and a 20 Dec store each reach the newest schema, which equals a fresh store's | 3 |
| A connection opened before the seal is refused each insert, update and delete | 4 |
| A listening `tj watch` on the sealed store ends; one of this build prints the message as an event first | 4 |
| The command that updates, and `tj sessions outdated`, name each open older session, a new Codex one included, and neither names it once restarted | 4 |
| After an update by `tj sessions items`, the old runtime is gone and a waiting pull request is polled. The old runtime is this build's own program, copied, started on the older store, then replaced at its path | 5 |
| Reopening a sealed store as an older build does refuses it, and leaves its rows, also when that build was about to reset it | 4 |
| Files left as a `tj` stopped before the seal, and between the seal and the rename, would leave them: the next one ends with one store and every row | 5 |
| Two `tj`s starting together make one store. One whose list lacks a migration the store has refuses it | 5 |
| A migration that fails, and one that loses a column a fresh store has, each leave the old store taking writes and no backup | 5 |
| A runtime that can't start shows its own error in the terminal | 6 |
| Another install's runtime on the older store, with a session connected: `tj claude` works and a wait is polled, that runtime has gone and the session's process still runs | 1, 5 |
| A write that succeeds while the store is updated is in the new store | 2 |
| A message and a review event claimed as the store is copied are uncertain in the new one; one recorded as given meanwhile isn't | 2 |
| An update waits for a `tj` that is creating a tracker item | 2 |
| A store built with CRLF migrations is updated by a build with LF ones | 1 |
| Another unsealed store is named in the terminal and keeps its records | 2 |
| Another install's runtime, with no store sealed, is ended; this build's own stays, though the clock was set back | 5 |
| Waits with no runtime running get one from the next command that opens the store | 5 |
| On Windows, a new runtime answers while a session holds the pipe of the one before | 1 |

By hand before merging, in scratch folders: a real `tj claude` of the 5 Dec build keeps its conversation through an update.

---

## 7. Running it

- **Rolling out:** nothing to do. The first new `tj` updates the store.
- **Rolling back:** close `tj`, install the earlier build, move the newer `store-...` file aside, and put the `.bak` in place of the store it was taken from. The backup is the store as it was at the update; what was recorded since is lost. The build must be one of the backup's own schema: `tj` from 5 to 23 Dec for a 5 Dec store, since later ones before this reset it.

---

## 8. Delivery

One pull request, which closes #641: the store, then the order of opening, then the runtime's error, then the docs that describe the reset. It is based on [#722](https://github.com/tjentic/tjentic/pull/722), whose folders it uses, and merges after it. It merges before the pull requests that add tables: [#713](https://github.com/tjentic/tjentic/pull/713)'s three, and the [anywhere design](../anywhere/design.md)'s. Both planned to start the store empty, and add a migration instead. [#535](https://github.com/tjentic/tjentic/pull/535)'s migrations are dated before 20 Dec, so it renames them to later dates. #614 drops its store part.

---

## 9. Rust checklist

<details>
<summary>Answers</summary>

- **Crates, visibility, wiring:** one package; `upgrade` is private to `sqlite`; `main` is unchanged.
- **Modules, names, errors:** as in the key code. `UpgradeError` has a variant for each step: copy, migrate, check, seal and rename. `StorageError` gains `Replaced`, for a store that is sealed.
- **Values, entities, aggregates, state, events:** none new. `Version` and `Recorded` stay as they are.
- **Behaviour:** every step is a method on `Stores`.
- **Ports:** none; tests use real files.
- **Storage:** Diesel. The update owns one transaction on the old store. `Lease` goes.
- **Panics:** none.
- **Dependencies:** none added; Diesel's migrations and SQLite's `VACUUM INTO` are already used.
- **Tests, toolchain:** `tests/it/store.rs` and `tests/it/runtime.rs`; the toolchain is unchanged and nothing needs `unsafe`.

</details>

---

## 10. Open questions

None.

Tried on 25 Dec 2026 on macOS, in scratch folders with SQLite 3.51.0: the copy under a held write lock, the 5 Dec to 20 Dec conversion, and the whole seal against the `tj` built just before #611, whose listening `tj watch` ended with the message, and a Claude Code monitor that ended the same way, which showed the agent only a failure. The built `tj` then updated the store of that older build in place while its `tj watch` listened: the watch ended with the message, the older build refused its old store, every record moved, and the new runtime replaced the old one. Not verified: a real Claude or Codex session through an update, Windows and Linux. Code read on `main` at `33a7f20e`.
