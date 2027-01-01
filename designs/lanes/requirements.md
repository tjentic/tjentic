# Requirements: lanes that TJ's code runs

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 25 Dec 2026, with his two additions the same day: one way to restart ([goal 9](#3-goals)) and `tj fork` ([goal 10](#3-goals)). Built 31 Dec 2026, in [#755](https://github.com/tjentic/tjentic/pull/755) and [#1035](https://github.com/tjentic/tjentic/pull/1035) |
| Level | Full, accepted with this page ([blast radius](#7-blast-radius-and-level)) |
| Work item | [#703](https://github.com/tjentic/tjentic/issues/703). It also answers [#604](https://github.com/tjentic/tjentic/issues/604) and [#705](https://github.com/tjentic/tjentic/issues/705). [#346](https://github.com/tjentic/tjentic/issues/346) stays open: TJ can't tell from a description that work changes the structure of critical code, so only the named skill holds that floor. |
| Design | [Lanes that TJ's code runs: design](./design.md) |
| The rule | TJ's code decides when work is judged: when a session takes an item, at an item's next stage, at a subagent and at a new tab. The agent judges where the work runs and its lane, from the skill the repository names, and TJ acts on the answer. Accepted by Tommy, 25 Dec 2026. |
| Builds on | Tommy's decisions of 30 Nov 2026, [D2 and D6](../core.md#decisions-before-building), and the core design's [lanes and delegation](../core.md#35-lanes-and-delegation) |

### In 30 seconds

- TJ gets one command, `tj lane` for now. For a piece of work it settles two things: where the work runs (this conversation, a subagent or a new tab) and its lane, the capability it needs, which TJ turns into a model and effort.
- The agent that has the work judges both, from the skill the repository names. TJ's code decides when that happens, puts the skill in front of the agent and acts on the answer.
- TJ's code runs it at four moments: a session takes a work item, an item moves to its next stage, an agent asks for a subagent, and work goes to a new tab.
- A subagent or a new tab starts with only its task or, with `tj fork`, as a copy of the conversation.
- No agent names a model. In a TJ session the clients' own subagent tools are off, so TJ's is the only way to start one.

---

## 1. What happens

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent has new work, such as<br>three long issues to read or a<br>design you accepted to build"])
    judge["TJ, the program running the<br>agent, shows it your project's<br>rules for choosing who does<br>the work and how capable a<br>model the work needs"]
    place{"Who does the agent<br>choose to do the work?"}
    own{"Does the work need a<br>different model from the<br>one the agent runs on?"}
    subagent("TJ starts a subagent on<br>the model the work needs,<br>either new or as a copy of<br>this conversation, and it<br>reports back to the agent")
    tab("TJ opens a new terminal tab<br>on the model the work needs,<br>either new or as a copy of<br>this conversation, where you<br>follow the job yourself")
    move("TJ restarts the same<br>conversation, with<br>its history, on the<br>model the work needs")
    stay("The agent carries on")

    start --> judge
    judge --> place
    place -->|"itself"| own
    place -->|"a subagent, for part<br>of the same job"| subagent
    place -->|"a new tab, for<br>a separate job"| tab
    own -->|"yes"| move
    own -->|"no"| stay
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "An agent has new work, such as three long issues to read or a design you accepted to build", then = "judge" }
steps.judge = { text = "TJ, the program running the agent, shows it your project's rules for choosing who does the work and how capable a model the work needs", then = "place" }
questions.place = { text = "Who does the agent choose to do the work?", answers = { "itself" = "own", "a subagent, for part of the same job" = "subagent", "a new tab, for a separate job" = "tab" } }
questions.own = { text = "Does the work need a different model from the one the agent runs on?", answers = { yes = "move", no = "stay" } }
outcomes.stay = { text = "The agent carries on" }
outcomes.move = { text = "TJ restarts the same conversation, with its history, on the model the work needs" }
outcomes.subagent = { text = "TJ starts a subagent on the model the work needs, either new or as a copy of this conversation, and it reports back to the agent" }
outcomes.tab = { text = "TJ opens a new terminal tab on the model the work needs, either new or as a copy of this conversation, where you follow the job yourself" }
```

</details>

A subagent or a new tab can start in two ways:

| | With only its task | As a copy of this conversation: `tj fork` |
| --- | --- | --- |
| **Subagent** | Read three long issues | Try an idea that rests on everything said so far, and report back |
| **New tab** | Fix an unrelated bug | A side topic that grew out of this conversation, as #703 grew out of #497's |

What an agent calls, and what you see:

```json
{"tool": "lane", "arguments": {"work": "Read #497, #604 and #346 and list what each decides"}}
{"tool": "lane", "arguments": {"judgement": "3f0c…", "place": "agents:l6",
 "reason": "inventory of three issues"}}
```

```text
Started agents:l6 on Sonnet, low: subagent 3f0c…. Go on with your own work, or call `wait` with it …
```

What a repository sets:

```toml
# .tjentic/config.toml
[lanes]
skill = "agent:lanes"
```

---

## 2. The problem

- **24 Dec 2026.** One handoff gave a single session the design of #497, its build and its merge at L1. It read long issues on the most capable model and reached the usage limit before any design was written ([#703](https://github.com/tjentic/tjentic/issues/703)).
- **19 Dec 2026.** A session on a weaker model, with a full context, was about to write a full design itself. It used an L1 subagent only when Tommy asked ([#604](https://github.com/tjentic/tjentic/issues/604)).
- **1 Dec 2026.** A session rated a check L4, then sent it to a subagent already running at L1. Another subagent started its own reviewer from its shell, on the client's default model ([plan](../../plans/migration/PLAN.md#core-rebuild)).
- **24 Dec 2026.** #703 grew out of the session designing #497 and needed what it knew. A new tab would have started cold, so it stayed and filled that session's context. Tommy: "We really should have forked this" ([#705](https://github.com/tjentic/tjentic/issues/705)).
- **Why.** A lane is judged once, for a whole session, by whichever agent delegates, and only if it delegates and remembers the rule. Nothing judges again when the work changes kind.
- **Tested 24 Dec 2026.** In a TJ session each client's own subagent tool is still on, and it takes a model from the agent.

Tommy, 24 Dec 2026, on the lanes skill: "it's non-deterministic and it's not reliable enough. TJentic should have some sort of deterministic integration."

**Who it's for:** Tommy, whose usage a wrong lane spends, and anyone who uses TJ, in any repository, with either client and any standards or none.

---

## 3. Goals

1. **It always runs.** At each of the four moments TJ's code asks for the judgement before the work starts. Nobody has to remember it, and the work doesn't start without it.
2. **The agent judges, from the named skill.** TJ puts the skill's text in front of the agent that has the work, at that moment. The agent answers where the work runs, its lane and why. Tommy, 24 Dec 2026: "Surely the agent does, based on the skill."
3. **Three places.** The answer is this conversation, a subagent or a new tab. Tommy, 24 Dec 2026: related work for the same item is a subagent, and separate work, with its own delivery and its own back-and-forth with him, is a new tab.
4. **TJ's code acts on it.** It starts the subagent or the tab on the lane's model and effort. Work that stays in the conversation on another lane moves that conversation to the lane's model and effort before its next turn, in the same tab with its history.
5. **One stage, one judgement.** A judgement covers one stage of an item, such as its design. At the next stage, such as its build, TJ asks again, and the build stays in the item's tab.
6. **No agent names a model,** and no agent starts a subagent or a tab except through TJ.
7. **You can see it.** Each judgement is saved and shown wherever the work appears: the work, where it runs, its lane, model, effort and reason. A subagent is named by its lane, `agents:l1` to `agents:l6`. Tommy, 25 Dec 2026: "it should read like agents:l1 agents:l2 etc", because they are "simply lanes".
8. **It works anywhere.** Both clients, any repository. Where a repository names no skill, TJ uses its own plain description of the lanes and the three places.
9. **One way to restart.** A person or an agent restarts a session with one command, and everything in TJ that restarts one uses the same code: same conversation, same tab, between turns, with the skills as they are now. Tommy, 25 Dec 2026: if restarting is "a canonical part" of TJentic, "surely we should have a tj restart" command.
10. **Work can take the conversation with it.** An agent with a reason to, or a person, forks a conversation: a copy of it does the work, in a new tab or as a subagent, on the work's own lane. The original carries on, unchanged, and keeps its work item. Tommy, 25 Dec 2026: "we should have the command tj fork".

---

## 4. Non-goals

- **TJ's code, or a separate model run, judging the lane.** Considered and dropped: Tommy decided the agent judges.
- **Stopping work an agent quietly does itself,** such as long reading, or an item another session gave it and it starts without asking (accepted by Tommy, 25 Dec 2026). TJ can count what each turn spent, but can't refuse a call before it runs without code inside the client ([decided](#8-open-questions)).
- **Stopping an agent in the turn that judged the work.** TJ moves the conversation when that turn ends, and never ends a client mid-turn.
- **Deciding when a design is accepted.** That moment belongs to `tj design` ([#497](https://github.com/tjentic/tjentic/issues/497)). This gives it the judgement to run there.
- **Closing every way round.** An agent can still start a client from its shell through a script, and can describe work so as to get the lane it wants. Each such way is recorded, not hidden ([done when 10](#6-done-when)).
- **Which model a lane uses.** That table stays yours.
- **Forking to get away from a full context.** The copy is just as full. A full conversation is summarised in its own tab, as today.
- **Bringing a copy back into its original.** A subagent reports back. A tab doesn't.

---

## 5. Constraints

- TJ controls each client from outside and runs it unmodified. Code inside a client is the last resort, and none is planned here.
- An item's work stays in its tab, with one owning session.
- The lane table stays in your own settings. The repository names the skill, and TJ reads that name from the default branch, so a session can't swap its own judge.
- It works in any terminal, and in an app that runs the agent through TJ, such as T3 Code.
- It works on Linux, macOS and Windows, and in a repository with no `.tjentic/` folder.
- What each client allows was tested on 24 Dec 2026 at the versions `clients.toml` pins, on macOS. The design states each result and what was not tested.

---

## 6. Done when

| # | Check | Goal |
| --- | --- | --- |
| 1 | In a `tj claude` and a `tj codex` session, a subagent asked for through TJ runs on the judged lane's model and effort, also when its task asks for another model | 4, 6 |
| 2 | Neither session offers the client's own subagent tool, and a call to it fails | 6 |
| 3 | Asking TJ for a subagent, a tab or a work item without a judgement returns the named skill's text and starts nothing. The same request with a place, a lane and a reason starts it | 1, 2 |
| 4 | With a skill named in the repository's settings, the text is that skill's at its pin. With none, or with no `.tjentic/` folder, it is TJ's own | 2, 8 |
| 5 | Work judged for this conversation at another lane: the conversation's next turn runs on that lane's model and effort, in the same tab, with its history | 4 |
| 6 | #703's case: a session started at L1 for a design is asked to judge the build when the design is accepted, and once the turn that judged it ends, the build runs on its own lane's model | 5 |
| 7 | #604's case: a session that takes a design judged at a more capable lane than its own is moved to that lane before its next turn | 1, 4 |
| 8 | An agent's `tj handoff` without a judgement offers nothing and returns the skill's text. With one it works as today, and a person's is unchanged | 1 |
| 9 | `tj lane` lists each judgement with its work, place, lane, model, effort and reason, and what each session's own turns spent | 7 |
| 10 | Each way round that a client leaves open is a work item naming the client, its version and the case that would close it | 6 |
| 11 | `tj restart` restarts a session between turns, in the same tab with its history, and loads a skill merged since it started. A change of lane goes through the same code | 9 |
| 12 | `tj fork`, run by an agent in the middle of its turn, opens a tab that knows what the conversation knew, on the judged lane's model. The original finishes its turn, never sees the copy's work and still owns its item. The copy can own an item of its own, never the original's | 10 |
| 13 | The same as a subagent: the copy does the one task it was given and reports back | 10 |

Check 6 is certain once `tj design` supplies the moment a design is accepted. Until then it holds when the agent or a person runs the command at that point.

---

## 7. Blast radius and level

Full. It adds a command, a tool every session uses and a setting (B2). It reaches every TJ session (B4). It changes what agents may start, by switching off the clients' own subagent tools (B5). It keeps each judgement in TJ's store, so `git revert` alone doesn't undo it (B1).

---

## 8. Open questions

None. Tommy decided these on 25 Dec 2026, each as recommended, before `tj fork` was added:

- [x] **When work is judged,** the rule at the top of this page. D2 stands: the agent states the lane.
- [x] **Work an agent does itself** is counted and shown. No code goes inside a client to stop it.
- [x] **Builds on Opus.** L4 is Opus in his own settings, not in TJ's default.
- [x] **The name** is `tj lane`, and it is built before `tj design`.

Sources, read 24 Dec 2026: the [core design](../core.md), the [migration plan](../../plans/migration/PLAN.md), work items #703, #604, #346 and #497, Tommy's words of 24 Dec 2026 recorded on [#703](https://github.com/tjentic/tjentic/issues/703), and tests of Claude Code 2.1.332 and Codex 0.172.0 against a fake model.
