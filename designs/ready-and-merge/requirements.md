# Requirements: a pull request is opened, made ready, approved and merged by TJ's rules

| Fact | Value |
| --- | --- |
| Status | Proposed, 12 Dec 2026 |
| Level | Full, proposed ([blast radius](#5-blast-radius-and-level)) |
| Items | [#40](https://github.com/tjentic/tjentic/issues/40), which asks for this design, with [#192](https://github.com/tjentic/tjentic/issues/192) and [#333](https://github.com/tjentic/tjentic/issues/333) |
| Scope | Opening, review before ready, approval and merging, in Claude and Codex sessions, under both merge settings |
| Design | Not written. It follows Tommy's acceptance of this page. |

### In 30 seconds

- On 12 Dec 2026 agents opened pull requests ready, not as drafts, before any review. They left out the why or the verification, and merged with findings still to fix. Standards held the rules, in all but one repository.
- These steps are deterministic, so TJ does them: a draft with its required parts, ready only once its exact head, its newest commit, passed review with nothing left to fix, and merged only by TJ.
- `merge` says who approves: TJ itself under `"agents"`, and under `"people"`, the default, the developer, with no agent able to approve for him.
- Agents hold the developer's `gh` sign-in, so a client's refusal is a guardrail: it stops a mistake, not a direct call to GitHub. Approving and merging must survive that call. Marking ready can't ([Q1](#6-open-questions)).

---

## 1. The problem

| Evidence, 12 Dec 2026 unless dated | What it shows |
| --- | --- |
| [#500](https://github.com/tjentic/tjentic/pull/500), [#504](https://github.com/tjentic/tjentic/pull/504), [#507](https://github.com/tjentic/tjentic/pull/507) and [wellbeing-standards#9](https://github.com/tjentic/wellbeing-standards/pull/9) opened ready, before any review | Nothing ties ready to a review |
| #500 opened with no verification section, and #504 with no why | A description's parts depend on memory |
| [dotnet-standards#24](https://github.com/tjentic/dotnet-standards/pull/24), [plugin-template#52](https://github.com/tjentic/plugin-template/pull/52) and wellbeing-standards#9 merged within two minutes of a review listing findings to fix in them | A passed status is taken as leave to merge |
| [#238](https://github.com/tjentic/tjentic/pull/238) and [#280](https://github.com/tjentic/tjentic/pull/280) merged before Tommy accepted their design changes, 3 and 4 Dec ([plan](../../plans/migration/PLAN.md#current-checkpoint)) | Under `"agents"`, nothing holds a pull request that waits on him |
| Tommy typed a `gh api` command by hand to pass a review on #431, 8 Dec ([#192](https://github.com/tjentic/tjentic/issues/192)) | His approval has no command |
| At `11378bb` no code reads `merge`, no session refuses `gh pr ready` or `gh pr merge`, and `tj approve` doesn't exist | Each rule is a sentence to remember |

**Who it's for:** the developer, asked only when a pull request needs nothing but him; agents, who get a refusal they can act on; any repository TJ runs in, an employer's included.

---

## 2. Goals

A pull request takes four steps, in order, and TJ keeps each rule.

| # | Step | Only when | Who does it |
| --- | --- | --- | --- |
| G1 | Open | Its description has the required parts: why, what and verification, or the repository's own. Otherwise nothing is created. | TJ, when the agent asks, always as a draft |
| G2 | Ready | TJ's review of the exact head passed with nothing left for the author to fix ([reviewed before ready](../core.md#63-step-3-codex-driver-and-relay)), or an approval accepted the findings it handed over ([#308](https://github.com/tjentic/tjentic/issues/308)) | TJ |
| G3 | Approve | Its review passed, or handed its open findings over | Under `"agents"`, TJ by itself: nobody types anything (Tommy, 8 Dec 2026, #192). Under `"people"`, the default, only the developer, for that exact head; a push needs a new approval. |
| G4 | Merge | It is ready, that head is approved, and every check its ruleset, GitHub's rules for the branch, requires has passed | TJ, as its [merge tool](../core.md#63-step-3-codex-driver-and-relay) case says |

```text
merge = "people"       # .tjentic/config.toml on the target branch, the one the pull request merges into
tj approve 512 514     # the developer, at a terminal
!tj approve 512        # the developer, typed in a session
```

| # | Goal |
| --- | --- |
| G5 | **Held.** Under `"agents"`, a pull request that waits on the developer's decision merges only once he approves it ([Q4](#6-open-questions)). |
| G6 | **No other route.** While a repository's rules on GitHub stand, nothing an agent can run in a session gets a pull request approved or merged outside these rules, direct calls to GitHub included. One made ready outside them is put back to draft, and a changed rule is reported ([Q1](#6-open-questions)). |
| G7 | **Own rules.** TJ reads the rules from the target branch, so a pull request can't loosen its own. No setting, or no `.tjentic/` folder, means `"people"`. |
| G8 | **Plain to see.** A refusal names the rule and the next step. The developer is told when a pull request needs only him ([#490](https://github.com/tjentic/tjentic/issues/490)), and one command shows which rules GitHub holds and which only TJ does. |

---

## 3. Non-goals and constraints

**Non-goals:**

- What a review finds, rates, caps, hands over, files or exempts: the [review gate](../review-gate/requirements.md), #308 and [#376](https://github.com/tjentic/tjentic/issues/376).
- Requirements and design before code ([#164](https://github.com/tjentic/tjentic/issues/164)), which the core design pairs with this page and #500 would withdraw. If it stays, it is one more hold under G5.
- Unattended work and batch branches ([#394](https://github.com/tjentic/tjentic/issues/394)).
- Limiting the developer himself, or a session TJ didn't start. GitHub's rules reach both, and TJ's don't.

**Constraints:**

- **TJ names no standard** (Tommy, 12 Dec 2026, #500): every rule is TJ's own or a repository setting.
- **The [vision](../../VISION.md#6-what-tj-never-does) holds:** no hook or other workaround that reaches into a client, no wrapper round `gh` or `git`, no bot identity for agents. Only TJ's code uses TJ's GitHub App.
- **A client's refusal is a guardrail** ([merge policy](../core.md#7-open-questions)): a rule is held only when a direct call to GitHub fails too.
- **GitHub's limits** (docs read 12 Dec 2026): authors can't approve their own pull request; a ruleset can require approvals and one named app's check; nothing covers leaving draft.
- **`merge` is a gate:** committed file only, strictest by default, read at the target branch by the installed `tj`.
- **Everywhere TJ runs:** any repository, both clients, every kind of session, Linux and Windows. Where GitHub allows no ruleset, TJ never merges ([step 1](../core.md#61-step-1-package-rulesets-merge-policy-and-ci)).

---

## 4. Done when

Each check runs in a TJ session on a disposable repository, driven by an agent or a script standing in for one.

| # | Check | Goal |
| --- | --- | --- |
| 1 | A description missing a required part is refused, naming the part, and nothing is created. With every part, a draft opens. | G1 |
| 2 | Asking for ready is refused until the head's review passed and lists nothing to fix in the pull request. Then TJ marks it ready unasked. | G2 |
| 3 | `"agents"`: a ready pull request merges at its full reviewed head once its checks pass, with nothing typed. A held one waits for the developer. | G3, G4, G5 |
| 4 | `"people"`, no setting or no `.tjentic/` folder: it stays open, and the developer is told it needs only him, until he approves it: `tj approve`, naming two at once, or `!tj approve` typed in a session. A later push needs a new approval. A pull request that sets `merge = "agents"` waits for him too. | G3, G4, G7, G8 |
| 5 | An agent can't approve: `tj approve` from its shell, a GitHub review, a status, a label or a change to TJ's record approves nothing, and the developer is told. | G6 |
| 6 | An agent can't merge an unreviewed or unapproved head: `gh pr merge`, auto-merge, GitHub's merge API and a push to the target branch all fail. | G6 |
| 7 | An agent can't mark ready: `gh pr create` without `--draft`, `gh pr ready` and GitHub's API are refused in the session, and a pull request made ready anyway is a draft again within a minute ([Q1](#6-open-questions)). | G6 |
| 8 | Each refusal names its rule and next step. One command lists each rule as held by GitHub or by TJ alone, and a rule removed on GitHub is reported to the developer. | G6, G8 |
| 9 | All eight pass in a Codex session, in Claude's own screen and in a subagent of each, in a repository that selects no plugin. | All |

---

## 5. Blast radius and level

**What it is:** TJ's own steps to open, ready, approve and merge a pull request, replacing agents' direct commands, with rules on GitHub in each repository that uses them.

| B1 Reversible | B2 Dependents | B3 Shared data | B4 Reach | B5 Control |
| --- | --- | --- | --- | --- |
| No: GitHub's rules and TJ's merges outlast a revert | Every session and repository using TJ; `merge`; the merge line in `AGENTS.md`, which goes ([D1](../core.md#decisions-before-building)) | Default branches' history | Every session at the next update | Yes: who may mark ready, approve and merge |

**Level: full,** by B5 and B1, and by the [vision](../../VISION.md#5-how-work-happens)'s floor for TJ's gates and merge tool.

**Links:** this page answers the core design's [review before ready](../core.md#7-open-questions) question, which gates its step 3, and serves the vision's [principles](../../VISION.md#3-principles) on mistakes TJ could prevent and on merge authority. The review gate's [next step](../review-gate/design.md#7-delivery), TJ's GitHub App, belongs to its design.

---

## 6. Open questions

- [ ] **Q1. How far must "an agent can't" go?** (owner: Tommy) GitHub can refuse your own sign-in an approval or a merge, but not marking ready or changing a repository's rules.
  - *Recommendation:* lock approving and merging on GitHub. Put an unreviewed ready back to draft within a minute. Report that, and a changed rule.
  - Preventing those two means agents no longer hold your full sign-in, which the vision's "Agents use your own `gh` sign-in" doesn't allow today.
- [ ] **Q2. Is "agents may approve" (8 Dec 2026, #192) the `merge` setting?** (owner: Tommy) *Recommendation:* yes, one setting. The vision's "TJ never approves on your behalf" then holds under `"people"` only, by your dated change.
- [ ] **Q3. Can your approval stand in for a review?** (owner: Tommy) *Recommendation:* no. You approve a head whose review passed, or accept the findings one handed over, never a head no review finished on.
- [ ] **Q4. Under `"agents"`, what makes a pull request wait for you?** (owner: Tommy) Today a sentence in its description, as on #500. *Recommendation:* paths the repository's settings name, and a hold anyone can place that only your approval lifts.

Sources, read 12 Dec 2026: the linked pull requests and issues, with their timelines and edit histories; the linked pages at `11378bb`; GitHub's docs on [rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets), [draft pull requests](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/proposing-changes-to-your-work-with-pull-requests/changing-the-stage-of-a-pull-request) and [reviews](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/reviewing-proposed-changes-in-a-pull-request); Tommy's direction of 12 Dec 2026, relayed by the session that asked for this page.
