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

- **Nothing kept the computer awake.** The keep-awake service on this machine holds sleep off only while an agent's turn is active, by design. The reviewer keeps no transcript, so the service can't see it.
- **Waking is slow.** A sleep kills open connections without telling the client. On 11 Dec 2026, with Claude Code 2.1.340, a reproduction silently stopped a `claude -p` request's connections. Claude Code retried on a new one after 3 minutes for its own request, and after 8 for a subagent's, as `/code-review` uses. With its `CLAUDE_STREAM_IDLE_TIMEOUT_MS` setting at 30 seconds, the subagent's request still took 5 minutes.
- **Real runs differ.** The #374 review that finished on 11 Dec, from 18:56 to 20:08, needed about 38 minutes awake against a 15-minute idle timer. It slept 35 minutes in its first pass, and that pass ended 6 minutes after waking. The 11 Dec stall, after a 5-hour sleep, was still waiting 10 minutes after waking.
- **The deadline ends it as `error`.** On Linux the 30-minute pass deadline counts only time awake. The 11 Dec pass had about 5 awake minutes left when it was stopped, so it would then have ended in `error`, blocking the merge until someone reran the review. Windows' clock may keep counting through sleep.

---

## 2. Who it's for

- Tommy, who leaves agents working while he is away or asleep.
- Agents that run `tj review` and wait for it, often with their turn ended.
- The merge gate, which a review that never ends leaves blocked on `pending`.

---

## 3. Goals

1. While a review runs, the computer doesn't idle-sleep, whether or not an agent's turn or a person is active. This holds on Linux where idle sleep honours systemd-logind's idle blocks, as KDE's and GNOME's do, and on Windows and macOS.
2. Sleep that someone asks for, such as the power menu, the sleep key or closing the lid, still happens at once.
3. A sleep never causes a stall or an `error`, at any point of a review: once the computer wakes, the review carries on to its verdict, `success` or `failure`, without a person or agent rerunning it. TJ may run a pass the computer slept through again by itself, with a fresh deadline.
4. When TJ can't keep the computer awake, the terminal says so and why.

---

## 4. Non-goals

- Keeping the computer awake for agent turns or other work in general, which the keep-awake service in Tommy's dotfiles does today. See the [open questions](#9-open-questions).
- Changing the length of the pass deadline, or adding a time limit as the fix. Tommy, 11 Dec 2026: a time limit isn't the fix.
- Changing Claude Code itself. A setting it offers, such as its stream idle timeout, is TJ's to use.
- Codex, which `tj review` refuses as a reviewer today.

---

## 5. Constraints

- No root password and no prompt: a review runs unattended.
- TJ controls this through its own process, not through hooks or workarounds inside Claude Code ([principles](../../AGENTS.md#principles)).
- A review still runs where the computer offers no way to hold off sleep, such as CI, a container, or Linux without systemd-logind.
- The hold on sleep ends with the review, however it ends.

---

## 6. Done when

Tommy checks cases 1 to 6 on his Linux machine. CI checks case 1 on Linux and Windows; Windows' `powercfg /requests` needs an administrator, as CI's runners are. No one can check macOS yet, so its cases are recorded as not verified.

1. While `tj review` runs, the system's list of sleep blockers names TJ and the review: `systemd-inhibit --list`, `powercfg /requests` or `pmset -g assertions`.
2. Once the review ends, whether with a verdict, by Ctrl-C or with `tj` killed outright mid-pass, the entry is gone and the computer idle-sleeps again.
3. With the idle-sleep timer at 5 minutes and no agent turn or person active, a review that runs for at least 15 minutes finishes, and the computer stays awake until it does.
4. During a review, the power menu, the sleep key and closing the lid each still put the computer to sleep at once.
5. A review the computer sleeps through for at least an hour, put to sleep late in its first pass, ends in `success` or `failure`, not `error`, with no one rerunning it, and its reviewer is working again within 2 minutes of waking.
6. Where TJ can't hold off sleep, because the computer offers no way or refuses, the review runs as before and prints one line saying the computer may sleep, and why.
7. All local and CI checks pass.

---

## 7. Blast radius and proposed level

**Full.** It changes how TJ's review gate runs and adds to the Rust core's structure; the vision puts both [at least full](../../VISION.md#5-how-work-happens).

- B1: `git revert` undoes it.
- B2: agents and scripts that run `tj review` depend on its exit codes and comment, which stay as they are. Only a warning line on standard error is new.
- B3: it writes no shared data.
- B4: it reaches the computer's power settings only while a review runs, and only to hold off idle sleep.
- B5: it changes no one's permissions.

---

## 8. Links

- Item: [#492](https://github.com/tjentic/tjentic/issues/492). Incidents: the two stalls on [#374](https://github.com/tjentic/tjentic/pull/374).
- The review gate's [requirements](../review-gate/requirements.md) and [design](../review-gate/design.md), whose deadline this keeps.
- [Principles](../../AGENTS.md#principles): what changes how the agent runs is TJ's.
- Unattended work: [#394](https://github.com/tjentic/tjentic/issues/394).

---

## 9. Open questions

- [ ] Should TJ also keep the computer awake for its other unattended work, such as a managed session's turn and the background commands it waits on, and so replace the keep-awake service in Tommy's dotfiles? (owner: Tommy)
