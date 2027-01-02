# An urgent item always has a session

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Brief, asked for: two small rules behind one gate, and `git revert` undoes them |
| Work item | [#1061](https://github.com/tjentic/tjentic/issues/1061) |
| Builds on | [What comes first](priority/requirements.md): P1 means "do it now", and it comes before everything else |
| Code read | `main` at `b51fdded`, 2 Jan 2027 |

### In 30 seconds

- An agent can't file a P1 item, or raise one to P1, unless an open session has it.
- To go on, it takes the item, has TJ open a session for it, or files it as P2, since an item that can wait isn't P1.
- So urgent work starts when it is found, with nobody remembering to.
- TJ doesn't start P1 items that come from elsewhere. That is [decision 3](#decisions).

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent files a P1 item,<br>or raises one to P1"])
    has{"Does an open session<br>have the item?"}
    goes("TJ files or raises it")
    stopped["TJ refuses, and says<br>the three ways on"]
    who{"Who does the work?"}
    own("This session owns the<br>item and starts it")
    tab("TJ opens a session<br>that owns it, on the<br>lane the agent judged")
    later("The agent files it as P2")

    start --> has
    has -->|"yes"| goes
    has -->|"no"| stopped
    stopped --> who
    who -->|"this session"| own
    who -->|"a new session"| tab
    who -->|"nobody yet#58;<br>it can wait"| later
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "An agent files a P1 item, or raises one to P1", then = "has" }
questions.has = { text = "Does an open session have the item?", answers = { yes = "goes", no = "stopped" } }
steps.stopped = { text = "TJ refuses, and says the three ways on", then = "who" }
questions.who = { text = "Who does the work?", answers = { "this session" = "own", "a new session" = "tab", "nobody yet: it can wait" = "later" } }
outcomes.own = { text = "This session owns the item and starts it" }
outcomes.tab = { text = "TJ opens a session that owns it, on the lane the agent judged" }
outcomes.later = { text = "The agent files it as P2" }
outcomes.goes = { text = "TJ files or raises it" }
```

</details>

## Requirements

- **Problem.** On 2 January 2027 7 of the 11 open P1 items here had no owner, one of them since 4 December. An agent raised #703 to P1 that day and left it unowned, having judged that it could wait for other work.
- **Who it's for.** The person deciding what gets done, who otherwise has to ask why urgent work hasn't started.
- **Goals.** An agent that finds urgent work gets it started in the same step. P1 keeps its one meaning.
- **Non-goals.** Starting P2 or P3 items. Resuming a session that stops with its item unfinished ([#347](https://github.com/tjentic/tjentic/issues/347)). Starting a goal's next part ([#394](https://github.com/tjentic/tjentic/issues/394)).
- **Constraints.** It works for Claude and Codex, in a terminal and in an app, and with GitHub Issues and Azure Boards.

**Done when**

1. In a session, filing a P1 item with no owner, or for a closed session, files nothing and says the three ways on.
2. In a session, raising an item no open session has to P1 changes nothing and says how to start it.
3. Answering `tab` to a new P1 item files it and opens a session that owns it.
4. A person at their own shell files or raises what they like.
5. When `tj review` files a P1 item, its result tells the agent to start it.

## Design

What an agent sees:

```text
tj: nothing was filed: "Store upgrade loses requests" is P1, do it now, and no open session has it.
  Do it here, or in a session of its own: give `self` as the owner, then answer `here` or `tab`.
  Another open session has this work: give that session as the owner.
  It can wait: it is P2.

tj: #788 wasn't changed: P1 is for work that starts now, and no open session has it.
  Start it first: tj handoff '#788' --next "Fix it" --title "#788 Subagent rules"
  Then raise it. If it can wait, leave it at P2.
```

```text
src/gates/items/unstarted.rs   # new: the gate, and what it says
src/gates/items.rs             # changed: its table, [gates.items.unstarted]
src/cli/items.rs               # changed: create and edit ask it before they write
src/cli/review.rs              # changed: names a P1 item it filed that no session has
tests/it/items.rs              # changed: done when 1 to 4
tests/it/review.rs             # changed: done when 5
```

```rust
/// A P1 work item that no open session has.
pub struct Unstarted { title: String }

impl Unstarted {
    /// The item `title` as it would be at `priority`, with its owner's `presence`, `None` for no
    /// owner. `None` when it isn't P1 or its owner may be open.
    pub fn find(title: &str, priority: Priority, owner: Option<Presence>) -> Option<Self>;

    /// Hold it to the gate as the repository `folder` is in sets it, for a call from a session.
    pub fn hold(self, folder: &Path) -> Result<Option<Self>, CheckError>;
}
```

- **Before anything is written.** Both commands ask once the item's fields are known. A refused call leaves the tracker as it was.
- **Opening the session is built.** An agent that answers `tab` for a new item already gets a session that owns it. TJ asks for its lane first, as for any item.
- **An owner TJ can't check counts as open,** as in the ownership gate.
- **The gate warns by default,** as every gate does. This repository sets it to `refuse`.
- **Where no tab or chat can be opened,** the agent does the item itself or gives it to an open session.

### Decisions

All three are open, with what I recommend.

| # | Decision | Recommended | Instead, and why not |
| --- | --- | --- | --- |
| 1 | What may an agent do with a P1 item nobody has? | Start it or make it P2. Nothing else | Leave it with a reason written on the item. #703 had a reason, and it still waited |
| 2 | Does an item whose session is closed count as started? | No. Nobody works on it | Yes. It would wait until someone reopens that session |
| 3 | Does TJ itself open sessions for P1 items that reach the tracker another way: in a browser, from another machine, or already there? | Not yet. TJ has no limit on how many sessions run at once ([#433](https://github.com/tjentic/tjentic/issues/433) is open), so seven would open together and could use up a usage limit. It is the next step once that limit exists | Now, one at a time in each repository. It starts paid work while nobody is there to stop it |

### Risks

- **An agent files urgent work as P2 to avoid starting it.** The refusal says what P1 means, and a person can raise it. Nothing checks the agent's judgement.
- **An agent uses `gh` instead of `tj`.** TJ doesn't see it. Decision 3 is what would catch it.
- **A session opened for each P1 uses more at once.** Only a new P1 opens one, and the agent can take it in its own session instead.
- **Two gates meet on one item.** [The check when a session takes an item](https://github.com/tjentic/tjentic/pull/640) never holds back a P1 item, so a P1 that must start is never one that may not.

### Tests and checklist

- Each "done when" line is one integration case that runs `tj` against the stand-in GitHub. `Unstarted::find` has a table of cases.
- **Rust checklist.** One new module in the gates, one value, one error enum for its settings. No new crate, port, stored data, event, platform code or toolchain change.

Not verified: that an app's chat opens for a P1 item filed there, which the lanes' own tests cover for other items.
