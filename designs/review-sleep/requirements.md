# A review the computer sleeps through: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed 11 Dec 2026, awaiting Tommy's acceptance |
| Item | [#492](https://github.com/tjentic/tjentic/issues/492), with the evidence |
| Design | Not drafted: at level full, it follows these requirements' acceptance |

### In 30 seconds

- The `tj review` runs on [#374](https://github.com/tjentic/tjentic/pull/374) that "stalled" for 23 hours and for almost 6 spent nearly all of it with the computer asleep. It idle-slept 15 minutes into each review.
- Nothing kept it awake: the agent waiting for the review had ended its turn.
- After waking, the 11 Dec reviewer was still waiting 10 minutes later, on connections that died in the sleep. In a reproduction Claude Code recovered from that by itself, but only after 3 to 8 minutes.
- TJ should keep the computer from idle-sleeping while a review runs, and a review the computer sleeps through anyway should still reach its verdict.
- Proposed level: full, because it changes TJ's review gate and adds to the Rust core's structure.

---

## 1. The problem

Each stalled reviewer, `claude -p /code-review`, sat in `epoll_wait` with open sockets and seconds of CPU. The system journal shows why:

| Event | 10 Dec review | 11 Dec review |
| --- | --- | --- |
| The agent ends its turn; the keep-awake service allows idle sleep | 13:54:33 | 13:08:30 |
| The review's reviewer starts | 13:54:34 | 13:08:33 |
| The computer idle-sleeps | 14:09:34 | 13:23:30 |
| It wakes | 13:07:04 on 11 Dec, after a 17-second wake at 14:14 | 18:45:49 |
| The reviewer is found idle and stopped | about 13:08 | 18:55:41 |
| Time awake while the review ran | about 16 minutes | about 25 minutes |

- **Nothing kept the computer awake.** The keep-awake service on this machine holds sleep off only while an agent's turn is active, by design. The reviewer keeps no transcript, so the service can't see it. The last #374 review that finished needed about 38 minutes awake, against a 15-minute idle timer.
- **Waking is slow.** A sleep kills open connections without telling the client. On 11 Dec 2026, with Claude Code 2.1.340, a reproduction silently stopped a `claude -p` request's connections. Claude Code retried on a new one after 3 minutes for its own request, and after 8 for a subagent's, as `/code-review` uses.
- **Real runs differ.** The #374 review that finished on 11 Dec slept 35 minutes in its first pass and ended 6 minutes after waking. The 11 Dec stall was still waiting 10 minutes after waking; whether it would have recovered isn't known.
- **The deadline doesn't help.** On Linux the 30-minute pass deadline counts only time awake, so neither run reached it. Platforms differ: Windows' clock may keep counting through sleep.

---

## 2. Who it's for

- Tommy, who leaves agents working while he is away or asleep.
- Agents that run `tj review` and wait for it, often with their turn ended.
- The merge gate, which a review that never ends leaves blocked on `pending`.

---

## 3. Goals

1. While a review runs, the computer doesn't idle-sleep, whether or not an agent's turn or a person is active, on Linux, macOS and Windows.
2. Sleep that someone asks for, such as the power menu, the sleep key or closing the lid, still happens at once.
3. A review the computer sleeps through anyway reaches its verdict, `success` or `failure`, after it wakes, with no one stopping or rerunning it. Time asleep never counts against a pass's deadline.
4. When TJ can't keep the computer awake, the terminal says so and why.

---

## 4. Non-goals

- Keeping the computer awake for agent turns or other work in general, which the keep-awake service in Tommy's dotfiles does today. See the [open questions](#9-open-questions).
- Changing the length of the pass deadline, or adding a time limit as the fix. Tommy, 11 Dec 2026: a time limit isn't the fix.
- Changing how Claude Code itself notices a dead connection.
- Codex, which `tj review` refuses as a reviewer today.

---

## 5. Constraints

- No root password and no prompt: a review runs unattended.
- TJ controls this through its own process, not through hooks or workarounds inside Claude Code ([principles](../../AGENTS.md#principles)).
- A review still runs where the computer offers no way to hold off sleep, such as CI, a container, or Linux without systemd-logind.
- The hold on sleep ends with the review, however it ends.

---

## 6. Done when

1. On Linux, macOS and Windows, while `tj review` runs, the system's list of sleep blockers names TJ and the review. That list is `systemd-inhibit --list`, `pmset -g assertions` and `powercfg /requests`.
2. Once the review ends, whether with a verdict, by Ctrl-C or with `tj` killed outright mid-pass, the entry is gone and the computer idle-sleeps again.
3. With the idle-sleep timer at 5 minutes and no agent turn or person active, a review that runs for at least 15 minutes finishes, and the computer stays awake until it does.
4. Pressing sleep during a review still puts the computer to sleep.
5. A review slept through for 40 minutes in its first pass, with the sleep key, ends in `success` or `failure`, not `error`, once the computer wakes, with no one rerunning it.
6. Where TJ can't hold off sleep, because the computer offers no way or refuses, the review runs as before and prints one line saying the computer may sleep, and why.
7. All local and CI checks pass.

---

## 7. Blast radius and proposed level

**Full.** It changes how TJ's review gate runs and adds to the Rust core's structure; the vision puts both [at least full](../../VISION.md#5-how-work-happens). `git revert` undoes it (B1). Agents and scripts that run `tj review` depend on its exit codes and comment, which stay as they are; only a warning line on standard error is new (B2). It writes no shared data (B3). It reaches the computer's power settings only while a review runs, and only to hold off idle sleep (B4). It changes no one's permissions (B5).

---

## 8. Links

- Item: [#492](https://github.com/tjentic/tjentic/issues/492). Incidents: the two stalls on [#374](https://github.com/tjentic/tjentic/pull/374).
- The review gate's [requirements](../review-gate/requirements.md) and [design](../review-gate/design.md), whose deadline this keeps.
- [Principles](../../AGENTS.md#principles): what changes how the agent runs is TJ's.
- Unattended work: [#394](https://github.com/tjentic/tjentic/issues/394).

---

## 9. Open questions

- [ ] Should TJ also keep the computer awake for its other unattended work, such as a managed session's turn and the background commands it waits on, and so replace the keep-awake service in Tommy's dotfiles? (owner: Tommy)
