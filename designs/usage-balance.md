# New work goes where usage is left

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Brief, because the owner asked for one: where a new tab opens, and a setting. Small. A revert also needs the new `[usage]` table removed from `config.toml` |
| Item | [#1083](https://github.com/tjentic/tjentic/issues/1083). Extends [usage limits](usage-limits.md), for [#744](https://github.com/tjentic/tjentic/issues/744) |
| Already works | At a limit, a tab opens on the same lane of the other client, then the next lane down |
| Waits for | [#1096](https://github.com/tjentic/tjentic/pull/1096), which reads how much of each window is used, how long it is and when it resets |

### In 30 seconds

- A new tab opens on its lane's own model while that plan lasts. Once the plan runs low, it opens on the same lane of the other client.
- It is one rule with the order at a limit: TJ looks for a plan that isn't running low first, then for a model that isn't at its limit.
- Running low never lowers the lane. Only a limit does, as today.
- Reviews and subagents stay on the client they are asked from.

---

## 1. Where a new tab opens

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent hands off work<br>to a new tab, on a lane"])
    low{"On the agent's own client,<br>is the lane's model stopped<br>or its plan running low?"}
    own("It runs on the<br>lane's own model")
    other{"Can the same lane run on<br>the other client, whose<br>plan isn't running low?"}
    moves("It runs on the other<br>client, and TJ says why")
    limit{"Is the lane's own model at<br>its limit, or not offered?"}
    order("It takes the next model in the<br>order TJ uses at a limit today")

    start --> low
    low -->|"no"| own
    low -->|"yes"| other
    other -->|"yes"| moves
    other -->|"no"| limit
    limit -->|"no"| own
    limit -->|"yes"| order
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "An agent hands off work to a new tab, on a lane", then = "low" }
questions.low = { text = "On the agent's own client, is the lane's model stopped or its plan running low?", answers = { no = "own", yes = "other" } }
questions.other = { text = "Can the same lane run on the other client, whose plan isn't running low?", answers = { yes = "moves", no = "limit" } }
questions.limit = { text = "Is the lane's own model at its limit, or not offered?", answers = { no = "own", yes = "order" } }
outcomes.own = { text = "It runs on the lane's own model" }
outcomes.moves = { text = "It runs on the other client, and TJ says why" }
outcomes.order = { text = "It takes the next model in the order TJ uses at a limit today" }
```

</details>

## 2. Requirements

- **Problem.** TJ looks at usage only once a model is at its limit. So one plan can run out while the other is hardly used, and work planned over days stops early.
- **For** a person with both a Claude and a Codex plan. With one client, nothing changes.
- **Not in this change.** Reviews, subagents, moving a conversation that has started, a cheaper lane to save usage, and pausing work.

Done when:

1. While Claude's plan runs low and Codex's doesn't, a tab for Claude's L4 opens on Codex's L4. Once Claude's window resets, the next one opens on Claude.
2. While both run low, a tab opens on its lane's own model until that is at its limit.
3. A lane's own model that the account isn't offered, or that is stopped with its windows half empty, is passed over as today.
4. The sender and the new session both read which model was chosen and why.
5. `other-client = "limit"` gives today's behaviour, and `"never"` keeps the tab on the client it was asked from.
6. All five hold from Codex, with Claude as the other client.

## 3. Approach

```rust
impl Window {
    /// At least 95% used, or at least half used and further through its use than its time.
    /// Without a length or a reset time, only the 95% counts.
    fn runs_low(&self, now: DateTime<Utc>) -> bool { … }
}

/// `[usage] other-client`: from when a new tab may open on the other client.
pub enum OtherClient { Low, Limit, Never }

pub struct Asked {
    // … as today, where `own_client` outranks the setting
    pub other_client: OtherClient,
}

impl Asked {
    pub fn place(self, ladder: &Ladder, meter: &impl Meter, now: DateTime<Utc>) -> Result<Place, NoRoom> { … }
}
```

```toml
# config.toml in TJ's settings folder
[usage]
other-client = "low"   # or "limit", or "never"
```

```text
tj: opening on codex terra (L4), because claude opus is running low: 80% of its week is used, and it resets Thu 14 Jan, 09:00
```

- **Running low compares use with time.** 80% used is low on day 3 of a week and fine on day 7. Under half used is never low.
- **A window counts only for the models it covers.** Claude's week for Fable alone moves L1 work, and its week for every model moves all of Claude's.
- **The other client is asked only when yours runs low,** so most handoffs take no longer than today. It is passed over as it is at a limit today, such as when it can't say what is left. TJ says nothing of that when the tab opens on its lane's own model, so a person with one client sees no new message.
- **A tab gets the permissions you set for the client it opens on,** as one that moves at a limit does today.
- **`--own-model` keeps work on its lane's own model,** as now.
- **A plan you pay beyond still runs low by its windows.** Paid use only keeps it from being at its limit, as today. So while both plans run low, work can stay on paid use.

## 4. Decisions

| Decision | Proposed | Instead of |
| --- | --- | --- |
| When work moves | Once the plan runs low | Always to the plan with more left, which would send builds off Opus while Claude has plenty. Or only at a limit, as today |
| Builds, which are to run on Opus | On Opus until Claude runs low, then on Codex's L4 | Never leaving Opus, which stops builds when Claude runs out |
| Design, which is to run on the most capable model | On Fable until its week runs low, then on Codex's L1, Astra | Claude's L2, which is a lower lane |
| Subagents | They stay on their session's client. A lane has one model there, so nothing is balanced | Moving them. Claude keeps its deny rules even in `bypassPermissions`, and Codex would not apply them, so a moved subagent could do what its session may not |
| Reviews | They stay on the agent they are asked from, as today | Moving them, when the person wants Claude to review what Claude's sessions build |
| The default | `"low"` | `"limit"`, which leaves it off until someone finds the setting |

## 5. Tests and risks

- **Tests.** Each "done when" line, with stand-in clients whose usage the test sets, and a table of windows for running low, with and without a length and a reset time. Also a plan with paid use on, and a person with one client.
- **Codex's L4 is Terra by default,** and a person may have raised only Claude's L4. Builds that move then run on a smaller model until they raise Codex's too. TJ's notice names the model.
- **Several tabs opened together** can read the same usage and all move. Each later one reads it again.
- **A session already running** still stops at its limit. That stays the open part of #744, which uses this same order on its own client.
- **Rust checklist.** `domain::usage` owns the rule and the setting's type. Each client's adapter says which model family a window covers. The port that reads limits gives the windows too. `config` reads the table, and its two strict readers, for `[claude]` and `[terminal]`, learn to pass over it. The clone's reader refuses it, as it refuses those two. `now` is read at the entry point. One new error, for the setting. No new crate or stored data.

Code read at `97deef26`, the head of #1096, 2 Jan 2027.
