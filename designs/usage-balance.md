# New work goes where usage is left

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Brief: tabs, subagents and a setting. Large, with real choices. It reverts cleanly and changes no one's authority |
| Item | [#1083](https://github.com/tjentic/tjentic/issues/1083). Builds on [usage limits](usage-limits.md), for [#744](https://github.com/tjentic/tjentic/issues/744) |
| Already works | At a limit, a tab opens on the same lane of the other client, then the next lane down. `tj usage` shows what is left ([#1096](https://github.com/tjentic/tjentic/pull/1096)) |

### In 30 seconds

- Work stays on its lane's own model while that plan lasts. Once the plan runs low, new work goes to the same lane on the other client.
- It is one rule with the limit order: TJ looks for a plan that isn't running low first, then for a model that isn't at its limit.
- Running low never lowers the lane. Only a limit does, as today.
- Reviews stay on Claude.

---

## 1. Where new work runs

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent hands off work or<br>starts a subagent, on a lane"])
    low{"Is the plan of the client<br>it runs on running low<br>for that lane's model?"}
    own("It runs on the<br>lane's own model")
    other{"Can the same lane run on<br>the other client, whose<br>plan isn't running low?"}
    moves("It runs on the other<br>client, and TJ says why")
    limit{"Is the lane's own<br>model at its limit?"}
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
start = { text = "An agent hands off work or starts a subagent, on a lane", then = "low" }
questions.low = { text = "Is the plan of the client it runs on running low for that lane's model?", answers = { no = "own", yes = "other" } }
questions.other = { text = "Can the same lane run on the other client, whose plan isn't running low?", answers = { yes = "moves", no = "limit" } }
questions.limit = { text = "Is the lane's own model at its limit?", answers = { no = "own", yes = "order" } }
outcomes.own = { text = "It runs on the lane's own model" }
outcomes.moves = { text = "It runs on the other client, and TJ says why" }
outcomes.order = { text = "It takes the next model in the order TJ uses at a limit today" }
```

</details>

## 2. Requirements

- **Problem.** TJ looks at usage only once a model is at its limit. So one plan can run out while the other is hardly used, and work planned over days stops early.
- **For** a person with both a Claude and a Codex plan. With one client, nothing changes.
- **Not in this change.** Moving a conversation that has started, choosing a cheaper lane to save usage, and pausing work.

Done when:

1. While Claude's plan runs low and Codex's doesn't, a tab for Claude's L4 opens on Codex's L4. Once Claude's window resets, the next one opens on Claude.
2. While both run low, work stays on its lane's own model until that is at its limit.
3. The sender and the new session both read which model was chosen and why.
4. `other-client = "limit"` gives today's behaviour, and `"never"` keeps work on the client it was asked from.
5. All four hold from Codex, with Claude as the other client, and 1 to 4 hold for a subagent whose session has full access.

## 3. Approach

```rust
impl Window {
    /// At least 95% used, or at least half used and ahead of the time gone by.
    fn runs_low(&self, now: DateTime<Utc>) -> bool { … }
}

/// `[usage] other-client`: from when new work may run on the other client.
pub enum OtherClient { Low, Limit, Never }

impl Asked {
    /// The one order: the lane on a plan that isn't running low, its own client first, then
    /// today's order on the first model that isn't at its limit.
    pub fn place(self, ladder: &Ladder, meter: &impl Meter, now: DateTime<Utc>) -> Result<Place, NoRoom> { … }
}
```

```toml
# TJ's config.toml in your settings folder
[usage]
other-client = "low"   # or "limit", or "never"
```

```text
tj: opening on codex terra (L4), because claude opus is running low: 80% of its week is used, and it resets Thu 14 Jan, 09:00
```

- **Running low compares use with time.** 80% used is low on day 3 of a week and fine on day 6. Under half used is never low, so a busy first hour moves nothing.
- **A window counts only for the models it covers.** Claude's week for Fable alone moves L1 work, and its week for every model moves all of Claude's.
- **The other client is asked only when yours runs low,** so most handoffs take no longer than today.
- **It is passed over as it is at a limit today:** when it can't say what is left, isn't offered the model, or would stop to ask you something.
- **`--own-model` keeps work on its lane's own model,** as now. `here` and a copy of a conversation stay on their client, which holds the history.
- **A subagent may change client only where its session has full access,** Claude's `bypassPermissions` or Codex's full access, since those two mean the same. Any other mode has no exact match, so it stays.
- **A plan you pay beyond** still runs low, so paid use comes after the other plan's included use.

## 4. Decisions

| Decision | Proposed | Instead of |
| --- | --- | --- |
| When work moves | Once the plan runs low | Always to the plan with more left, which would send builds off Opus while Claude has plenty. Or only at a limit, as today |
| Builds, which are to run on Opus | On Opus until Claude runs low, then on Codex's L4 | Never leaving Opus, which stops builds when Claude runs out |
| Design, which is to run on the most capable model | On Fable until its week runs low, then on Codex's L1, Astra | Claude's L2, which is a lower lane |
| Reviews | On Claude always, and on its next model at a limit, as today | Moving them, which would wait for Codex |
| Subagents | They move too, with full access only | Tabs only, which leaves the long reading that subagents do on the plan that runs low |
| The default | `"low"` | `"limit"`, which leaves it off until someone finds the setting |

## 5. Tests and risks

- **Tests.** Each "done when" line, with stand-in clients whose usage the test sets, and a table of windows for running low.
- **Codex's L4 is Terra by default,** and a person may have raised only Claude's L4. Builds that move then run on a smaller model until they raise Codex's too. TJ's notice names the model.
- **Several tabs opened together** can read the same usage and all move. Each later one reads it again.
- **A session already running** still stops at its limit. That stays the open part of #744, which uses this same order on its own client.
- **Rust checklist.** `domain::usage` owns the rule and the setting's type, `config` reads it, and each client's adapter says which models a window covers. `now` is read at the entry point. No new crate, port or stored data. Errors: one for the setting; the rest unchanged.

Not verified: a Codex subagent started from a Claude session, and the reverse. The build starts with a test of it. Code read at `0389ad2f`, 2 Jan 2027.
