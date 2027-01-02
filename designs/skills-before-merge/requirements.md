# Requirements: no file merges that its skills never reached

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full: it changes what the review gate lets merge |
| Item | [#1056](https://github.com/tjentic/tjentic/issues/1056) |
| Design | [The design](design.md) |

### In 30 seconds

- TJ gives an agent a skill's text before the agent writes a file the skill covers. That happens only inside a session TJ started, and only while TJ's hook works.
- Nothing checks it again before a merge, so a file can reach `main` from an agent that never had its skills.
- `tj review` will refuse a pull request while any file it changes has content that no agent holding those skills wrote, committed or checked.
- TJ gives the agent what it lacks at its push or its review, so work done inside a TJ session passes with no extra step.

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
    T->>T: Records that an agent holding those skills shipped this content of the file
    A->>T: Asks for the review of pull request 12
    T->>G: Reviews it and sets the review status, since every changed file has its record
    Note over T,G: A file with no such record stops the review before any status, so GitHub refuses the merge
```

```toml
# .tjentic/config.toml. "warn" is the default.
[gates.skills.unchecked]
mode = "refuse"
```

---

## 2. The problem, and who it's for

- An audit on 1 January 2027 matched 1,232 Rust edits to 55 merged pull requests. 1,218 were made while a skill that covers the file was absent, and no merged Rust edit had ever been checked against a Rust skill.
- The causes: sessions without the standards, sessions on old pins, skills lost when a conversation compacted, and sessions never restarted onto the gate.
- The gate that exists asks before a step, only in a session TJ started, and lets the call through whenever its hook fails.
- **For a repository's owner** who turns the new gate to `refuse`: what merges there was written or checked by an agent that had the skills.
- **For agents:** told at their push or review which skills they lack and which files to check.

---

## 3. Goals and non-goals

- A pull request can't merge while a file it changes has content that no agent holding every skill that applies to it wrote, committed or was told to check.
- An agent in a TJ session meets no new step for its own work, and a refusal says which files, what each lacks and what clears it.
- A fault in the check can never block the pull request that turns it down.

Not goals:

- **Proving an agent followed a skill.** The check shows its text reached the agent. The review still judges the code.
- **Skills that cover only a command or a moment,** which leave no trace in a pull request: [#1058](https://github.com/tjentic/tjentic/issues/1058).
- **Stopping forgery, or an agent turning the gate down.** Both need TJ's own GitHub App ([#192](https://github.com/tjentic/tjentic/issues/192)).
- **A skill's newest wording.** A skill counts by its name. The review applies the current text.

---

## 4. Constraints

- It works for Claude and Codex, in a terminal and in an app, in any repository, with any standards or none.
- It ships at `warn`: nothing is refused anywhere until a repository turns it to `refuse`.
- No ruleset changes, a refusal writes nothing on GitHub, and TJ's hook still never blocks a session by failing.
- A pull request made outside a TJ session waits until a TJ session checks it out once. Renovate's pin pull requests stay exempt from the review, as [the review gate's requirement 5](../review-gate/requirements.md#1-requirements) has them.

---

## 5. Done when

| # | Check |
| --- | --- |
| 1 | Where the gate is at `refuse`, `tj review` refuses a pull request before any status while a file it changes has content with no record, or whose record shows no agent that held every skill that applies |
| 2 | Each way this failed before ends in that refusal, and a test shows each: a session without the standards, a session on pins that lack a skill, a hook that failed, a file written in a way TJ couldn't read, skills lost when the main conversation compacted, and a session that never got the hook |
| 3 | An agent that pushes, or asks for the review of, a file it hasn't written or committed since the file was last recorded is stopped once and told which files to check against which skills, also when it has those skills |
| 4 | The refusal names each file, what it lacks and what clears it. In a TJ session, the agent gets the text of each missing skill before its push or its review goes ahead |
| 5 | A pull request whose files an agent holding the skills wrote and pushed passes with no extra step, also after `main` is merged into it |
| 6 | A pull request into the default branch that changes only the gate's setting is never held to it, by the hook or by the review. A test shows a check that wrongly stops everything turned down, the fault reverted and the check turned up again |
| 7 | It holds for Claude and Codex, in a terminal and in an app |

---

## 6. Blast radius and level

Full. It builds a refusal in `tj review`, a stop at two more of an agent's steps, and the records between them: small in size.

- **B1:** reverts cleanly, and the records are a folder TJ rebuilds. **B3:** no shared data.
- **B2, B4:** every session once `tj` updates itself, as a warning until a repository says otherwise.
- **B5:** yes. It changes what the review gate lets merge, which `personal:designs` holds to a full level.

---

## 7. Links

- [#1056](https://github.com/tjentic/tjentic/issues/1056), the item. [#815](https://github.com/tjentic/tjentic/pull/815), the gate before a step. [#1044](https://github.com/tjentic/tjentic/issues/1044), skills lost at a compaction. [#781](https://github.com/tjentic/tjentic/issues/781), on what TJ should force instead of asking.
- [The review gate's requirements](../review-gate/requirements.md), whose requirement 6 says merging is never blocked with no way to pass.

---

## 8. Open questions

- [ ] Whether these requirements and the [design](design.md)'s high-level design are accepted (owner: Tommy)

Sources: #1056 and its comments, #815, #1044 and #781, read 2 Jan 2027.
