# Requirements: one `tj`, in Rust, with no Python

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026, with the changes in [section 9](#9-decisions) |
| Level | Full, confirmed by Tommy on 4 Dec 2026 ([section 7](#7-blast-radius-and-proposed-level)) |
| Item | [#330](https://github.com/tjentic/tjentic/issues/330), with [#331](https://github.com/tjentic/tjentic/issues/331) as an acceptance case |
| Design | [design.md](design.md), accepted by Tommy on 4 Dec 2026 |

### In 30 seconds

- TJ is two programs: Python starts every session, and Rust is a helper that can't. About a quarter of the Rust core was shaped around the Python it was meant to replace.
- Tommy, 4 Dec 2026: TJ becomes Rust only now, in one switch, and nothing like this happens again.
- Done when no Python remains, both clients start on exactly the pinned plugins, and every command works from both clients.
- Out: the later core steps and new features, except stated review lanes and a procedure for each kind of change.

---

## 1. The problem

An audit of `main` at `f2ac792`, 4 Dec 2026:
- **Rust can't start a session.** `tj claude` and `tj codex` are Python.
- **The Rust was built around the Python.** About 7,000 of 29,800 lines of Rust source exist for Python or carry its shape: its schema, a view Rust can't test, errors as text, duplicate ideas and shims.
- **Some commands reach one client only,** such as `tj workflow run`, which drives only Codex.
- **Sessions ran on old rules** from 1 to 4 Dec 2026, on plugin copies older than the pins ([#331](https://github.com/tjentic/tjentic/issues/331)). The cause was a decision presented as a detail: the core design kept both programs on one store without putting it to Tommy.

---

## 2. Who it's for

Tommy, who starts every session through `tj` and learns Rust from the core, and the agents building TJ.

---

## 3. Goals

1. One program, `tj`, in Rust. Every command Tommy uses runs without Python: `claude`, `codex`, `handoff`, `recover`, `sessions`, `item`, `review`, `report`, `lanes`, `watch` and the self-update.
2. Rust owns all of TJ's data and settings: its database, lanes and plugin copies.
3. No Rust code exists because of the Python.
4. Every session starts on exactly the pinned plugins, or refuses and names the plugin.
5. Every command first resolves its session (client, conversation, worktree), then runs that client's side. A command means the same from both clients, finds its own folders and prints one way.
6. One switch: the change that makes Rust start sessions deletes the Python.
7. The caller of a review states its lane and the reason, as for any delegated work. TJ picks each review's procedure from what the pull request changes: a design, critical code, other code or documents. A project names a procedure for each in one nested review section.

---

## 4. Non-goals

- Core steps 3 to 7 and 9. The launchers start the clients and stop there.
- Keeping TJ's data: Rust starts fresh, and Python's data stays untouched for a rollback.
- The task loop `tj workflow` began, redesigned for both clients as [#334](https://github.com/tjentic/tjentic/issues/334).
- New features, except stated review lanes and a procedure for each kind of change.

---

## 5. Constraints

- The installed `tj` stays as it is until the switch, apart from fixes that keep sessions starting.
- Linux and Windows, from a fresh clone with clean profiles, keeping the [self-update](../self-update.md) behaviour.
- The selected Rust standards; structural work on L3 or above; each stage fits one fresh session.

---

## 6. Done when

1. A fresh clone without Python or uv installs `tj` on Linux and Windows, and `tj claude` and `tj codex` start with the selected plugins at their pins.
2. `tj handoff` opens a tab on the stated lane, and [PR #11](https://github.com/tjentic/tjentic/pull/11)'s routing cases pass.
3. No `tj-listener`, Python package or Python test remains; Python is named only as the `python` standards plugin and the replaced `tjentic-python` marketplace.
4. Rust starts on a fresh database of its own tables, and never opens, moves or changes Python's database or the old `tjterm` folders.
5. #331's case: a stale first plugin record still starts on the pins, or refuses naming the plugin.
6. A pull-request notice reaches a Codex session and a Claude session with no Python on the machine.
7. No command takes a state or settings folder, client profile or interpreter as a flag.
8. Every shim the audit found is gone, each listed in the pull request.
9. Every command but `tj claude` and `tj codex` runs, and is tested, from both clients.
10. A review runs on the lane its caller states, and one without a lane and a reason is refused. Each kind of change follows its own procedure, or TJ's default for code and documents where the project names none, and the review names the kinds, the lane and the reason.

---

## 7. Blast radius and proposed level

**Full,** from `design:levels`' factors and this repository's floor:
- **B1 Reversibility:** it replaces the installed `tj` on Tommy's machine and deletes the Python package.
- **B2 Dependents:** every command, its settings keys and other repositories' `.tjentic/` files change.
- **B3 Shared data:** TJ's database starts over in a new file.
- **The vision's floor:** it changes the critical Rust core's structure. It also departs from the core design's build order, shared store and step 8 migrations.

---

## 8. Links

[#330](https://github.com/tjentic/tjentic/issues/330), [#331](https://github.com/tjentic/tjentic/issues/331), [#334](https://github.com/tjentic/tjentic/issues/334); [tommystandards/personal#27](https://github.com/tommystandards/personal/pull/27), the replacement rule; the [core design](../core.md) and [self-update](../self-update.md); the [vision](https://github.com/tjentic/tjentic/blob/63bbf2ff4e7e750fa0e45b3bfb02424d484cfec0/VISION.md); [PR #195](https://github.com/tjentic/tjentic/pull/195), which this replaces.

---

## 9. Decisions

Tommy, 4 Dec 2026, each recorded in the design's decisions:
- `tj workflow` goes, and #334 replaces it. [#279](https://github.com/tjentic/tjentic/pull/279), [#285](https://github.com/tjentic/tjentic/pull/285) and [#287](https://github.com/tjentic/tjentic/pull/287) are closed; [#151](https://github.com/tjentic/tjentic/pull/151) stays open. `main` is frozen until the switch.
- Done-when 4 and the data non-goal leave Python's database untouched (R13).
- Every setting follows the configuration convention, [tommystandards/dev#38](https://github.com/tommystandards/dev/issues/38) (R10).
- TJ asks Codex's trust question and trusts its own pinned hooks (R14). Stages design their own mechanisms (R15).
- `tj recover <session id>` resumes, `--search` searches, and every `--resume` flag goes (R17); #151's other L13 forms come after the switch.

Tommy, 14 Dec 2026: the caller of a review states its lane (R9, goal 7 and done-when 10), which replaces the lanes by kind he chose on 4 Dec 2026.

---

## 10. Open questions

None. The design's open questions belong to it.
