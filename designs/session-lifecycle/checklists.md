# Session lifecycle: design checklists

| Fact | Value |
| --- | --- |
| Part of | The [session lifecycle design](design.md), whose status, decisions and change log cover this page |
| Checklists | `rust:design-checklist` and `diesel`, at the pins in the main page's facts table. TJ is Rust only from [#330](https://github.com/tjentic/tjentic/issues/330), so every part is Rust. |

### In 30 seconds

- Each part adds at most one domain module: `domain::session::work` in 2i and `domain::cleanup` in 2j. Two crates are added, on Linux only, from 2i: `procfs` 0.18 and `zbus` 6.6.
- The tables are added to Rust's own `store.sqlite3`, which [#330](https://github.com/tjentic/tjentic/issues/330)'s switch starts fresh, never opening, moving or changing Python's database ([R13](../rust-only/design.md#3-decisions)).

  Whether each part's schema change, 2i's included, is a forward migration in place that keeps every row depends on whether `store.sqlite3` migrates forward only from 2i, an [open question](design.md#8-open-questions).
- Each part is built after #330's switch, on the Rust-only `tj`: #330's stages ([§6 of #330's design](../rust-only/design.md#6-delivery)) don't include them.

---

## 1. Rust

**Structure**

| Decision | Answer |
| --- | --- |
| Crates | One package, `tj`, as now |
| Modules | By part, in the list under this table |
| Visibility | As in the [core design](../core.md#22-modules-of-tj): `pub` only for what `main.rs`, `cli` and `tests/it` use, and the types that API exposes |
| Wiring | `main` reads the clock, `KITTY_LISTEN_ON` and `KITTY_WINDOW_ID`, `TMUX` from 2k, which the bulk `tj recover` forms need, and `TMUX_PANE` from 3b; `KITTY_WINDOW_ID` is trusted only when `kitten @ ls` shows its window's process as an ancestor of the asking process, and otherwise tmux's check decides when `TMUX` is set; it builds the Git, process, GitHub, Azure and Kitty adapters, and from 3b the tmux one, and passes them in |
| Names | Listed under this table |

**Names.**

- `session::Ending`, `session::Tab`, `session::Closer`, `session::Stop`, `session::Recovery`.
- `work::State`, `work::Outcome`, `work::Declarer`, `work::Event`, `work::Worktree`, `work::Visit`, `work::HeadMove`, `work::Commit`, `work::Pull`, `work::Link`, `work::Left`, in a submodule because step 3 gives `session::Event` to what a client did.
- `cleanup::Removal`, `cleanup::Checkout`, `cleanup::Verdict`, `cleanup::Evidence`, `cleanup::Reason`, `cleanup::State`.
- `item::ports::Completion`.
- `terminal::Kitty`, `terminal::Window`.
- No category words.

**Modules, by part.** No `shared` or `common` module, and each part adds at most one domain module.

- **Every part:** every command TJ runs in a tab it opened takes a hidden `--pause-on-error` option: `tj recover <session id>` from 2k, and the handoff recipient's launch from 3b.
- **2i, launch endings:** the launcher of #330's `tj claude` and `tj codex` records its launch's ending. It remembers which signal arrived, reads the client's exit status, and checks its terminal for a hangup, by `tcgetattr` on every POSIX system and by polling on Linux.

  It finds its terminal once, when it opens: the parent of its session leader, with that process's name and start time, through the `Processes` port.

  After a hangup it waits up to 3 seconds for the terminal and asks logind and systemd over D-Bus, through `zbus` with a one-second timeout each, only on Linux: logind's `PreparingForShutdown` and the login session's `State`, and systemd's `SystemState`.

  A terminal that can't be read counts as gone, and when it can't tell whether the system is stopping it assumes so, so an ending not proven a close is recorded `hangup`: at worst a tab reopens. It writes the client's spawn time; the launch's confirmation is 2k's.
- **2i, work:** `domain::session::work`, new, owns a session's work: whether it is finished and how, which pull requests are its own, each worktree's starter and the commits that are a session's own, with its use cases in `work/service.rs`: watching, finishing, `tj finish`.

  `domain::session` gains `Ending` and `Tab`, how a launch ended and what that makes the session's tab, replacing the free-text `EndReason`; it loses `Claim`: 2i's binding replaces claims, so 2i retires them ([how 2i retires claims](design.md#8-open-questions)), after [#330](https://github.com/tjentic/tjentic/issues/330)'s switch kept them as Rust has them today.

  `github` gains pull requests by branch and by number, issue state and rulesets; `worktree` gains reading a worktree's state and `HEAD` log; `sqlite` the columns and tables; `cli` `finish` only, because [#318](https://github.com/tjentic/tjentic/issues/318) builds `tj status`.

  `processes` reads a process's boot ID and start ticks on Linux.
- **2i, `tj finish`:** `tj finish` may take no session: `domain::session::service` resolves the session it runs in from `Processes::ancestors()`, nearest first, matched against running launches' launchers by process ID and start time ([L15](design.md#4-decisions)).

  `finish` makes the `finish` tool's checks whoever runs it; `cli::finish` takes `--abandon` only with a session ID, and refuses it by [L15's rules](decisions.md#15-l15-tj-finish-with-no-argument), from `Processes::ancestors()`.

  It prints `declared`, `abandoned`, `ending` or `recorded`, `ending` only when the running launch records that its launcher takes `Finished` events, and exits non-zero on a refusal.
- **2j:** `domain::cleanup`, new, owns whether a worktree may be removed and the removal's journal; the sweep takes `<git-common-dir>/tjentic-removal.lock` with the standard library's `File::lock`, and removes only in a repository whose `<git-common-dir>/tjentic-removal-owner` names its store, which only Tommy's confirmation of its preview writes, with `cleanup/service.rs` sweeping and removing.

  The sweep and `tj status` share one gate evaluation, `cleanup::service::evaluate`, which reads and never writes, so `status` shows each worktree's would-be verdict with no runtime running, with what each rests on.

  It never fetches or writes, and a verdict that needs a fact no look has gathered yet is shown as unknown until the first look. `worktree` gains status, hidden flags, history-only commits, saving refs, removal and branch deletion; `processes` gains which processes work inside a folder.

  `domain::session::service` gains recreating a session's missing worktree, which `tj recover` runs as [`tj recover`](recovery.md#1-tj-recover)'s step 4 describes, from the removal's journal or the session's branch.
- **2k:** `domain::session::service` gains reopening for both bulk forms, choosing the sessions in scope from the current folder and taking each repository's lock in turn, with sessions in no repository under one "Other folders" group and its own lock, and resolving one session by ID, names coming with [#310](https://github.com/tjentic/tjentic/issues/310) ([L13](design.md#4-decisions)); 2k extends `terminal`, the Kitty adapter #330's switch adds for handoff ([§2.5](../rust-only/design.md#25-handoff), [§8](../rust-only/design.md#8-checklist-answers)), to open the tabs `tj recover` reopens; `cli::recover` only parses and prints, and gains `--open` and `--list` beside the switch's `<session id>` and `--search`.

  2k's launcher records the launch's confirmation, the mark `tj recover` waits for, once the client has run a few seconds, beside the spawn time 2i's launcher already writes; closed [#287](https://github.com/tjentic/tjentic/pull/287) is the reference.

  `tj recover <session id>` restores one session's missing worktree Git still registers, with the in-place restore `--open` uses. 2k's first pull requests restore registered worktrees in place and merge before 2j; 2j then adds the recreating.
- **2l:** `domain::item` gains reading state and the `Completion` port; `azure` implements them.
- **3b:** the session loop's ending, and `tool`'s `worktree`, `pull_request` and `finish`.

  A `tmux` adapter module implements `session::ports::Tabs` for front detection only: it reads `TMUX` and `TMUX_PANE` and runs `tmux display -p -t $TMUX_PANE '#{pane_active} #{window_active} #{session_attached}'`, returning `FrontError` (`NotInTmux`, `Tmux`); opening tabs in tmux stays an [open question](design.md#8-open-questions).

  Before it ends a session automatically, whatever the outcome, the session process requires a fresh look, one begun after the session's last turn ended (`look_turn_seq` equal to `turn_seq`, no turn in progress), and asks the runtime for one if the latest is older; 3c's judgement starts from such a look too.
- **3c:** `domain::session::work` gains `Outcome::Judged { reason }` and the judgement's use case in `work/service.rs`, which asks a `work::ports::Judge` port.

  The [`claude` adapter module](../core.md#22-modules-of-tj) implements it with a `claude -p` run with no tools at all; 3c starts that module if step 6's driver hasn't yet, and no module is named after the port.

  The run is stricter than the [review gate](../review-gate/design.md#22-the-reviewer)'s passes, which keep Read, Grep and Glob, on lane L4 of `agent:lanes`, and never with Codex until it can be confined ([L14](design.md#4-decisions)).

  The `config` adapter gains `[judge] codex`, off unless set to `"claude"`, which a Codex session's judgement needs.

**Domain types**

| Decision | Answer |
| --- | --- |
| Values | Listed under this table |
| Entities | Listed under this table |
| Aggregates | `Session` is the root of its work, links and pull requests. `work::Worktree` is its own root and holds its starter's session ID, not the session; its starter is set once, when TJ first sees it or the `worktree` tool makes it. `Removal` is its own root and holds the session IDs it waits on, not the sessions. |
| State | Listed under this table |
| Behaviour | Listed under this table |
| Events | Listed under this table |

**Values.**

- `forge::Branch`, the existing `worktree::Branch` (a name and its commit) moved into the domain, because `work::Worktree` holds it: built only by the worktree adapter from what Git reports, so it has no parse.
- The adapter passes names back to Git as full `refs/heads/<name>` refs, which can't be read as options.
- `forge::Oid` and `forge::Pull`, kept; `Pull` gains its base branch, its description, its head repository's ID and branch, and its commit list from GitHub (`PullRequest.commits`), which corroboration reads.
- `work::HeadMove`: one `HEAD` log entry, the commit it moved to, when, that commit's committer time and the branch checked out, built only by the worktree adapter.
- `work::Visit`: a session in a worktree from one time until another or still, built from launch records and the `worktree` tool's record.
- `work::Pull { repository, number, link }` with `work::Link::{Recorded(Tool), Corroborated { commit }}` and `work::Tool::{PullRequest, WatchPullRequest}`.
- `work::Left { blocking: Blocking, listed: Listed }`, as [what is left](tabs-and-work.md#2-how-tj-learns-the-work-is-finished) defines it.
- `Blocking`: the session's open pull requests, its own and shared commits not yet merged on any branch, each worktree under `.worktrees/` it was in that has changes made while it was there, whoever arrived later, or a `HEAD` outside every merge, an unknown fact such as a moved worktree, and a running subagent.
- `Listed`: what it left in a checkout outside `.worktrees/`.
- Each has `is_nothing()`, and `Left::is_nothing()` holds when both do.
- `work::Commit`: an own or shared commit as TJ recorded it, with its branch and time.
- `session::Ending::{Quit, TabClosed, HungUp, Terminated, Crashed, Finished, NotStarted, Recorded(String)}`, for a launch of kind `client`. `Recorded` keeps an ending #330's baseline wrote that names none of the others, as written, and gives `Tab::Unknown`.
- A launch of kind `wake` has `session::WakeEnding::{Finished, Failed}` instead, so no wake ending can be read as a tab.
- `session::LaunchEnding::{Client(Ending), Wake(WakeEnding)}` holds either, as an ended launch stores it.
- A stored ending never fails to read: anything unrecognised reads as `Recorded(text)`. `EndingError` applies only to input TJ parses from a command or a client.
- `Wrapper`, kept, gains the boot's ID and the process's start ticks on Linux, or its creation time on Windows, in place of a start time computed from the clock.
- `cleanup::Checkout`: what Git and the process table say about one worktree, built only by the adapter.
- `cleanup::Evidence::{Merged { pull, head }, Unused, Recreated { from: TypedUuid<Removal> }}`.
- `cleanup::Verdict::{Remove(Evidence), Keep(Reason)}`.
- `cleanup::Reason::{Outside, Unregistered, Primary, Locked, Nested(path), Unfinished(session), Running(session), Held(item), OpenPull(pull), InUse { pid, name }, Changed(count), Hidden(path), Ignored(paths), NoEvidence, NotLanded, Quiet(until), GitRefused { git }, Stuck { git, remaining }, BranchAhead, NotOwner, BaseDeleted, Unknown(fact)}`, `NotOwner` for gate 11 when this store isn't the repository's removal owner.
- `terminal::Window`, a Kitty window ID, numeric, checked against `kitten @ ls`.
- `Summary`, the agent's line for `finish`: non-empty, at most 200 characters, with `SummaryError`.
- The `complete` setting reuses `project::Policy`, as `create` does.

**Entities.**

- `Session`, kept, gains `work: work::State` and its pull requests, and its `State::Ended` holds an `Ending` instead of an `EndReason`.
- `Launch`, kept: `LaunchState::Ended` holds a `session::LaunchEnding` instead of an `EndReason`: `LaunchEnding::{Client(Ending), Wake(WakeEnding)}`, so a wake launch's ending is never stored as a tab ending.
- `work::Worktree`, with `Id<Worktree>` from the store, unique by its Git folder and that folder's creation time, with getters for its path, branch, head and starter.
- `cleanup::Removal`, with `TypedUuid<Removal>`, assigned when TJ first decides about a worktree, and getters for its path, branch, head, state, the evidence it was removed on, discarded entries and saved refs.

**State.**

- `work::State::{Unknown, Untracked, Unfinished, Finished { at, outcome }}`, changed only through `Session::track()`, `Session::finish(outcome, left, by, now)`, which sets `may_end_unseen` from `by`, and `Session::reopen_work()`, the last for a worktree that changed after a merge, or new work by a finished session that runs again.
- For a Declared or Abandoned session, new work is a commit or change not in what the finish recorded, its `finish_items`, or a new pull request of the session's own, as [the rules](tabs-and-work.md#22-rules) say.
- `work::Outcome::{Merged { pulls, head }, ItemsClosed, Declared { by: Declarer, summary: Option<Summary>, listed: Listed }, Abandoned { left: Left }}`, with `Declarer::{Command, Tool}`: which declared it, `tj finish` or the `finish` tool, never who typed it, since an agent can run `tj finish` too.
- Only `tj finish <session id> --abandon` builds `Abandoned`.
- 3c adds `Judged { reason }`, and `Session::withdraw_judgement(now)`, which accepts only `Finished { outcome: Judged }`, sets the work to `Unfinished` and stores `judgement_withdrawn_at` and the session's `turn_seq` then, `judgement_withdrawn_turn_seq`.
- `Session::may_be_judged(&self)` checks every condition [L14](decisions.md#14-l14-a-judged-finish-when-no-fact-decides) and the requirements' D9 name.

  It holds only for `Unfinished` work, never Untracked or Unknown, with no pull request, no item and nothing left; for a Codex session only when you opted in with `[judge] codex = "claude"`; with no turn in progress; whose running launch records that its launcher reports turns, whose `turn_seq` is higher than `judged_turn_seq`, the turn its last judge run was at, whatever it answered or if it failed, and, after a withdrawal, not until `last_typed_turn_seq`, the `turn_seq` of the last turn you typed that ended, is higher than `judgement_withdrawn_turn_seq`.
- No clock is compared.
- `session::Tab::{Open, Closed(Closer), Stopped(Stop), Unknown}`, with `Closer::{You, Tj}` and `Stop::{HungUp, Terminated, Crashed, Lost}`, derived from the session's last started launch of kind `client`, `Unknown` when that launch's ending is `Recorded`, as [L10](decisions.md#10-l10-sessions-recorded-before-step-2i) treats a session recorded before 2i, never a `wake` one, and never stored, so a tab can't hold an ending that isn't a stop.
- `cleanup::State::{Kept { reason, since }, Removing { head, branch, started_at }, Removed { at, branch: Disposal }}`, with `cleanup::Disposal::{Deleted, AlreadyGone, Kept(BranchKept)}` for the branch, with `cleanup::BranchKept::{Ahead, Default, Protected, CheckedOutElsewhere, Moved}`.
- `Removal::start` accepts `Kept` other than `Kept(Stuck)`, and runs only right before Git does, every gate checked again; after `GitRefused` it backs off, doubling from the sweep interval up to a day; a recheck that finds a process in the worktree records `Kept` with `Reason::InUse` instead, so launches are allowed, and the next sweep tries again.
- `Removal::keep` accepts `Removing`, and `Kept` other than `Kept(Stuck)`, which it refuses. A removal Git refused is kept as `GitRefused`, after TJ's same-run restore of anything Git deleted; it is `Stuck` only while that restore hasn't succeeded.
- `Removal::finish` accepts `Removing`.
- `Removal::restored` accepts only `Kept(Stuck)` and records `Kept(GitRefused)`: a sweep or `tj recover <session id>` has brought back the missing tracked files at the journalled head and repaired the Git link, deleting nothing, and the worktree is ordinary.
- `Removal::gone` accepts `Kept` for a worktree Git no longer lists and whose folder is gone, removed by someone else, and records it removed with its branch `AlreadyGone` or kept, so its path is free again.

**Behaviour.**

- `Launch::tab(&self, processes: &impl Processes) -> Tab`, which reads the process table through the `Processes` port to derive `Stopped(Lost)`, which is never stored.
- `Worktree::commits(&self, moves: &[HeadMove], visits: &[Visit]) -> Vec<(Handle, Commit)>` applies the same-second rule, and marks a commit shared when more than one session was in the worktree, counting a subagent as its parent.
- `Session::link(&mut self, pull)` records a pull request once, recorded or corroborated.
- `Session::finish` refuses an automatic outcome, Merged, Item closed or Judged, unless `left.is_nothing()`.
- It refuses a declaration, the `finish` tool's or `tj finish`'s, unless `left.blocking.is_nothing()`, and records `left.listed` with it.
- Only `Abandoned { left }`, built by `tj finish <session id> --abandon`, finishes with blocking work left, and records what was.
- `Session::release_hold(&mut self, left: &Left, launch, by: By) -> Result<(), work::ReleaseError>` serves `tj finish` on a session already finished with a launch still running, held by a typed turn or resumed to read: it refuses unless `left.blocking`, minus the session's `finish_items`, is nothing, records no outcome, and pushes `Event::HoldReleased` for that launch, which its session process takes and carries out at its next safe point, as for any finish.
- From 3c, the runtime runs the review first, outside any transaction, then records `Session::judge(reason, from_look, from_turn)` in one short transaction that rechecks `turn_seq`, `turn_in_progress` and the look, `from_turn` being the `turn_seq` stored with the review's inputs.
- It records nothing when the session's `work_look`, the latest look that changed its work, is newer than `from_look`, when the session's `turn_seq` differs from `from_turn`, or when a turn is in progress.
- No wall clock is compared, and no Git or forge call runs inside it.
- The session process increments `turn_seq` and sets `turn_in_progress` when a turn starts, clears it when the turn ends, and writes that turn's `turn_seq` to `last_typed_turn_seq` when a turn you typed ends, from step 3b's Codex driver and step 7's Claude driver.
- A session whose launcher reports no turns, one started by #330's launcher before its client's driver exists, is never judged.
- `Session::reopens_with(&self, form: Recovery, launch, processes)` for both forms of `tj recover`, with `Recovery::{Unfinished, Open}`.
- `Checkout::verdict(&self, evidence, sessions, now) -> Verdict` decides a removal from facts, including whether each merged head contains the worktree's `HEAD`, which the `Checkouts` port asks Git and `Checkout` carries.
- `tracker::Selection::fixed_by(&self, pull)` reads the app's default `AB#` rule.
- No free functions.

**Events.**

- `work::Event::Finished { may_end_unseen }`: the session process ends the session, and the runtime queues the removal. `may_end_unseen` is true only for `By::You`; where TJ can't tell which tab is in front, the session process ends the client only on an event with it set.
- `work::Event::Reopened`: the runtime cancels a removal not yet started, and the session process drops a pending end.
- `work::Event::HoldReleased { may_end_unseen }`, from 3b: the session process stops holding a finished session for a typed turn and ends it at its next safe point, subject to `may_end_unseen` as `Finished` is.
- `Session::finish`, `reopen_work` and `release_hold` push them, and the store's `save` drains them into a `work_events` table, the outbox, in the same transaction, with a receipt for each consumer: the runtime, and the session process of the launch the event belongs to, the one running when it was recorded.
- When that launch ends, its events the session process hasn't taken are marked expired in the same transaction as the ending, and no other launch takes them; an event recorded with no launch running is expired at once.
- Expiry concerns only the session processes: the runtime takes every `Finished` and `Reopened` for removals, expired or not.
- Step 2e's messages carry text into a conversation, so they can't carry these.
- `cleanup` raises none: only `tj status` reads it.

**Boundaries**

| Decision | Answer |
| --- | --- |
| Ports | Listed under this table |
| Wire and row types | `github` owns the GraphQL response types, `azure` the state and type-state types, `worktree` the parsed `git log -g` lines, and `sqlite` the rows for the new columns, `worktrees`, `session_pulls`, `removals` and `removal_entries`. Each converts at its edge, and no domain type derives serde. |
| Storage | Diesel and SQLite, by part, in the list under this table |

**Ports.**

- `forge::ports::Pulls` (GitHub; Azure Repos later), `item::ports::Tracker` gains `state` (GitHub in 2i, Azure in 2l), `item::ports::Completion` (Azure only, because GitHub completes on its own), `work::ports::Worktrees` (Git: a worktree's branch, head, changes and `HEAD` log, and whether a commit is in a head), `cleanup::ports::Checkouts` (Git and the process table), `session::ports::Tabs` (Kitty; tmux for front detection only, from 3b; opening tabs in tmux and Windows Terminal later).
- The existing `session::ports::Processes` gains `ancestors()`, the calling process's parents with their start times, in 2i.
- The launcher keeps its descendants: on Linux it sets `PR_SET_CHILD_SUBREAPER` through `nix`'s `prctl`, already a Linux dependency, and waits on each adopted child as it exits, so no zombie keeps a process group looking alive, and on Windows its client stays in `process-wrap`'s unnamed job object, as the core design starts it, which no other process can test membership of.
- `work::ports::Judge`, the confined `claude -p` run with no tools, arrives in 3c; Codex doesn't implement it until it can be confined.
- Each is an external boundary, and the `worktree` adapter implements both Git ports.
- The clock is passed in.

**Storage, by part.**

- **Throughout:** Diesel and SQLite, in Rust's own `store.sqlite3`, which #330's switch starts fresh, leaving Python's database untouched.
  - After the switch, the parts that change the schema are 2i, 2j, 2k, 2l, 3b and 3c.
  - `personal:migrations` allows forward migrations only once a schema is declared stable, and #330's development rule resets the whole store until then ([§2.8 of #330's design](../rust-only/design.md#28-the-store)).
  - So whether these parts add their tables and columns by forward migrations in place, keeping every row, depends on the [open question](design.md#8-open-questions): from 2i, whether the whole `store.sqlite3` migrates forward only, which is recommended.

    Otherwise 2i's change resets the rows #330's launcher wrote since the switch, and each later part's resets the records 2j decides from, so 2j removes nothing until the answer is yes.
  - Just before a part's migration runs, TJ copies the database with `VACUUM INTO` beside it, which that part's rollback restores ([running it](design.md#7-running-it)).
  - Each part's migration is atomic with its version record, safe to rerun, safe when two processes start the new build at once, and never commits broken references. Its build designs how, under `rust:persistence` and `diesel:migrations`; the "Migration fails or races" case checks it.
  - A part's migration runs only once no process of an older build has the store open. Until then the new build doesn't migrate, and says which sessions to close. How is designed with 2i's build.
  - One immediate transaction per finish, per link, per worktree record and per removal state change; network and Git calls stay outside transactions. Busy maps to unavailable and is retried on the next look. A unique path among removals not yet removed maps to conflict.
  - A launch is checked twice: when it opens, against its folder, before the client starts, and when it binds, in the binding transaction. Each refuses a worktree whose removal is `Removing`, or `Kept` with `Reason::Stuck`, whose restore hasn't succeeded; any other `Kept`, `GitRefused` included, doesn't refuse it.
  - `Session`, `Worktree` and `Removal` are restored from their rows.
- **2i's tables:**
  - `worktree_claims` is retired: 2i drops it ([how 2i retires claims](design.md#8-open-questions)), with `domain::session`'s `Claim` and the store's claim operations, because a session's own commits and recorded pull requests, not ownership, say whose work a branch carries.
  - `sessions.end_reason` is converted as launches' endings are, and `sessions` gains columns for work, outcome, its reference, empty for `ItemsClosed` since `session_links` lists the items, declarer, summary, finished time and `last_message`, the session's last message, read from its transcript when it finishes, which `tj status` shows.
  - `finish_items` (session, outcome, kind, and its key: a change's checkout, path and content hash; a commit's ID; an open pull request's repository ID and number; an unknown fact's kind and path; or a running subagent's ID) records what a declaration listed and every blocking kind `--abandon` left, unknown facts included, so subtracting it covers everything given up and a hold can always be released.

    `tj status` shows what was given up, and looks, `tj finish` and `release_hold` subtract it from what is left.
  - `repositories` records each repository's last fetch time and its last look's error.
  - `runtime`, one row: the store's ID, a random ID made when the store is created, which a removal owner file names; the running runtime's PID namespace, the target of `/proc/self/ns/pid` (`pid:[inode]`), written as it starts, which `tj finish` compares its caller's against.
  - `launches` gains its kind, `client` or `wake`; whether its launcher takes `Finished` events and whether it reports turns; for a `client` launch, the wrapper's boot ID, start ticks and PID namespace, written when the launch opens, not at bind, and, from step 3, for a Codex one its own app-server's process ID and start ticks; for a `wake` launch, the wake turn's thread and turn ID in the Codex daemon instead, and the daemon's boot ID, process ID and start ticks, from which `lost` is derived; the branch its folder held when it bound, or its commit when `HEAD` was detached; and when its client was spawned (`client_started_at`).

    2i's migration rebuilds `launches` with `wrapper_pid` and `wrapper_started_at` nullable, since a `wake` launch records no launcher, with a `CHECK` that a `client` launch has both.
  - `worktrees`: each checkout TJ reads, with its path, Git folder and that folder's creation time, the repository's common Git folder, branch, head, starter under `.worktrees/` only, the launch the `worktree` tool made it for, the last `HEAD` log entry read, by its time and commit, and when last seen.
  - `session_commits` (session, checkout, commit, branch, time, whether shared, when recorded) and `session_branches` (session, checkout, branch, or the commit of a detached `HEAD`, first seen).
  - `merged_commits`: a repository's common Git folder and a commit TJ has seen merged, so it is never asked about again.
  - `checkout_changes` (checkout, path, content hash, the snapshot that first saw it, and the sessions there since the one before), for every checkout TJ reads: under `.worktrees/` each of those sessions is blocked by it, and outside it only a session there alone lists it.
  - `session_pulls` (session, repository ID, number, how it was linked, the commit for a corroborated link, when).
  - `work_events` (session, kind, the launch it belongs to, `may_end_unseen`, when, when the session process and the runtime each took it, and when it expired).
  - `session_links` records `seen_open`, never cleared: set when TJ reads the item open as the link is made, or, if that read fails or finds it closed, when any later look sees it open; and whether it was open at the latest look that asked.
- **2k** adds `launches.client_confirmed_at`, when the launch was confirmed.
- **2j** adds `removals`, each with the evidence it was removed on, `removal_entries` (discarded entries and saved refs), `removal_sessions` (each session whose records the removed worktree covered, so a recreation records branches only for them), `removal_owners` (each repository's common Git folder whose removal owner Tommy made this store, and when he confirmed), `recreations` (worktree path, session, the removal journal entry it came from, the head it was recreated at, when, and the reopening launch; only recreations from the journal, since one from a branch is an ordinary worktree), which a sweep reads so a recreated worktree is held to recreated evidence only, and `branch_facts` (repository, branch, the merged pull request's number and merged head, an open pull request's number, when the merge was first seen, when last looked at), which a look writes and `tj status`'s verdicts without a fetch and the quiet hour read, and `open_pulls` (repository, number, head branch, head commit, head repository ID) with `repositories.open_pulls_began_at`, when the last complete listing began. Both are written in one transaction, only when a listing completes in full; a failed listing changes neither. Gate 10 reads them, and its last recheck before `Removing` needs that time within 5 minutes, or a fresh complete listing.
- **2l** adds `completion_candidates` (repository ID and number of each linked pull request a look saw open while `complete = "allow"` was set, and when) and `item_transitions` (pull request, item, target state, `pending`, `applied` or `failed`, tries, next try, first seen, when applied, last error), so a transition is applied once, retried while pending and given up after 7 days.
- **3b** adds `sessions.turn_seq`, `sessions.turn_in_progress`, `sessions.turn_typed`, whether the turn in progress was typed by you, written with `turn_in_progress`, and `sessions.last_typed_turn_seq`, which its Codex driver writes, and step 7's Claude driver later, and `sessions.look_turn_seq`, the session's `turn_seq` as the latest look that read it began, with no turn then in progress; a look is fresh for the session while that equals `turn_seq`.

  A launch records that it reports turns only if its build writes them. Any ending of the launch whose turn is in progress, `lost` included, once a look derives it, clears `turn_in_progress` and `turn_typed`, and so does reopening the session, so a session killed mid-turn can have a fresh look again.
- **3c** reads 3b's turn columns, and adds the `Judged` outcome and the reason to `sessions`, `sessions.judgement_withdrawn_at`, `sessions.judgement_withdrawn_turn_seq`, `sessions.judged_turn_seq`, stored by every judge run, `sessions.judged_from_look`, and `looks` (ID, repository, when), with `sessions.work_look` naming the latest look that changed each session's work.

**Errors**

| Decision | Answer |
| --- | --- |
| Error enums | Listed under this table |
| Panics | None new |

**Error enums.**

- `Session::track` can't fail: tracking a tracked session changes nothing, and neither does linking a pull request twice.
- `Session::finish` returns `work::FinishError::{AlreadyFinished, Left(Left)}`.
- `tj finish`'s errors carry [L15's refusals](decisions.md#15-l15-tj-finish-with-no-argument), which say when each arises and what its message says; this list gives only their types.
- Resolving the session bare `tj finish` runs in returns `HereError::{NotInSession, Unbound, UnderDaemon, AncestryUnknown}`.
- `--abandon` returns `AbandonError::{InsideSession(launch), UnderClient(pid), AncestryUnknown}`.
- `Session::withdraw_judgement` returns `NotJudged`, and recording a judgement returns `JudgeError::{Stale, TurnStarted, TurnInProgress, NotEligible}`: `Stale` when `work_look` is newer than the review's look, `TurnStarted` when the session's `turn_seq` has changed since its inputs were taken, `TurnInProgress` while a turn is under way.
- The port's own failures are `JudgeRunError::{NotConfinable, Failed, Unclear}`, each recording no outcome, though the run still stores `judged_turn_seq`, so `may_be_judged` is false until a new turn.
- `By::{You, Agent { under: Option<SessionId> }}`, decided by the caller's ancestry; a `claude` or `codex` client with no TJ launcher above it gives `Agent { under: None }`.
- Every `tj finish` use case checks `By` first, before any look, and returns `work::CallError::{NoSession, NotOwnSession, AncestryUnknown}`, so every form that takes an ID can return `NoSession`.
- `Session::release_hold(&mut self, left: &Left, launch, by: By)` returns `work::ReleaseError::{NotFinished, NotTyped, Left(Left)}`. With no running launch there is no hold, so `tj finish` makes its checks and returns `recorded` without calling it.

  It is reached only after the use case's `NotOwnSession` check, which comes first for another session or the daemon, so `NotTyped` is only for an agent's call on its own session in an untyped turn (`turn_typed` unset).
- `Session::reopen_work` returns `NotFinished`.
- 2i's migration converts each ending #330's baseline wrote, the free text of `tj/src/domain/session.rs`'s `EndReason`, `closed` among them as `src/tjentic/sessions/lease.py` writes it: `not-started` becomes `Ending::NotStarted`, and anything else, `closed` included, becomes `Ending::Recorded(text)`, stored as `recorded:<text>` with the text kept as written, whose tab is `Tab::Unknown`.

  Restoring a row never fails. Reading a stored ending maps known names to their variant, the baseline's legacy texts as the migration does, the `recorded:` prefix to `Recorded`, and any other text to `Recorded(text)`. `EndingError` applies only to input TJ parses from a command or a client, never to stored rows.

  2i converts `sessions.end_reason` the same way.
- Recording a launch as it opens gains the store's `sessions::OpenError::Removing`, and binding `BindError::Removing`, each for a worktree whose removal is `Removing`, or `Kept` with `Reason::Stuck`, whose restore hasn't succeeded, and for no other `Kept`.
- Each of `Removal`'s five transitions has its own error, because they fail for different reasons: `start` returns `cleanup::StartError::{Removing, Removed, Stuck}`, `keep` returns `cleanup::KeepError::{Removed, Stuck}`, `finish` returns `cleanup::FinishError::{Kept, Removed}`, `gone` returns `cleanup::GoneError::{Removing, Removed, StillListed}`, and `restored` returns `cleanup::RestoreError::{NotStuck, Removed}`.
- Across them, `Removing` is for a removal in that state, which only `keep` or `finish` ends, `Removed` for a removal already recorded, and `StillListed` when Git still lists the worktree or its folder is there.
- `DeclareError` for the `finish` tool: `Left(work::Left)`, carrying what blocks it as `FinishError::Left` does, `AlreadyFinished { outcome }`, and `Store`.
- On a finished session the tool releases a typed-turn hold in a held session's typed turn, as L15 says; otherwise it returns `AlreadyFinished` and changes nothing.
- `OpenPullError` for the `pull_request` tool: `NotPushed`, `Body`, `Forge`, `Store`.
- `RemoveError`: `Refused` with Git's message, `Residual`, `Git`, `Store`.
- `ReopenError`: `NoTerminal`, `WindowGone`, `WorktreeGone`, `Launch`, `NotStarted`.
- `ResolveError` for one session named by ID: `NoMatch`; [#310](https://github.com/tjentic/tjentic/issues/310) adds `Several`, with the sessions a name matches, so `tj recover` lists them and opens none.
- Per port: `PullsError` (`Unavailable`, `SignedOut`, `Malformed`), the tracker's `StateError`, `CompleteError`, `WorktreeError` (`Git`, `Gone`), `CheckoutError` (`Git`, `Processes`), `TabError` (`NoTerminal`, `WindowGone`, `Launch`), tmux's `FrontError` (`NotInTmux`, `Tmux`).
- Store calls keep `StoreError`.
- Lower errors are kept as the source inside a variant naming what failed.

**Dependencies**

| Decision | Answer |
| --- | --- |
| Crates compared | Listed under this table |

**Crates compared.**

- Two added, on Linux only, from 2i.
- **D-Bus:** `zbus` 6.6, on its `tokio` feature, which TJ already runs, reads logind's and systemd's properties as typed values.
- Chosen over running `busctl` and `systemctl` and parsing their text, which is output for people and carries no schema.
- Chosen over `dbus`, which binds the C `libdbus` through `libdbus-sys`, so it needs the system library and its headers to build.
- Chosen over `rustbus`, pure Rust too, whose last release was in August 2023 and which has 8 dependents.
- No concrete reason against `zbus` was found: it is pure Rust, released often and widely used, and builds on TJ's pinned Rust 1.100 (`tj/Cargo.toml`'s `rust-version` and `rust-toolchain.toml`'s 1.100.1), above its `rust-version` of 1.89.
- **Processes:** `procfs` 0.18 reads a process's start ticks and parent and the boot ID.
- Compared with `sysinfo`, already a dependency, which gives start times only in whole seconds and no boot ID, and with reading `/proc/<pid>/stat` by hand, which means parsing a command name that can hold spaces and parentheses.
- **Windows job objects: no crate found.** 2i needs three things, all without unsafe code in TJ, which `unsafe_code = "forbid"` requires: create a named job, assign the client to it, and test from `tj finish`'s own process whether a process is in a running launch's job, which means opening the job by name (`OpenJobObjectW`) and calling `IsProcessInJob`.
- Read on 4 Dec 2026 from each crate's source, crates.io and its repository, with its latest release, its repository's commits in the 90 days before and its direct dependents: `win32job` 2.1.0 (10 Nov 2026; 6 commits; 48 dependents) and `process-wrap` 11.0.0 (24 Nov 2026; 66 commits; 153 dependents), which the core design already uses, create only unnamed jobs, open none by name and expose no membership test.
- `processkit` 3.3.4 (22 Aug 2026; 2 commits; 14 dependents), `win-custody` 0.1.6 (20 Nov 2026; 40 commits; 6 dependents), `subc-jobobject` 0.2.5 (1 Dec 2026; no repository listed; 2 dependents), `windows-spawn` 0.1.0 (3 Aug 2026; 39 commits; 5 dependents) and `shep-tree` 0.25.2 (9 Nov 2026; 100+ commits; 1 dependent) create unnamed jobs too, and those that call `IsProcessInJob` do so only internally, against a job they own.
- So on Windows the walk ends normally once it has passed a terminal host or desktop shell, and a missing or reused parent below them refuses `--abandon` with `AncestryUnknown`; the [plan](../../plans/migration/PLAN.md#current-checkpoint) records the gap.
- **Git:** `gix` 0.91 reads status but has no worktree removal with Git's checks; `git2` 0.21 binds libgit2, a C library whose worktree prune lacks them too.
- The `git` command is kept, as the worktree adapter uses it now, because removal must run Git's own check.
- **GitHub:** `graphql_client` 0.16 generates typed queries but needs a token and HTTP of its own.
- `gh api graphql` with serde types uses your `gh` login, as the listener does now, and `octocrab` was compared in the core design.
- **Patterns:** Git matches the `disposable` patterns itself (`git ls-files --exclude-from`), so `globset` isn't needed.
- Working folders come from `sysinfo`, already a dependency, which reads them on Linux and Windows.
- Kitty is driven with `kitten @`, which ships with Kitty; no maintained crate speaks its remote-control protocol.
- Azure uses the core's HTTP client as it is, `ureq` ([R8 of #330's design](../rust-only/design.md#3-decisions)), through the tracker port, so step 4a's swap to `reqwest` doesn't change 2l.

**What each compared crate shows**, read on 4 Dec 2026 from crates.io and each source repository. "100+" means the count reached the page limit of 100.

| Name | Registry | Latest release | Last commit | Commits in 90 days | Direct dependents |
| --- | --- | --- | --- | --- | --- |
| `procfs` | crates.io | 0.18.0, 30 Aug 2025 | 26 Jun 2026 | 0 | 255 crates |
| `sysinfo` | crates.io | 0.40.5, 30 Nov 2026 | 3 Dec 2026 | 100+ | 2,379 crates |
| `gix` | crates.io | 0.91.0, 22 Nov 2026 | 4 Dec 2026 | 100+ | 554 crates |
| `git2` | crates.io | 0.21.0, 18 May 2026 | 30 Nov 2026 | 81 | 2,101 crates |
| `graphql_client` | crates.io | 0.16.1, 1 Dec 2026 | 1 Dec 2026 | 1 | 132 crates |
| `zbus` | crates.io | 6.6.0, 30 Nov 2026, `rust-version` 1.89 | 4 Dec 2026 | 100+ | 812 crates |
| `dbus` | crates.io | 0.9.12, 3 Jul 2026 | 28 Nov 2026 | 2 | 209 crates |
| `rustbus` | crates.io | 0.19.3, 29 Aug 2023 | 15 Oct 2026 | 14 | 8 crates |

`procfs` has had no commit since June 2026 and no release since August 2025. It reads kernel files whose format Linux keeps stable, TJ uses three of its readers, and reading `/proc` by hand, compared above, is the fallback, so a quiet `procfs` costs little. A release that stops building on a new Rust is the signal to replace it.

**Tests and toolchain**

| Decision | Answer |
| --- | --- |
| Tests | The [cases by part](cases.md#2-cases-by-part), with their tiers. The verdicts, the work rules, own commits and tab endings are unit tests on data. Own commits and corroboration also run against real Git. Removal needs real Git and real processes. Recovery needs a fake `kitten` and a fake launcher. Ending needs the native rig. The clock is passed in. |
| Toolchain | The `uuid` dependency gains its `v4` feature, for `TypedUuid<Removal>`. No other change, and no `unsafe`. |
