# Requirements: no file merges that its skills never reached

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full: it changes what the review gate lets merge |
| Item | [#1056](https://github.com/tjentic/tjentic/issues/1056) |
| Design | [The design](design.md) |

### In 30 seconds

- A skill can say which files it covers, and TJ gives an agent its text before the agent writes such a file. That happens only inside a session TJ started, and only while TJ's hook works.
- Nothing checks it again before a merge, so a file can reach `main` from an agent that never had the skills that cover it.
- `tj review` will refuse a pull request while any file it changes has content that no agent holding those skills sent on.
- TJ gives the agent the missing skills at its push or its review, so work done inside a TJ session passes with no extra step.

---

## 1. What takes part

```mermaid
sequenceDiagram
    participant A as An agent, in a session TJ started
    participant T as TJ
    participant G as GitHub
    A->>T: Is about to push a branch that changes src/report.rs
    T-->>A: Stops the push once, with the text of each Rust skill the agent hasn't had
    A->>T: Checks the file against them, then pushes again
    T->>T: Records that an agent holding those skills sent on this content of the file
    A->>T: Asks for the review of pull request 12
    T->>G: Reviews it and sets the review status, since every changed file has its record
    Note over T,G: A file with no such record stops the review before any status, so GitHub refuses the merge
```

---

## 2. The problem

- An audit on 1 January 2027 matched 1,232 Rust edits to 55 merged pull requests. 1,218 were made while at least one skill that covers the file was absent, and the gate had never checked a merged Rust edit against a Rust skill.
- The causes: sessions started without the standards, sessions on old pins, skills nobody opened, skills lost when a conversation compacted, and sessions never restarted onto the gate.
- The gate that exists asks before a step and lets the call through whenever its hook fails. Only a session TJ started, with that hook, is asked at all.
- Tommy asked on 1 January 2027 for a check that is deterministic, that catches this before it happens, and that fixes it for good.

---

## 3. Who it's for

- **Tommy and any repository owner who sets the gate to `refuse`:** what merges there was written or checked by an agent that had the skills.
- **Agents:** told at their push or review which skills they lack, with the text, and never left guessing why a review was refused.

---

## 4. Goals

- A pull request can't merge while one of its files was last written or checked by no agent that had every skill covering it.
- An agent working inside a TJ session meets no new step: the skills arrive before its push.
- A refusal says which files, which skills and what clears it.
- A fault in the check can never block the pull request that fixes it.

---

## 5. Non-goals

- **Proving an agent followed a skill.** The check shows the text reached the agent. The review still reads the code against the conventions.
- **Skills that cover no file.** 34 of the 91 selected name none, and a skill that covers only a command leaves no trace in a pull request. [#1058](https://github.com/tjentic/tjentic/issues/1058) has them.
- **Stopping forgery.** An agent's shell holds the same GitHub login that sets the review status, until TJ has its own GitHub App ([#192](https://github.com/tjentic/tjentic/issues/192)).
- **Holding an agent to a skill's newest wording.** A skill counts by its name. The review applies the current text.

---

## 6. Constraints

- It works for Claude and Codex, in a terminal and in an app, and in any repository, with any standards or none.
- No new setting and no change to a ruleset: `review` is already a required check, and the gate already has its mode.
- TJ's hook still can't block a session by failing. What is fail-closed is the review.
- A refusal writes nothing on GitHub.
- Renovate's pin pull requests stay exempt from the review, as [the review gate's requirement 5](../review-gate/requirements.md#1-requirements) has them.

---

## 7. Done when

| # | Check |
| --- | --- |
| 1 | Where the base branch sets `[gates.skills.unread]` to `refuse`, `tj review` refuses a pull request before any status while a file it changes has content that no session TJ started sent on, or that was sent on only by agents lacking a skill that covers the file |
| 2 | Each way this failed before is refused, and a test shows each: a session without the standards, a session on pins older than a skill's cover of the file, a hook that failed, a file written in a way TJ couldn't read, skills lost at a compaction, and a session that never got the hook |
| 3 | The refusal names each file and what it lacks, and says what clears it. In a session TJ started, the agent gets the text of each missing skill before its push or its review goes ahead |
| 4 | A pull request whose files an agent holding the skills pushed passes with no extra step, also after `main` is merged into it |
| 5 | A build of the branch that fixes a fault in the check reviews its own pull request, and a test shows it |
| 6 | It holds for Claude and Codex, in a terminal and in an app |

---

## 8. Blast radius and level

Full. It builds a refusal in `tj review`, two more steps the gate asks about, and the records between them: two behaviours and a small folder of records, so small in size.

| Factor | Answer |
| --- | --- |
| B1, reverts cleanly | Yes: the records are a folder TJ can rebuild |
| B2, dependents | Every session and pull request in a repository that sets the gate to `refuse` |
| B3, shared data | None |
| B4, reach | Every session, once `tj` updates itself |
| B5, control | Yes: it changes what the review gate lets merge, which `personal:designs` holds to a full level |

---

## 9. Links

- [#1056](https://github.com/tjentic/tjentic/issues/1056), the item, with the candidate approach this started from.
- [#815](https://github.com/tjentic/tjentic/pull/815), the gate before a step, and [#1044](https://github.com/tjentic/tjentic/issues/1044), skills lost at a compaction.
- [The review gate's requirements](../review-gate/requirements.md), whose requirement 6 says merging is never blocked with no way to pass.
- [#781](https://github.com/tjentic/tjentic/issues/781), on what TJ should force instead of asking.

---

## 10. Open questions

- [ ] Whether these requirements and the [design](design.md)'s high-level design are accepted (owner: Tommy)

Sources: #1056 and its comments, #815, #1044 and #781, read 2 Jan 2027.
