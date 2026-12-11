# A review the computer sleeps through: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed, awaiting Tommy's acceptance |
| Item | [#492](https://github.com/tjentic/tjentic/issues/492) |
| Design | Not drafted: at level full, it follows these requirements' acceptance |

### In 30 seconds

- The two `tj review` runs that "stalled" for 23 hours and for almost 6 were not stuck while the computer was on. The computer went to sleep about 15 minutes into each review and slept for most of the time.
- Each time, the agent that ran the review had ended its turn to wait for it, so nothing told the computer that work was running.
- After the computer wakes, Claude Code takes minutes to notice that its connection died during the sleep. In a reproduction it then carried on. Both runs were stopped soon after waking.
- TJ should keep the computer from sleeping on its own while a review runs.
- Proposed level: full, because it changes TJ's review gate and adds to the structure of the Rust core.

---

## 1. The problem

`tj review 374 --host claude` stalled twice: on 10 Dec 2026 for 23 hours, and on 11 Dec 2026 for almost 6. Each time the reviewer, `claude -p /code-review`, sat in `epoll_wait` with open sockets and seconds of CPU. The last review of the same pull request that finished, on 11 Dec, needed about 38 minutes awake: about 25 for its first pass and 13 for its second.

The system journal shows the computer asleep for nearly all of both stalls:

| Event | 10 Dec review | 11 Dec review |
| --- | --- | --- |
| The agent's turn ends, so the agent keep-awake service allows idle sleep | 13:54:33 | 13:08:30 |
| The review starts its reviewer | 13:54:34 | 13:08:33 |
| The computer sleeps after 15 idle minutes | 14:09:34 | 13:23:30 |
| It wakes | 13:07:04 on 11 Dec, after a 5-minute wake at 14:14 | 18:45:49 |
| The stalled reviewer is found and stopped | about 13:08 | 18:55:41, still idle |
| Time awake while the review ran | about 16 minutes | about 25 minutes |

Two things went wrong:

1. **Nothing kept the computer awake.** The agent ran `tj review` in the background and ended its turn to wait. The keep-awake service on this machine holds sleep off only while an agent's turn is active, by design, and the reviewer itself keeps no transcript, so it is invisible to that service. A review of #374 needs far longer than the 15-minute idle timer.
2. **Waking up is slow.** The reviewer's connections to Anthropic's API died during the sleep without it being told. On 11 Dec it was still waiting 10 minutes after the computer woke, when it was stopped; on 10 Dec it was stopped a minute after waking. A reproduction on 11 Dec 2026, with Claude Code 2.1.340, made a `claude -p` request's open connections silently stop carrying data, as a sleep leaves them. Claude Code noticed and retried on a new connection after 3 minutes for its own request, and after 8 minutes when the request was a subagent's, as `/code-review`'s is. So the reproduced reviewer recovered by itself, slowly, and so did a real one: the review of #374 that finished on 11 Dec slept for 35 minutes during its first pass, and that pass ended about 6 minutes after the computer woke. Whether the 11 Dec run would have, past its 10 minutes, isn't known. Either way, the hours were the computer asleep, not the reviewer stuck.

TJ's 30-minute deadline for a pass didn't stop either run, because it counts only time the computer is awake.

---

## 2. Who it's for

- Tommy, who leaves agents working while he is away or asleep, and finds their reviews stalled hours later.
- Agents that run `tj review` and wait for it, often in the background with their turn ended.
- The merge gate: a review that never ends leaves `pending` on the head, which blocks the merge.

---

## 3. Goals

- While a review runs, the computer doesn't go to sleep on its own for being idle, whether or not an agent's turn or a person is active.
- Sleep that someone asks for, such as the power menu, the sleep key or closing the lid, still happens at once.
- A review the computer sleeps through anyway, because someone asked it to sleep, carries on to a result once the computer wakes.
- The terminal says when TJ couldn't keep the computer awake, so a stall that follows is explained.

---

## 4. Non-goals

- Keeping the computer awake for agent turns or other background work in general. The keep-awake service in Tommy's dotfiles does that today. Whether TJ takes that over is an open question below, not part of this change.
- Changing the 30-minute deadline for a pass, or adding a time limit in its place. Tommy, 11 Dec 2026: a time limit isn't the fix.
- Making Claude Code notice a dead connection sooner. That is Anthropic's to change.
- Codex, which `tj review` refuses as a reviewer today.

---

## 5. Constraints

- No root password and no prompt: a review runs unattended.
- TJ controls this through its own process, not through hooks or other workarounds inside Claude Code ([principles](../../AGENTS.md#principles)).
- The review still runs where the computer offers no way to hold off sleep, such as in CI or a container, and on macOS and Windows, which TJ supports.
- Whatever holds sleep off ends with the review, however it ends, including Ctrl-C and a killed `tj`.

---

## 6. Done when

1. While `tj review` runs, the system's list of sleep inhibitors names TJ and the review, and once the review ends, whatever its result, the entry is gone.
2. With the idle-sleep timer set to 5 minutes and no agent turn or person active, a review of a pull request the size of #374 finishes, and the computer stays awake until it does.
3. Pressing sleep during a review still puts the computer to sleep.
4. A review the computer sleeps through, through the sleep key, reaches a result once the computer wakes, with no one stopping or rerunning it.
5. Where the computer offers no way to hold off sleep, the review runs as before and prints one line saying the computer may sleep during it.
6. All local and CI checks pass.

---

## 7. Blast radius and proposed level

**Full.** It changes how TJ's review gate runs and adds to the structure of the Rust core; the vision puts both [at least full](../../VISION.md#5-how-work-happens). It is otherwise a two-way door: `git revert` undoes it (B1), it writes no shared data (B3), and it changes no one's permissions (B5). It reaches the computer's power settings only while a review runs (B4), and only to hold off idle sleep.

---

## 8. Links

- Item: [#492](https://github.com/tjentic/tjentic/issues/492).
- The review gate's [requirements](../review-gate/requirements.md) and [design](../review-gate/design.md), whose deadline and stopping rules this leaves as they are.
- Vision: [what TJ owns](../../VISION.md), "anything that changes or enhances how the agent runs is part of TJentic" ([principles](../../AGENTS.md#principles)).
- Unattended work: [#394](https://github.com/tjentic/tjentic/issues/394).

---

## 9. Open questions

| Question | Who answers |
| --- | --- |
| Should TJ also keep the computer awake for its other unattended work, such as a managed session's turn and the background commands it waits on, and so replace the keep-awake service in Tommy's dotfiles? | Tommy |
| Should TJ report Claude Code's slow recovery from a dead connection to Anthropic, or is recovery within minutes of waking good enough? | Tommy |
