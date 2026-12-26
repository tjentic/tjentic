# Requirements: TJ opens, readies, approves and merges pull requests

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Level | Full, proposed ([blast radius](#5-blast-radius-and-level)) |
| Items | [#40](https://github.com/tjentic/tjentic/issues/40), with [#192](https://github.com/tjentic/tjentic/issues/192) and [#333](https://github.com/tjentic/tjentic/issues/333) |
| Answers | The core design's [review before ready](../core.md#7-open-questions) question, before [step 3](../core.md#63-step-3-codex-driver-and-relay) |

### In 30 seconds

- TJ opens each pull request as a draft, marks it ready once its exact head passed `tj review`, and is the only way an agent gets it merged.
- The repository's `merge` setting says who lets it merge: TJ under `"agents"`, and only you under `"people"`, the default, with `tj approve`.
- GitHub's own rules hold approving and merging, because agents use your `gh` sign-in. GitHub has no rule for marking ready, so TJ undoes that one ([Q1](#6-open-questions)).

---

## 1. The problem

```mermaid
stateDiagram-v2
    [*] --> Draft: TJ opens it, every part present
    Draft --> Ready: tj review passed at this head
    Ready --> Approved: "people", you run tj approve
    Ready --> Merged: "agents", required checks pass
    Approved --> Merged: required checks pass
    Merged --> [*]
    note right of Approved: a new push or target branch needs a new review and approval
```

This is the path every pull request takes. Today nothing enforces any of it: no code reads `merge`, nothing refuses `gh pr ready` or `gh pr merge`, and `tj approve` doesn't exist.

| Evidence, December 2026 | What it shows |
| --- | --- |
| [#500](https://github.com/tjentic/tjentic/pull/500), [#504](https://github.com/tjentic/tjentic/pull/504) and [#507](https://github.com/tjentic/tjentic/pull/507) opened ready, before any review | Nothing ties ready to a review |
| #500 opened with no verification section, and #504 with no why | A description's parts depend on memory |
| [dotnet#24](https://github.com/tommystandards/dotnet/pull/24) and [plugin-template#52](https://github.com/tommystandards/plugin-template/pull/52) merged within two minutes of a review listing findings to fix in them | A passed status is taken as leave to merge |
| [#238](https://github.com/tjentic/tjentic/pull/238) and [#280](https://github.com/tjentic/tjentic/pull/280) merged before Tommy accepted their design changes | Under `"agents"`, nothing holds a pull request that waits on him |
| Tommy passed a review on [#431](https://github.com/tjentic/tjentic/pull/431) by typing a `gh api` call | His approval has no command |

**Who it's for:** you, asked only when a pull request needs nothing but you; agents, who get a refusal they can act on; and any repository TJ runs in, an employer's included.

---

## 2. Goals

| # | Goal |
| --- | --- |
| G1 | **Open.** TJ opens a pull request only as a draft, and only when its description has the required parts: why, what and verification, or the repository's own list. |
| G2 | **Ready.** TJ marks it ready once `tj review` of its exact head passed with nothing left for the author to fix, or you settled the findings `tj review` handed over to you. |
| G3 | **Approve.** Under `"people"` only you approve, for that exact head and target branch, so a push or a new target needs a new approval. Under `"agents"`, whether anything approves is [Q2](#6-open-questions). |
| G4 | **Merge.** TJ merges a ready head, approved where G3 needs it, once every check the target branch requires has passed. |
| G5 | **Hold.** Under `"agents"`, a pull request that waits on your decision merges only once you approve it ([Q4](#6-open-questions)). |
| G6 | **No other route.** While the repository's rules on GitHub stand, nothing an agent runs gets a pull request approved or merged outside these rules, direct calls to GitHub included. |
| G7 | **Its own rules can't loosen.** TJ reads `merge` from the target branch, so a pull request that changes it is judged by the old value. No setting means `"people"`. |
| G8 | **Plain to see.** A refusal names the rule and the next step, you are told when a pull request needs only you ([#490](https://github.com/tjentic/tjentic/issues/490)), and one command shows which rules GitHub holds and which only TJ does. |

```text
merge = "people"       # .tjentic/config.toml on the target branch
tj approve 512 514     # you, at a terminal
```

---

## 3. Non-goals and constraints

**Non-goals:**

- What a review finds, and when it hands findings over; the [review docs](../../docs/workflows/README.md#re-reviews) say how that works now.
- Pin pull requests ([#376](https://github.com/tjentic/tjentic/issues/376), [#614](https://github.com/tjentic/tjentic/pull/614)), and Renovate's updates, which post their own `review` and merge on GitHub's auto-merge since [renovate-config#25](https://github.com/tommystandards/renovate-config/pull/25).
- Unattended work and batch branches ([#394](https://github.com/tjentic/tjentic/issues/394)), and what work may start ([priority requirements](../priority/requirements.md)).
- Limiting you, or a session TJ didn't start.

**Constraints:**

- The [vision](../../VISION.md#6-what-tj-never-does) holds: no hook into a client, no wrapper round `gh` or `git`, no bot identity for agents, and TJ never approves on your behalf. Only TJ's code uses TJ's GitHub App, for checks it verified and approvals you give.
- A refusal inside a client stops a mistake, not a direct call to GitHub, so a rule counts as held only when that call fails too.
- On GitHub, authors can't approve their own pull request, a ruleset can require approvals and one named app's check, and no rule covers leaving draft.
- It works in any repository, in both clients and their subagents, on Linux and Windows. Where GitHub allows no ruleset, TJ never merges.

---

## 4. Done when

Each runs in a TJ session on a disposable repository, driven by an agent or a script standing in for one.

| # | Check | Goal |
| --- | --- | --- |
| 1 | A description missing a required part is refused, naming the part, and nothing is created. With every part, a draft opens. | G1 |
| 2 | Asking for ready is refused until the head's review passed with nothing to fix. Then TJ marks it ready unasked. | G2 |
| 3 | `"agents"`: a ready pull request merges at its reviewed head once its checks pass, with nothing typed. A held one waits for you. | G3, G4, G5 |
| 4 | `"people"` or no setting: it waits, and you are told, until you run `tj approve`. A later push or a new target branch needs a new approval. A pull request that sets `merge = "agents"` waits too. | G3, G4, G7, G8 |
| 5 | `tj approve` from an agent's shell, a GitHub review, a status, a label or a change to TJ's record approves nothing, and you are told. | G6 |
| 6 | `gh pr merge`, auto-merge, GitHub's merge API and a push to the target branch all fail for an unreviewed or unapproved head. | G6 |
| 7 | A pull request an agent makes ready before its review passed is a draft again within a minute ([Q1](#6-open-questions)). | G2, G6 |
| 8 | Each refusal names its rule and next step, and a rule removed on GitHub is reported to you. | G8 |
| 9 | All pass in both clients and a subagent of each, in a repository that selects no plugin. | All |

---

## 5. Blast radius and level

**Full.** It decides who may mark ready, approve and merge (control), and a revert undoes neither a merge nor a rule on GitHub (reversibility). It reaches every session and repository that uses TJ, and replaces the merge principle in [`AGENTS.md`](../../AGENTS.md#principles), which stays until `tj approve` and TJ's merging ship.

**Serves:** the vision's [principles](../../VISION.md#3-principles) that a mistake TJ could prevent is TJ's to fix, and that agents merge only where the repository grants it.

---

## 6. Open questions

- [ ] **Q1. How far must "an agent can't" go?** (owner: Tommy) *Recommendation:* GitHub's rulesets hold approving and merging: the target branch requires the `review` check from TJ's GitHub App ([#192](https://github.com/tjentic/tjentic/issues/192)) and, under `"people"`, the App's approval check that only your `tj approve` posts. TJ puts an unreviewed ready pull request back to draft and reports it, and reports a removed rule. Going further would mean agents no longer hold your full sign-in.
- [ ] **Q2. Does `merge = "agents"` also let TJ approve?** (owner: Tommy) *Recommendation:* no. Under `"agents"` the ruleset requires no approval, only `review` and the required checks, so TJ merges without approving anything, and the vision's "TJ never approves on your behalf" stands unchanged.
- [ ] **Q3. Can your approval stand in for a review?** (owner: Tommy) *Recommendation:* no. `tj approve` accepts only a head whose review passed. To accept findings, you use the waive and "Allow another round" boxes `tj review` already offers when it hands over, so there is one way to settle a finding.
- [ ] **Q4. Under `"agents"`, what makes a pull request wait for you?** (owner: Tommy) *Recommendation:* a change to a path `[review]`'s `design-paths` already names in `.tjentic/config.toml`, or to `VISION.md`, plus a hold anyone can place that only your approval lifts. It reuses a setting the repository already keeps.

Sources: the linked pull requests and issues, and GitHub's docs on [rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets) and [reviews](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/reviewing-proposed-changes-in-a-pull-request), read 12 Dec 2026. The code and docs were read at `68a6d2fb`, 23 Dec 2026.
