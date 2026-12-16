# Requirements: a pull request is opened, made ready, approved and merged by TJ's rules

| Fact | Value |
| --- | --- |
| Status | Proposed, 16 Dec 2026 |
| Level | Full, proposed ([blast radius](#5-blast-radius-and-level)) |
| Items | [#40](https://github.com/tjentic/tjentic/issues/40), with [#192](https://github.com/tjentic/tjentic/issues/192) and [#333](https://github.com/tjentic/tjentic/issues/333) |
| Scope | Claude and Codex sessions, under both values of the `merge` setting |

### In 30 seconds

- TJ opens each pull request as a draft with its required parts, marks it ready once its exact head passed review, and is the only one that merges it.
- The repository's `merge` setting says who approves: TJ by itself under `"agents"`, and only the developer under `"people"`, the default.
- Agents hold the developer's `gh` sign-in, so GitHub's own rules must hold approving and merging. GitHub has no rule for marking ready ([Q1](#6-open-questions)).

---

## 1. The problem

| Evidence, December 2026 | What it shows |
| --- | --- |
| [#500](https://github.com/tjentic/tjentic/pull/500), [#504](https://github.com/tjentic/tjentic/pull/504) and [#507](https://github.com/tjentic/tjentic/pull/507) opened ready, before any review | Nothing ties ready to a review |
| #500 opened with no verification section, and #504 with no why | A description's parts depend on memory |
| [dotnet-standards#24](https://github.com/tommystandards/dotnet-standards/pull/24) and [plugin-template#52](https://github.com/tommystandards/plugin-template/pull/52) merged within two minutes of a review listing findings to fix in them | A passed status is taken as leave to merge |
| [#238](https://github.com/tjentic/tjentic/pull/238) and [#280](https://github.com/tjentic/tjentic/pull/280) merged before Tommy accepted their design changes | Under `"agents"`, nothing holds a pull request that waits on him |
| Tommy typed a `gh api` command by hand to pass a review on [#431](https://github.com/tjentic/tjentic/pull/431) | His approval has no command |

Today these rules are sentences an agent must remember: no code reads `merge`, no session refuses `gh pr ready` or `gh pr merge`, and `tj approve` doesn't exist.

**Who it's for:** the developer, asked only when a pull request needs nothing but them; agents, who get a refusal they can act on; and any repository TJ runs in, an employer's included.

---

## 2. Goals

| # | Goal |
| --- | --- |
| G1 | **Open.** TJ opens a pull request, always as a draft, only when its description has the required parts: why, what and verification, or the repository's own list. |
| G2 | **Ready.** TJ marks it ready once its review of the exact head, the newest commit, passed with nothing left for the author to fix, or the developer accepted the findings it handed over ([#308](https://github.com/tjentic/tjentic/issues/308)). |
| G3 | **Approve.** Under `"agents"` TJ approves by itself. Under `"people"` only the developer does, for that exact head and target branch, so a push or a new target needs a new approval. |
| G4 | **Merge.** TJ merges a ready, approved head once every check the target branch requires has passed. |
| G5 | **Hold.** Under `"agents"`, a pull request that waits on the developer's decision merges only once they approve it ([Q4](#6-open-questions)). |
| G6 | **No other route.** While a repository's rules on GitHub stand, nothing an agent runs gets a pull request approved or merged outside these rules, direct calls to GitHub included. |
| G7 | **Own rules.** TJ reads the rules from the target branch, so a pull request can't loosen its own. No setting means `"people"`. |
| G8 | **Plain to see.** A refusal names the rule and the next step, the developer is told when a pull request needs only them ([#490](https://github.com/tjentic/tjentic/issues/490)), and one command shows which rules GitHub holds and which only TJ does. |

```text
merge = "people"       # .tjentic/config.toml on the target branch
tj approve 512 514     # the developer, at a terminal
!tj approve 512        # the developer, typed in a session
```

---

## 3. Non-goals and constraints

**Non-goals:** what a review finds, rates or files, and which pull requests need none ([#308](https://github.com/tjentic/tjentic/issues/308), [#376](https://github.com/tjentic/tjentic/issues/376)); requiring requirements or a design before code; unattended work and batch branches ([#394](https://github.com/tjentic/tjentic/issues/394)); and limiting the developer, or a session TJ didn't start.

**Constraints:**

- The [vision](../../VISION.md#6-what-tj-never-does) holds: no hook into a client, no wrapper round `gh` or `git`, no bot identity for agents, no standard named. Only TJ's code uses TJ's GitHub App.
- A refusal inside a client stops a mistake, not a direct call to GitHub, so a rule counts as held only when that call fails too.
- On GitHub, authors can't approve their own pull request, a ruleset can require approvals and one named app's check, and no rule covers leaving draft.
- It works in any repository, in both clients, in subagents, on Linux and Windows. Where GitHub allows no ruleset, TJ never merges.

---

## 4. Done when

Each runs in a TJ session on a disposable repository, driven by an agent or a script standing in for one.

| # | Check | Goal |
| --- | --- | --- |
| 1 | A description missing a required part is refused, naming the part, and nothing is created. With every part, a draft opens. | G1 |
| 2 | Asking for ready is refused until the head's review passed with nothing to fix. Then TJ marks it ready unasked. | G2 |
| 3 | `"agents"`: a ready pull request merges at its reviewed head once its checks pass, with nothing typed. A held one waits for the developer. | G3, G4, G5 |
| 4 | `"people"` or no setting: it waits, and the developer is told, until they run `tj approve`. A later push or a new target branch needs a new approval. A pull request that sets `merge = "agents"` waits too. | G3, G4, G7, G8 |
| 5 | `tj approve` from an agent's shell, a GitHub review, a status, a label or a change to TJ's record approves nothing, and the developer is told. | G6 |
| 6 | `gh pr merge`, auto-merge, GitHub's merge API and a push to the target branch all fail for an unreviewed or unapproved head. | G6 |
| 7 | A pull request an agent makes ready before its review passed is a draft again within a minute ([Q1](#6-open-questions)). | G2, G6 |
| 8 | Each refusal names its rule and next step, and a rule removed on GitHub is reported to the developer. | G8 |
| 9 | All pass in both clients and a subagent of each, in a repository that selects no plugin. | All |

---

## 5. Blast radius and level

**Full.** It decides who may mark ready, approve and merge (control), and a revert undoes neither a merge nor a rule on GitHub (reversibility). It reaches every session and repository that uses TJ, and replaces the merge line in `AGENTS.md`.

**Links:** the core design's [review before ready](../core.md#7-open-questions) question, and the vision's [principles](../../VISION.md#3-principles) on mistakes TJ could prevent and on merge authority.

---

## 6. Open questions

- [ ] **Q1. How far must "an agent can't" go?** (owner: Tommy) *Recommendation:* GitHub's rules hold approving and merging. TJ puts an unreviewed ready back to draft and reports it, and reports a changed rule. Preventing those two would mean agents no longer hold your full sign-in.
- [ ] **Q2. Does `merge = "agents"` also let TJ approve?** (owner: Tommy) *Recommendation:* yes, one setting. The vision's "TJ never approves on your behalf" then holds under `"people"` only, and needs your dated change.
- [ ] **Q3. Can your approval stand in for a review?** (owner: Tommy) *Recommendation:* no. You approve a head whose review passed, or accept the findings one handed over.
- [ ] **Q4. Under `"agents"`, what makes a pull request wait for you?** (owner: Tommy) *Recommendation:* paths the repository's settings name, and a hold anyone can place that only your approval lifts.

Sources: the linked pull requests and issues, and GitHub's docs on [rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets) and [reviews](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/reviewing-proposed-changes-in-a-pull-request), read 12 Dec 2026. The code was read on 16 Dec 2026.
