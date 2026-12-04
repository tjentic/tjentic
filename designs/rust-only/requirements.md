# Requirements: one `tj`, in Rust, with no Python

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026, with review lanes added by him the same day |
| Level | Full, confirmed by Tommy on 4 Dec 2026: see [blast radius](#7-blast-radius-and-proposed-level) |
| Item | [#330](https://github.com/tjentic/tjentic/issues/330), with [#331](https://github.com/tjentic/tjentic/issues/331) as an acceptance case |
| Design | [design.md](design.md), accepted by Tommy on 4 Dec 2026 |

### In 30 seconds

- TJ is two programs. Python starts every session. Rust is a helper that Python runs, and Rust can't start a session.
- The core design kept both alive until its step 8, on one database. About a quarter of the Rust core was shaped around a program that was always going to be deleted.
- Tommy, 4 Dec 2026: TJ becomes Rust only now, in one switch, and nothing like this happens again.

## 1. The problem

What an audit of `main` at `f2ac792` found on 4 Dec 2026:

- **Rust can't start a session.** `tj claude` and `tj codex` are Python. Every Rust command is one Python calls.
- **The Rust was built around the Python.** About 7,000 of the 29,800 lines of Rust source, and 2,400 lines of its tests, exist for Python or carry its shape:
  - Rust compiles in Python's database schema, and stores every value as text Python can write.
  - Whether a pull-request notice is sent depends on Python's handoff tables, through a database view Rust's code can't test.
  - Python and Rust talk through a command line and JSON, so errors come back as text.
  - The background runtime runs Python to check a Codex notice, and takes the Python interpreter as a flag.
  - Two copies of the same ideas, kept because Python's strings and tables use the old ones.
  - Shims for older builds, added after the rule against them had merged.
  - The runtime's message delivery has no Rust session to deliver to.
- **Some commands only reach one client.** `tj handoff` works from Claude and Codex, but `tj workflow run` can only start and drive a Codex agent.
- **Python kept growing after the rebuild was decided:** 2,601 lines added in 15 pull requests after 30 Nov 2026, against the plan's "core first".
- **Sessions ran on old rules.** From 1 to 4 Dec 2026, sessions loaded plugin copies older than the marketplace's pins, because the Python launcher relies on Claude's own plugin records ([#331](https://github.com/tjentic/tjentic/issues/331)). Nothing noticed.
- **The cause was a decision presented as a detail.** The core design's "Running the Rust sessions before cutover" kept both programs on one store. It was not among the decisions put to Tommy.

---

## 2. Who it's for

- **Tommy**, who starts every session through `tj` and is learning Rust from the core.
- **Agents building TJ**, who should never again write code shaped around a program being deleted.

---

## 3. Goals

1. One program, `tj`, written in Rust. Every command Tommy uses today runs without Python installed: `claude`, `codex`, `handoff`, `recover`, `sessions`, `item`, `review`, `report`, `lanes`, `watch` and the self-update.
2. Rust owns all of TJ's data and settings: its own database, its own lanes, its own plugin copies.
3. No Rust code exists because of the Python: no flag, format, table, command, type or shim that only Python needed.
4. Every session starts on exactly the marketplace's pinned plugins, or refuses to start and names the plugin that isn't.
5. Every `tj` command first resolves the session it runs in: the client, the conversation and the worktree. It then runs that client's side of the command. A command means the same from Claude and from Codex, and none works for one client only. Each finds its own folders and profiles, and prints its output and errors the same way.
6. One switch: the change that makes Rust start sessions also deletes the Python.
7. TJ picks each review's lane and procedure from what the pull request changes: a design, code the project names as critical, other code, or documents. The agent being reviewed never picks either. A project names a procedure for each kind in one nested review section of its settings.

---

## 4. Non-goals

- The later core steps: the Codex relay (step 3), live updates of running sessions (step 4), TJ's own delegation (step 5), the headless Claude driver (step 6) and TJ's own view (step 9). The new launchers start the clients and stop there. The drivers grow out of them later.
- Keeping TJ's existing data. The Rust `tj` starts with a fresh database, and Python's stays untouched for a rollback. Claude's and Codex's own saved conversations are not TJ's data and are untouched.
- The deterministic task loop that `tj workflow` began. The switch removes the Python command, and the loop is designed fresh in Rust as [#334](https://github.com/tjentic/tjentic/issues/334), built after the switch (Tommy, 4 Dec 2026).
- New features beyond what Python does today, except review lanes by kind (goal 7).

---

## 5. Constraints

- Tommy keeps working during the build. The installed `tj` stays as it is until the switch. Python gets no changes except fixes that keep sessions starting.
- It works on Linux and Windows, installs from a fresh clone with clean profiles, and keeps the accepted [self-update](../self-update.md) behaviour.
- It follows the selected Rust standards. The Rust core is critical code, so structural work runs on L3 or a more capable lane.
- Tommy's usage is limited. Each stage fits one fresh session.

---

## 6. Done when

1. A fresh clone with clean profiles on Linux and Windows, without Python or uv, installs `tj`. `tj claude` and `tj codex` start a session in a repository with its selected plugins at their pins.
2. `tj handoff` opens a tab with a new session on the stated lane, and the routing cases from [PR #11](https://github.com/tjentic/tjentic/pull/11) pass.
3. Nothing named `tj-listener`, no Python package and no Python tests remain. The only mention of Python in TJ's own source is the `python` standards plugin.
4. The Rust `tj` starts on a fresh database holding only its own tables, and never opens, moves or changes Python's database or anything in the old `tjterm` folders, which stay as they were for a rollback.
5. #331's case: a repository whose first plugin record is stale, for a deleted worktree, starts on the pins, or refuses naming the plugin.
6. A pull-request notice reaches both a Codex session and a Claude session with no Python on the machine.
7. No `tj` command takes a state folder, settings folder, client profile or interpreter as a flag.
8. Every shim the audit found is gone, each listed in the pull request.
9. Every command except `tj claude` and `tj codex` runs from a Claude session and from a Codex session, and the tests run each one from both.
10. A pull request that changes only designs is reviewed on L1 with the project's design procedure, one touching critical code on L2, other code on L4 and documents on L4. A mixed one gets the highest lane of its parts, and the review names the kind and the lane.

---

## 7. Blast radius and proposed level

**Full.**
- **One-way door:** it resets TJ's database, replaces the installed `tj` on Tommy's machine and deletes the Python package.
- **Vision floor:** it changes the structure of the Rust core and a store schema installed builds depend on.
- **It departs from an accepted design:** the core design's build order, its "Running the Rust sessions before cutover", and step 8's "`tj` runs the migrations Python ran".

---

## 8. Links

- [#330](https://github.com/tjentic/tjentic/issues/330), the item; [#331](https://github.com/tjentic/tjentic/issues/331), stale plugins; [#334](https://github.com/tjentic/tjentic/issues/334), the task loop
- [personal-standards#27](https://github.com/tjentic/personal-standards/pull/27), the rule: build a replacement as if the old code doesn't exist
- [Core design](../core.md), sections 5, 6 and step 8; [self-update](../self-update.md)
- [Vision](../../VISION.md): TJ controls the clients itself, nothing is kept current by hand, and the core is the code Tommy learns Rust from
- Unmerged [PR #195](https://github.com/tjentic/tjentic/pull/195), "new code goes in Rust", which this replaces

---

## 9. Decisions

Tommy, 4 Dec 2026:

- `tj workflow`'s Python command goes at the switch. Its loop is designed fresh, for both clients, as [#334](https://github.com/tjentic/tjentic/issues/334).
- [#279](https://github.com/tjentic/tjentic/pull/279), [#285](https://github.com/tjentic/tjentic/pull/285) and [#287](https://github.com/tjentic/tjentic/pull/287) are closed. Their Rust parts come back as Rust-only work after the switch. [#151](https://github.com/tjentic/tjentic/pull/151) stays open for its decisions.
- Done-when 4 and the non-goal on existing data changed to leave Python's database untouched, as the design's R13 proposed.
- Review lanes by kind join the switch (goal 7 and done-when 10), with review settings nested in one section.
- `main` is frozen until the switch. Only the switch and fixes that keep sessions starting merge, each fix with Tommy's approval. Designs continue.
- Every TJ setting follows the configuration convention, [dev-standards#38](https://github.com/tjentic/dev-standards/issues/38), written before the stages that read settings.
- In a folder Codex doesn't trust, TJ asks the trust question, and it trusts the hooks of its own pinned plugins.

---

## 10. Open questions

None. The design's open questions belong to it.
