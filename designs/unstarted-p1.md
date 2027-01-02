# An urgent item always has a session

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Brief, asked for: two small rules behind one gate, and `git revert` undoes them |
| Work item | [#1061](https://github.com/tjentic/tjentic/issues/1061) |
| Builds on | [What comes first](priority/requirements.md): P1 means "do it now", and it comes before everything else |
| Code read | `main` at `b51fdded`, 2 Jan 2027 |

### In 30 seconds

- Where a repository asks for it, an agent can't file a P1 item, or raise one to P1, unless an open session on this computer has it.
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

In a repository that refuses it:

1. In a session, filing a P1 item with no owner, or for a closed session, files nothing and says the three ways on.
2. In a session, raising an item to P1 that no open session has changes nothing. Each command the refusal prints works, and the item can be raised straight after.
3. Editing anything else of an item that is already P1 works as before.
4. Answering `tab` to a new P1 item files it and opens a session that owns it.
5. A subagent is told to report a P1 item to the session that started it.

In every repository:

6. Where the gate only warns, the item is filed or raised, and the result says it still has to be started.
7. A person at their own shell files or raises what they like.
8. When `tj review` files a P1 item, or finds one an interrupted run filed, its result tells the agent to start it unless an open session has it.

## Design

What an agent sees where the repository refuses:

```text
tj: nothing was filed: "Store upgrade loses requests" is P1, do it now, and no open session on this
computer has it.
  Do it here, or in a session of its own: give `self` as the owner, then answer `here` or `tab`.
  Another open session has this work: give that session as the owner.
  Somebody does it on another computer: tell the user, who can file it.
  It can wait: it is P2.

tj: #788 wasn't changed: P1 is for work that starts now, and no open session on this
computer has it.
  Start it, then raise it. Each command first asks for the work's lane: answer it.
  Here: tj sessions link --session claude:1f0c… --item '#788'
  In a session of its own: tj handoff '#788' --next "Fix it" --title "Subagent rules"
  Somebody does it on another computer: leave it, and tell the user, who can raise it.
  It can wait: leave it at P2.
```

What it sees where the gate warns, in the `warning` field of the result:

```text
"Store upgrade loses requests" is P1, do it now, and no open session on this computer has it: start it,
or make it P2.
```

```text
src/gates/items/unstarted.rs   # new: the gate, and what it says
src/gates/items.rs             # changed: its table, [gates.items.unstarted]
src/gates.rs                   # changed: reads its mode
.tjentic/config.toml           # changed: this repository refuses
src/cli/items.rs               # changed: create and edit ask it; edit's result gains `warning`
src/cli.rs                     # changed: `item edit` asks gates, so an old tj updates first
src/cli/mcp.rs                 # changed: `create_item` says `none` isn't for a P1 item
src/cli/sessions.rs            # changed: what its list says of a new Codex session
src/domain/review.rs           # changed: a filed or linked item says its priority
src/github/pull/filing.rs      # changed: fills those in
src/cli/review.rs              # changed: names each P1 item that no session has as work to start
docs/items/README.md           # changed: the rule, and its limits
tests/it/items.rs              # changed: done when 1 to 7
tests/it/review.rs             # changed: done when 8
```

```rust
/// Who has an item, as this computer's record shows it.
pub enum Held {
    /// A session owns it.
    By(Presence),
    /// A handoff of it waits, and was made in the last five minutes or opened a tab or chat that
    /// is still open. Its session isn't recorded yet.
    Offered,
    Nobody,
}

/// A P1 work item that no open session has.
pub struct Unstarted { title: String, held: Held }

impl Unstarted {
    /// `None` unless `to` is P1, `from` wasn't, and nobody who may be open has it. `from` is
    /// `None` for a new item. A closed item is never asked about.
    pub fn find(title: &str, from: Option<Priority>, to: Priority, held: Held) -> Option<Self>;

    /// Hold it to the gate as the repository `folder` is in sets it, for a call from a session.
    pub fn hold(self, folder: &Path) -> Result<Option<Self>, CheckError>;
}
```

- **Before anything is written.** Both commands ask once the item's fields are known. A refused call leaves the tracker as it was. Repeating a request whose item is already filed isn't asked, so the repeat can finish it. Neither is an edit of a closed item.
- **A handoff that waits counts.** A new session is recorded as the owner only some time after its tab opens, later on Codex than on Claude. TJ reads the record each tab makes when it starts, and allows five minutes for that. It never takes the tab's own lock to find out.
- **An owner TJ can't check counts as open,** as in the ownership gate.
- **The refusal prints only what works here:**
  - An item of a closed session can't be handed off, so it prints only the first command. A copy of that session can't take it either, and is told to tell the user, who can reopen the session.
  - A handoff whose tab is gone is retried: `tj handoff --retry` with its ID.
  - Where no tab or chat can be opened, it leaves the handoff out.
- **A subagent** can't start work, so it gets one line instead, refused or warned: say it in your last message, and the session that started you files or starts it.
- **A new Codex session TJ can't name yet** can't be given as the owner. The list of sessions tells the agent to leave a P1 item for that session to file, and to tell the user.
- **Opening the session is built.** An agent that answers `tab` for a new item already gets a session that owns it. TJ asks for its lane first, as for any item.
- **The gate warns by default,** as every gate does. This repository sets it to `refuse`.

### Decisions

All three are open, with what I recommend.

| # | Decision | Recommended | Instead, and why not |
| --- | --- | --- | --- |
| 1 | What may an agent do with a P1 item nobody has? | Start it or make it P2, or tell the user where somebody does it on another computer. Nothing else | Leave it with a reason written on the item. #703 had a reason, and it still waited |
| 2 | Does an item whose session is closed count as started? | No. Nobody works on it | Yes. It would wait until someone reopens that session |
| 3 | Does TJ itself open sessions for P1 items that reach the tracker another way: in a browser, from another machine, or already there? | Not yet. TJ has no limit on how many sessions run at once ([#433](https://github.com/tjentic/tjentic/issues/433) is open), so seven would open together and could use up a usage limit. It is the next step once that limit exists | Now, one at a time in each repository. It starts paid work while nobody is there to stop it |

### Risks

- **An agent files urgent work as P2 to avoid starting it.** The refusal says what P1 means, and a person can raise it. Nothing checks the agent's judgement.
- **An agent uses `gh` instead of `tj`.** TJ doesn't see it. Decision 3 is what would catch it.
- **A session opened for each P1 uses more at once.** Only a new P1 opens one, and the agent can take it in its own session instead.
- **An open session may hear of its item late.** TJ can't tell a running Codex session, or a Claude one without `tj watch`, until it is opened again. The item counts as started, and the result says the session wasn't told, as it does today.
- **Work on another computer looks unstarted.** Owners are recorded on one computer only. The agent leaves the priority and tells the user, who can raise it.
- **Two gates meet on one item.** [The check when a session takes an item](https://github.com/tjentic/tjentic/pull/640) never holds back a P1 item, so a P1 that must start is never one that may not.

### Tests and checklist

- Each "done when" line is one integration case that runs `tj` against the stand-in GitHub, done when 2 once for each client. `Unstarted::find` has a table of cases.
- **Rust checklist.** One new module in the gates, one value, one enum for who has the item, one error enum for its settings. No new crate, port, stored data, event, platform code or toolchain change.

Not verified: that an app's chat opens for a P1 item filed there, which the lanes' own tests cover for other items.
