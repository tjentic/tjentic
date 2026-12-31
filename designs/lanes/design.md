# Design: lanes that TJ's code runs

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 25 Dec 2026, with his two additions the same day: one restart module with `tj restart`, and `tj fork`. Built 31 Dec 2026, in [#755](https://github.com/tjentic/tjentic/pull/755) and, for [apps](#37-in-an-app-such-as-t3-code), [#1035](https://github.com/tjentic/tjentic/pull/1035). How apps do it was changed that day to T3 Code's own tools, once tried on it; what an agent can answer and what happens then is as accepted |
| Requirements | [Lanes that TJ's code runs](./requirements.md) |
| Work item | [#703](https://github.com/tjentic/tjentic/issues/703) |
| Builds on | The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), decisions [D2 and D6](../core.md#decisions-before-building), and [TJ with any agent, anywhere](../anywhere/design.md), whose folders it uses |
| Tested | Claude Code 2.1.332 and Codex 0.172.0, on macOS, against a fake model, 24 and 25 Dec 2026, and T3 Code 0.1.18, 31 Dec 2026. CI runs the same tests on Linux and Windows. [What was not](#9-open-questions) |

### In 30 seconds

- Every way an agent starts work asks first. The first call returns the text of the skill the repository names, and starts nothing.
- The agent calls again with a place, a lane and a reason. The place is `here`, `tab` or a subagent, named by its lane: `agents:l1` to `agents:l6`. TJ saves the answer and acts on it.
- `agents:l6` starts a headless run of the same client on L6's model. `tab` opens a tab on it. `here` restarts the conversation, between turns, when it isn't on that lane's model already.
- A subagent or a tab starts with only its task, or as a copy of the conversation: `tj fork`.
- Every restart goes through one module, which `tj restart` also uses.

---

## 1. How it works

```mermaid
sequenceDiagram
    participant T as Tommy,<br/>the developer
    participant A as The agent<br/>in Tommy's tab
    participant J as TJ, the program<br/>running the agent
    participant H as A subagent,<br/>a second agent
    T->>A: Asks for the design<br/>of a new command
    Note over A: Runs on Fable, the most<br/>capable and costly model
    A->>J: Asks for three long issues to be read,<br/>because only TJ can start another agent
    J-->>A: Shows the project's rules for choosing who<br/>does work, and how capable a model it needs,<br/>from L1 (most) to L6 (least)
    A->>J: Chooses a subagent at L6, because the<br/>reading only lists what the issues say
    J->>H: Starts the subagent on the cheap<br/>model Tommy set for L6
    H-->>A: Reports what the three issues say
    T->>J: Tells TJ the finished design is accepted
    J->>A: Shows the same rules again, because<br/>an accepted design is ready to build
    A->>J: Chooses to build the design itself at L4,<br/>because the design already decides how
    J->>A: Restarts the same conversation, with its history,<br/>on the cheaper model Tommy set for L4
```

The agent can also choose a new tab, start either one as a copy of this conversation, or carry on as it is: [every choice](./requirements.md#1-what-happens).

### 1.1 Key code

**What an agent calls**

```json
{"tool": "lane", "arguments": {"work": "Read #497, #604 and #346 and list what each decides"}}
{"tool": "lane", "arguments": {"judgement": "3f0c…", "place": "agents:l6",
 "reason": "inventory of three issues"}}
{"tool": "lane", "arguments": {"judgement": "b310…", "place": "tab", "fork": true, "tab_title": "Code decides lanes",
 "lane": "L2", "reason": "a side topic that rests on what Tommy said here"}}
{"tool": "wait", "arguments": {"agent": "3f0c…", "seconds": 600}}
{"tool": "stop", "arguments": {"agent": "3f0c…"}}
```

**The answer, and the one rule code decides**

```rust
// src/domain/lane/judgement.rs

pub struct Answer {
    pub place: Place,
    pub lane: Lane,
    pub reason: Reason, // for you to read; never empty
}

pub enum Place {
    Here,
    Subagent { context: Context },
    Tab { title: TabTitle, context: Context },
}

/// What a new agent knows when it starts.
pub enum Context {
    /// Only the task it is given: the default.
    Task,
    /// What this conversation knows, because it starts as a copy of it: a fork.
    Conversation,
}

/// What TJ's code does with an answer. No agent chooses it.
pub enum Outcome {
    /// It stays in the conversation, which already runs on the lane's model and effort.
    Stay(Setting),
    /// It stays in the conversation, which restarts on this model and effort before its next turn.
    Move(Setting),
    Subagent { setting: Setting, context: Context },
    Tab { setting: Setting, title: TabTitle, context: Context },
}

impl Answer {
    /// `running` is what the conversation runs on now, as its client last recorded it, and
    /// `setting` what your own table gives the answer's lane.
    fn outcome(&self, running: Option<&Setting>, setting: Setting) -> Outcome {
        match &self.place {
            Place::Here if running == Some(&setting) => Outcome::Stay(setting),
            Place::Here => Outcome::Move(setting),
            Place::Subagent { context } => Outcome::Subagent { setting, context: *context },
            Place::Tab { title, context } => {
                Outcome::Tab { setting, title: title.clone(), context: *context }
            }
        }
    }
}
```

- The agent gives a lane, never a model. When the lane's own model is at its usage limit, the setting is [the next best](../usage-limits.md) the same client has. A tab may also open on the other client.
- `agents:l6` says the place and the lane at once: a subagent, on L6. The `lane` tool lists all six with what each is for, so an agent picks one as it picks any agent. `here` and `tab` take a separate `lane`.
- The rule compares what is running, not what TJ last set, because `tj recover` or `/model` may have changed it.

**Restarting a session, one way for everything**

```rust
// src/domain/session/restart.rs

/// A restart a session is due: the same conversation, in the same tab, between turns.
pub struct Restart {
    id: TypedUuid<Restart>,
    launch: TypedUuid<Launch>, // the client's run that it ends. The next one is a new launch
    conversation: Handle,
    reason: Reason,
}

pub enum Reason {
    /// Its work was judged to stay in it, on a lane with this model and effort.
    Lane(Setting),
    /// Its own agent ran `tj restart`, and carries on after it.
    Agent,
    /// A person ran `tj restart`, and types next.
    Person,
}

impl Restart {
    /// The model and effort the conversation goes on with, given those it runs on.
    pub fn setting(&self, running: Option<Setting>) -> Option<Setting> {
        match &self.reason {
            Reason::Lane(setting) => Some(setting.clone()),
            Reason::Agent | Reason::Person => running,
        }
    }

    /// What its agent is told first: to go on, unless a person types next.
    pub fn prompt(&self) -> Option<&'static str> {
        match self.reason {
            Reason::Lane(_) | Reason::Agent => Some(CONTINUE),
            Reason::Person => None,
        }
    }
}
```

```sh
tj restart              # this session, when its turn ends
tj restart 5a9002d4-…   # you, from any shell: another session of yours
```

- Nothing else in TJ ends a client to start it again. A new need, such as reloading after a skill merges ([#614](https://github.com/tjentic/tjentic/pull/614), [#716](https://github.com/tjentic/tjentic/issues/716)), adds a `Reason`.
- `tj restart` takes no lane: an agent changes lane only through a judgement. An agent restarts only its own session.
- A restart never widens permissions. A session you switched to plan mode comes back in plan mode.
- A restart for a judgement takes the judgement's ID, so one judgement makes one restart.
- Only a session whose launcher, the `tj` that opened its tab, is running can restart. For any other, `tj restart` and `here` on another model are refused and name `tj recover`.
- TJ tells every session about `tj restart`, as it does `tj handoff`, so an agent never ends its own client.

**Forking a conversation**

```sh
tj fork 'TASK' --title 'TAB NAME'                 # a copy of this conversation, in a new tab
tj fork '#703' --next 'design it' --title 'NAME'  # the same, and the new tab owns the item
tj fork 'TASK' --subagent                         # a copy that does the task and reports back
tj fork 'TASK' --title 'NAME' --from 5a9002d4-…   # you, from any shell: a copy of that session
```

```rust
// src/domain/session/fork.rs

/// A copy of a conversation, made for one task. The original never sees what it does.
pub struct Fork {
    pub from: Handle,
    pub into: Destination, // `Tab` or `Subagent`
}

impl Fork {
    /// `fresh` is prepared as for any new tab or subagent, so it holds the task and the lane's
    /// model and effort. The copy gets the original's history as well.
    pub fn start(&self, fresh: Start) -> Start {
        let task = fresh.prompt.as_deref().unwrap_or_default();
        Start {
            conversation: Conversation::Fork(self.from),
            prompt: Some(self.message(fresh.launch, task)),
            ..fresh
        }
    }

    /// The copy's first message. It names the launch, which tells the copy from its original.
    pub fn message(&self, launch: TypedUuid<Launch>, task: &str) -> String {
        let place = match self.into { Destination::Tab => TAB, Destination::Subagent => SUBAGENT };
        format!("{COPY} {place}\n{}\n\n{task}", Launch::label(launch))
    }
}

/// Without this, a copy may take the original's unfinished work for its own.
const COPY: &str = "You are a copy of another conversation, made for the one task below. The \
    original carries on with everything before this message, and keeps its work item. Do only \
    this task.";
const TAB: &str = "Change files only in a worktree of your own: the original still uses this one.";
const SUBAGENT: &str = "Work in this folder, and report back when the task is done.";
```

- An agent's `tj fork` asks first, like every door. It is the `lane` tool's `fork: true`, as a command.
- **A forked tab is a handoff that also carries the history.** It opens the same way, can own an item in the same way, and is refused in the same case: when the task names an item the original owns.
- An agent copies only its own conversation. `--from` is for you, and the copy keeps that session's client, folder and permissions. `--subagent` needs a session to report back to, so a plain shell is refused.
- A copy stays in its original's client, because neither client can read the other's history.
- An agent may fork in the middle of its turn. Each client tells the copy that the call in progress was cut off.

**File layout**

```text
src/
├── domain/
│   ├── lane/judgement.rs      # a judgement, its answer and the rule above
│   ├── lane/service.rs        # ask, show and answer: the one path every door calls
│   ├── lane/ports.rs          # where judgements are saved, and the text to judge from
│   ├── subagent.rs, subagent/ports.rs          # a subagent, where it is saved, and what runs one
│   ├── session/restart.rs, restart/ports.rs    # the restart above, and where it is saved
│   ├── session/fork.rs        # the fork above
│   ├── session/spent.rs       # what a conversation's own turns spent
│   └── session/ports.rs       # a client's driver also says what the client does now
├── cli/
│   ├── lane.rs, lane/listing.rs   # `tj lane`: asks and answers, and lists judgements
│   ├── restart.rs, fork.rs    # `tj restart` and `tj fork`
│   ├── subagent.rs            # the `wait` and `stop` tools, and the hidden command that runs one
│   ├── mcp.rs                 # the lane, wait and stop tools; create_item asks first
│   └── items.rs, sessions.rs, handoff.rs   # ask first when an agent calls them
├── session/
│   ├── open.rs                # which open session a call comes from
│   ├── startup.rs             # opens a client, and opens it again when a restart is due
│   ├── startup/restart.rs     # the only code that ends a client to start it again
│   ├── startup/subagents.rs   # a tab starts its subagents and sees to those that ended
│   └── startup/headless.rs    # one subagent's own process: runs its client without a screen
├── agents/
│   ├── records.rs             # what a client's own records say of a conversation: its model,
│   │                          # its permissions and what it spent
│   ├── claude/subagent.rs, claude/model.rs   # a headless Claude; the model it really gets
│   ├── codex/subagent.rs, codex/permissions.rs   # the same for Codex
│   └── claude/records.rs, codex/records.rs, codex/rollout.rs   # how each reads its records
├── history/claude/spent.rs    # what a Claude conversation's file says it spent
├── processes/ending/unix.rs, ending/windows.rs   # closing a client, a file for each platform
├── terminal/stay.rs, stay/unix.rs, stay/windows.rs   # starts a terminal under no session
├── project/lanes.rs           # reads `[lanes] skill` at the default branch's tip
└── sqlite/judgements.rs, subagents.rs, restarts.rs   # a table each
migrations/2026-12-31-000000_lanes/   # the three tables, which conversations called from a tab, and what a launch or a handoff copies
docs/lanes/README.md           # how it works, written from the code as built
```

- Code that only one client needs sits in that client's folder, behind one shared interface, as the [accepted layout](../anywhere/design.md#6-file-layout) says.
- Code that differs by platform sits in a file for each platform, behind one shared interface. Tommy asked for that on 25 Dec 2026. The files this build doesn't touch are [#754](https://github.com/tjentic/tjentic/issues/754).

### 1.2 Decisions

Each is decided. Tommy accepted the design on 25 Dec 2026. The subagent's permissions and the saved tables came out of its reviews, and he accepted both that day too ("yep").

| Decision | Instead of | Why | What it costs |
| --- | --- | --- | --- |
| Every start asks first: the first call returns the skill, the second does the work | A rule in the always-on text, which agents forgot | The skill is in front of the agent at that moment, every time | About 1,000 tokens a judgement |
| The clients' own subagent tools are off, and TJ starts each subagent as a headless run | Real `agents:l1` to `agents:l6` agents inside each client. Claude can hold those to a model, though not a project's own agent files. Codex can't: its agent can still name another model | It forces the judgement and the lane's model in both clients | Subagents leave Claude's own list and show in `tj lane` and `tj sessions`. No typing to a running one yet |
| A subagent gets its parent's permissions. A call that would need your yes is refused, and its result names each one | Holding the call until you answer, which the [core design](../core.md#38-permission-prompts-in-subagents) keeps for when `tj open` is built | Until then there is nowhere to ask you | A subagent can come back with part of its work undone. In `bypassPermissions`, nothing is refused. These replace `[claude] permission_mode` |
| `here` on another model restarts the conversation between turns, through the module `tj restart` uses | A new tab, which loses the conversation, or typing `/model` for you, which TJ never does | The only outside way to change model and effort in both clients, and one way to restart for everything | About 1.5 s. The history is read once more. Claude loses a half-typed message and its background shells. One that had to be killed comes back in plan mode |
| A tab or a subagent can start as a copy of the conversation, when the agent asks for it. The lanes skill should say when: the task needs what was said here, and a prompt would lose it | Always starting with only the task, or always copying | A side topic keeps what you already explained, and stops filling the original | The whole history is sent again, in full once when the copy is on another model. A copy shares the original's opinions, so an independent review starts with only its task |
| The repository names the skill, read from the default branch | One text of TJ's own for everybody | Same shape as `[review]`, and a session can't swap its own judge | None named: TJ's own text |
| The agent chooses between `here` and a subagent for a build. The lanes skill should say: `here` for an item's main build, a subagent for a self-contained part | Always a subagent | A main build needs what you said while designing, and your feedback in the same tab. `here` also takes the design's model out of it | The new model carries the design conversation through the build |
| Work an agent does itself is counted and shown, not stopped | Code inside the client that refuses it | TJ keeps out of the client | It can still happen |
| Judgements, subagents and restarts are saved in TJ's store | Keeping them in memory | They must outlive a restart, and you can list them | Undoing the change means putting back a copy of the store ([running it](#6-running-it)) |

---

## 2. Worked example: 24 December's failure

1. **A session on Sonnet takes "design #497".** The first call creates nothing.

   ```json
   {"tool": "create_item", "arguments": {"title": "Design tj design", "owner": "self", "type": "Task"}}
   ```
   ```json
   {"judgement": "9f2c…", "skill": "…the named skill's text…",
    "next": "Nothing was created or linked. Judge the item's work by `skill`, then repeat this call with …"}
   ```
2. **It calls again with its answer.** TJ creates the item, and restarts the session on Fable once its turn ends.

   ```json
   {"tool": "create_item", "arguments": {"title": "Design tj design", "owner": "self", "type": "Task",
    "judgement": "9f2c…", "place": "here", "lane": "L1", "reason": "consequential design"}}
   ```
   ```json
   {"name": "#731", "outcome": "created", "owner": "claude:3575e8…", …,
    "next": "End your turn: this conversation restarts on L1 · Fable, xhigh · consequential design"}
   ```
3. **It needs three long issues read.** It asks, and answers `agents:l6`.

   ```text
   Started agents:l6 on Sonnet, low: subagent 3f0c…. Go on with your own work, or call `wait` with it for what it says. `stop` ends it.
   ```
4. **A side topic comes up: who decides an agent's lane?** It needs an item and a back-and-forth of its own, and what Tommy has said here. The agent asks through `create_item`, and answers `tab` with `fork`, `L2`.

   ```json
   {"name": "#703", "outcome": "created", …,
    "next": "Opened \"703 code decides lanes\" on L2 · Opus, xhigh, as a copy of this conversation. …"}
   ```
   - The copy owns #703. This session keeps #731, and none of the side topic fills its context.
5. **Tommy accepts the design.** `tj design` declares the build, and TJ asks again. The agent answers `here`, `L4`.
   - TJ restarts the same conversation on L4's model, in the same tab. Fable builds nothing.

---

## 3. The rest of the code

### 3.1 The doors

| Door | First call | Second call, with `judgement`, `place`, `lane` and `reason` |
| --- | --- | --- |
| The `lane` tool, `tj lane` | Asks | Does it |
| `create_item`, `tj item create` and `tj sessions link`, when the session would own an item it doesn't own yet | Asks. Creates and links nothing | `here`: creates or links it, then stays or moves. `tab`, with a `tab_title`: creates it with no owner, then offers it to a new tab, a copy with `fork`. A subagent is refused, because it does only part of an item |
| An item another session gives this one, with `owner` | TJ saves the judgement and sends only a notice, with the call to make: `lane` with that judgement. That call returns the skill | As the `lane` tool, but only `here`: this session owns the item already |
| An agent's `tj handoff`, with every option it has today | Asks. Offers nothing | `tab`: makes the offer on that lane |
| An agent's `tj fork`, for a task or an item nobody owns | Asks. Copies nothing | `tab`: makes the offer, as a handoff. `agents:l1` to `agents:l6`: starts it. Each on that lane, as a copy |
| `tj design`, when a design is accepted, once [#497](https://github.com/tjentic/tjentic/issues/497) builds it | The same, with a new kind of `Work` that it adds | As the `lane` tool |

- A person's `tj handoff`, `--retry` and `--cancel` ask nothing. A person's `tj fork` runs on the conversation's own model, or on the `--lane` they give.
- Nor does a tab's new session: its handoff was judged.
- An answer counts only at the door that asked. Any other door refuses it and names the call to repeat. The repeat holds the first call's arguments. The answer's own fields, from `judgement` to `fork`, don't count, and nor do a lane and reason given too early. A tab's title and `fork` are the answer's too, except at `tj handoff` and `tj fork`, whose arguments already say them.
- Each door takes its caller from the client's live record, not from the ID the client started with. So an item taken after `/clear` belongs to the conversation that took it. `watch_pull_request` does the same, and takes over an item and wait that the tab had before. The tab can also still cancel or retry an offer it made then.
- To know what a tab had before, TJ saves each conversation that calls it from there or that its `tj watch` sees open, and counts those the tab opened with, before a restart too. One that two tabs have had is the later tab's. An app's chat goes on from no other, since one server of the app can hold several chats. Another tab can't take over, cancel or retry any of it, and nor can this one while the old conversation is open somewhere else. Codex doesn't say which threads it has open, so TJ sees one there only when a tab of its own started or resumed it last.
- `tj watch` serves every conversation its tab has had open, before a restart too, so nothing already waiting is lost after `/clear`. It leaves one that another tab has open now, or has had since, to that tab. TJ's own message to go on after a sleep goes to the one open now.
- TJ saves which conversation a copy was made from. It refuses a copy the items of every conversation it descends from, at every door and in `watch_pull_request`.
- A conversation you open inside Codex with its own `/resume` or `/fork` isn't one TJ opened. The doors and `tj restart` are refused there, and name `tj recover`.
- Work for another repository goes through `tj handoff` in that repository's folder, as today.
- A subagent, a copy or not, is refused at every door, and by `tj restart`: TJ knows its conversation. One level deep, as the core design says.

### 3.2 A judgement, asked once and answered once

```rust
// src/domain/lane/judgement.rs
pub struct Judgement {
    id: TypedUuid<Judgement>,
    asker: Handle, // the conversation its client has open now, also after /clear
    work: Work,
    call: Call, // the door that asked, and a digest of its arguments, its own answer fields apart
    state: State,
}

pub enum Work {
    Task(String),
    /// A work item the session would own, by its title, or its name where only that is known.
    Item(String),
    /// A work item another session gave it, which it owns already.
    Given(Reference),
}

pub enum State {
    /// Its notice is sent, and nobody has called `lane` yet, which `tj lane` shows.
    Noticed { at: DateTime<Utc> },
    /// The agent has the skill. The answer is due from here.
    Asked { at: DateTime<Utc> },
    Answered { answer: Answer, outcome: Outcome, at: DateTime<Utc> },
}

/// Why an answer doesn't count. `Judgement` decides, so no door can forget one.
pub enum Refusal {
    NotYours,        // another session asked
    OtherCall(Door), // another call asked: repeat that one with the answer
    Unread,          // its notice came, and nobody has read the skill yet
    WholeItem,       // a subagent does only part of an item
    Owned,           // the session owns the item already, so its work stays here
    Answered,        // it has another answer
    Expired,         // more than 10 minutes old
}

// src/domain/lane/service.rs
pub fn ask(judgements: &mut impl Judgements, skill: &impl Skill, asker: Handle, work: Work,
    call: Call, now: DateTime<Utc>) -> Result<Asked, AskError> { … }
/// For a judgement a notice named, or whose text the agent lost: the skill again.
pub fn show(judgements: &mut impl Judgements, skill: &impl Skill, judgement: TypedUuid<Judgement>,
    by: Handle, before: Option<Handle>, now: DateTime<Utc>) -> Result<(Judgement, Asked), ShowError> { … }
pub fn answer(judgements: &mut impl Judgements, judgement: TypedUuid<Judgement>,
    given: &Given<'_>, now: DateTime<Utc>) -> Result<(Judgement, Outcome), AnswerError> { … }

pub struct Asked { pub judgement: TypedUuid<Judgement>, pub skill: String }

pub struct Given<'a> {
    pub by: Handle,
    pub running: Option<&'a Setting>, // what its conversation runs on now
    pub setting: &'a Setting,         // what the answer's lane has now
    pub call: Call,
    pub answer: Answer,
}

// src/domain/lane/ports.rs
pub trait Judgements {
    fn add(&mut self, judgement: &Judgement) -> Result<(), SaveError>;
    fn find(&mut self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError>;
    /// Each saves only while there is no answer: `false` when there is one.
    fn show(&mut self, judgement: &Judgement) -> Result<bool, SaveError>;
    fn answer(&mut self, judgement: &Judgement) -> Result<bool, SaveError>;
}

/// The text an agent judges from: the repository's named skill, or TJ's own.
pub trait Skill {
    fn text(&self) -> Result<String, SkillError>;
}
```

- **A repeat is safe.** Each thing a judgement starts, whether an item, a link to one, a tab, a subagent or a restart, is saved under the judgement's ID, which the store takes once. So the same answer sent again returns what exists and starts only what is missing.
  - An item keeps the request ID TJ already saves for it, which the same call always gives. That ID also tells the call from another one.
  - A judgement whose handoff was cancelled opens nothing again: the agent asks anew.
  - A restart keeps its judgement after it is done or has failed. A repeat then says which, and never queues another.
- The `lane` tool's second call names only the judgement, so there only the door is compared.

### 3.3 A subagent

```rust
// src/domain/subagent/ports.rs
/// Each client's driver, which already prepares a session with its plugins at their pins and the
/// always-on standards.
pub trait Runner: Driver {
    /// The client without a screen: it does the first prompt, prints what it said and exits. It
    /// has the permissions the conversation `parent` last recorded, or the strictest there are.
    async fn headless(&mut self, start: &Start, parent: Handle) -> Result<Screen, Self::StartError>;
    /// What the run that left `output` came back with.
    async fn finished(&mut self, output: Output<'_>) -> Result<Finished, Self::FinishError>;
}

pub struct Finished {
    pub message: String,
    /// Each call the client refused because it needed your yes.
    pub refused: Vec<String>,
}
```

- **The launcher starts it, not the client.** The door saves the subagent, and within a second the launcher starts `tj subagent <id>`, a small TJ process that runs the client and saves the result. So it outlives the tool call, its parent's restart, which ends everything under the client, and an update of TJ's background runtime.
- **It belongs to the tab that started it,** also after `/clear`. `wait` reads the saved result and `stop` ends it.
  - After a crash, both also work in the tab `tj recover` opens, for the conversation that started it and for the last one that waited for it or was told of it.
  - They are refused anywhere else, a copy included.
- Where no launcher of this version runs, as in a plain `claude` or a tab opened before the update, `agents:l1` to `agents:l6` are refused and name `tj recover`.
- If its process ends with no result, as when its client fails to start, the launcher saves that as the result, with the reason. After a crash took the launcher too, the next `wait` finds it stopped.
- When it finishes or fails, the tab gets a notice through `tj watch`, which [D4](../core.md#decisions-before-building) allows for this. That is Claude's tab: Codex can't be woken, so its agent learns it from `wait`. A subagent somebody already waited for sends none.
- Claude's own output lists the calls it refused. Codex's doesn't, so TJ reads those from the record Codex keeps of the conversation.
- It holds off sleep while it runs, as a turn does.
- When the session ends for good, its launcher stops its subagents. If the launcher was killed, the runtime does, as it ends the client today.

### 3.4 The launcher

```rust
// src/domain/session/ports.rs
pub trait Driver {
    // … what it had before …
    /// What `client` does, for a restart that opens `conversation` again.
    async fn activity(&mut self, client: Running<'_>, conversation: Handle)
        -> Result<Activity, Self::ActivityError>;
    /// All of a start that can be done while the old client still runs.
    async fn ready(&mut self, start: &Start) -> Result<Screen, Self::StartError>;
    /// Gives `screen` the permissions the client before it had, now that it has gone. `closed` says
    /// whether that one closed by itself: one that was killed may not have saved a switch. What the
    /// user should know, such as that it is in plan mode, is returned.
    fn take_over(&self, screen: &mut Screen, closed: bool) -> Option<String>;
}

// src/domain/session/restart.rs
pub enum Activity {
    /// In the middle of a turn, which nothing in TJ ends.
    Working,
    /// Between two turns. Its conversation last ran with this model and effort.
    Resting(Option<Setting>),
    /// It can't restart now without losing something, which this says.
    Unfit(&'static str),
}

// src/domain/session/restart/ports.rs
pub trait Restarts {
    /// Returns the one that counts: this one, or one already due that it doesn't replace. A lane's
    /// replaces a plain one, never the reverse.
    fn ask(&mut self, restart: &Restart, now: DateTime<Utc>) -> Result<Restart, SaveError>;
    fn due(&mut self, launch: TypedUuid<Launch>) -> Result<Option<Restart>, FindError>;
    fn state(&mut self, id: TypedUuid<Restart>) -> Result<Option<State>, FindError>;
    /// `Done`, `Replaced`, or `Failed` with why.
    fn end(&mut self, id: TypedUuid<Restart>, state: &State, now: DateTime<Utc>) -> Result<(), SaveError>;
    /// Why the last one failed, once, for the session's next door.
    fn take_failure(&mut self, launch: TypedUuid<Launch>) -> Result<Option<String>, SaveError>;
}
```

```rust
// src/session/startup/restart.rs, shortened: once a second while the client runs
self.look_after_subagents(…);
let Some(restart) = store.due(launch)? else { continue };
let running = match driver.activity(client, restart.conversation()).await {
    Ok(Activity::Resting(setting)) => setting,
    Ok(Activity::Working) => continue,
    Ok(Activity::Unfit(why)) => { self.end_restart(restart.id(), Failed(why)); continue }
    // "Not now": it is tried again for up to a minute, and the client carries on.
    Err(error) => { unreadable.or_give_up(error); continue }
};
// Everything that can fail is done first: the plugins, always-on text, skill list and notes are
// prepared again, on `restart.setting(running)`, and the driver writes the files its client reads.
let next = match self.prepare_next(driver, &restart, running, …) {
    Ok(next) => next,
    // The client stays open, the doors open, and the next one says why it didn't move.
    Err(error) => { self.end_restart(restart.id(), Failed(error)); continue }
};
// Preparing takes seconds, in which you may have sent a message or switched the model, or a lane's
// restart may have taken this one's place: then prepare again.
if self.due(launch) != Some(restart) || driver.activity(…).await != Resting(running) { continue }
if child.try_wait()?.is_some() { break } // you closed it yourself in that moment: it stays closed
next.closed = close(child);              // false when it had to be killed
let screen = next.take_over(driver);     // only now are the client's last words on record
self.open(screen);                       // in the same tab. The restart is now done
```

| Client | How TJ knows which conversation it has open | Working |
| --- | --- | --- |
| Claude | `sessionId` in `<profile>/sessions/<pid>.json` | Unless `status` is `idle`, or `shell`, which a session resting beside `tj watch` reads |
| Codex | The one the launcher resumed. In a new session, and after `/new`, the newest thread that carries this launch's label, found while it runs. A copy's history holds its original's label too, so a thread whose own record says it was forked counts only for the launch whose label is in the copy's first message | Unless its latest turn has a `task_complete` or `turn_aborted` event |

- TJ never ends a client mid-turn. While a restart is due, every door refuses new work but still answers a repeat, and TJ's other tools work.
- **Where the permissions come from.** Codex saves a switch at once (`thread_settings_applied`). Claude saves it with your next message, before its next call in a running turn, or as it closes. So an agent that asks for a subagent already has your switch on record.
  - TJ asks the client to close, and kills it after five seconds. What it left running is ended after that, and a failure there is reported and stops nothing.
  - A Claude that had to be killed comes back in plan mode, and the tab says so.
  - On Windows TJ asks with Ctrl+Break, which reaches only that client's own group of processes. Claude then saves its mode and closes, as on macOS and Linux.
  - Codex reads its own permissions back when it resumes. It opens a copy with your default ones, so TJ passes a copy the original's.
  - Codex 0.172 no longer takes the `untrusted` approval policy, which an older conversation may have recorded. A copy or a subagent of one can then only read, since no other policy asks as often.
- **A restart is silent while the old client is open.** It asks nothing, and keeps the answer this tab already gave on trusting the folder. What it has to say is printed once the old client has gone.
- **It is dropped** when TJ can't read what the client is doing for a minute in a row, when you opened another conversation inside Codex, or while Codex is in its own Plan mode, which a resume may not keep.
- **You are told why.** A person's `tj restart` waits and prints what happened. An agent reads it at its next door.
- Notices waiting for a Codex session join the first message, as on any resume today, and count as given only once the new client runs.

### 3.5 What each client is started with

```sh
# Claude, every session
claude … --disallowedTools Agent Workflow 'Bash(claude -p *)' 'Bash(claude * -p *)' \
        'Bash(claude --print *)' 'Bash(claude * --print *)' 'Bash(codex exec *)' 'Bash(codex * exec *)' \
        'Bash(codex e *)' 'Bash(codex * e *)' 'Bash(codex review *)' 'Bash(codex * review *)'
# Claude, a subagent
claude -p --model <family> --effort <effort> --disallowedTools Agent Workflow …
# Claude, a restart
claude --resume <session-id> --model <family> --effort <effort> "<prompt>"
# Claude, a copy: in a tab, and with -p as a subagent. TJ chooses the new ID
claude --resume <session-id> --fork-session --session-id <new-id> --model <family> --effort <effort> "<prompt>"

# Codex, every session
codex … -c agents.enabled=false -c features.multi_agent_v2=false \
        -c 'mcp_servers.codex_tui.command="/usr/bin/true"' -c mcp_servers.codex_tui.enabled=false \
        -c mcp_servers.tj.tool_timeout_sec=3600 \
        -c 'features.code_mode.direct_only_tool_namespaces=["mcp__tj"]'
# Codex, a subagent
codex exec --json -m <model> -c model_reasoning_effort=<effort> -c agents.enabled=false -c features.multi_agent_v2=false …
# Codex, a restart
codex --no-daemon -m <model> -c model_reasoning_effort=<effort> … resume <id> '<prompt>'
# Codex, a copy: in a tab, then as a subagent
codex --no-daemon -m <model> -c model_reasoning_effort=<effort> … fork <id> '<prompt>'
codex exec --json -m <model> -c model_reasoning_effort=<effort> … fork <id> -- '<prompt>'
```

- Ten environment variables, such as `ANTHROPIC_DEFAULT_OPUS_MODEL`, would change the model or effort behind the lane, and your shell, your settings or the repository's can set them. TJ passes each one empty in `--settings`, which wins over all three, on every launch it gives a model.
  - On Bedrock, Vertex or Foundry, which `CLAUDE_CODE_USE_BEDROCK` and its like turn on, the family's variable says which model `opus` is there. TJ then passes the one from your shell or your own settings, so a repository's never counts.
- `codex exec` also gets `--skip-git-repo-check` in a folder outside Git, where Codex refuses to start without it.
- The two `codex_tui` settings claim that name, so the model is not sent its `create_thread` tool, which takes a model.
- Codex has two kinds of subagent tools, and each of the first two settings alone leaves some models one of them ([#714](https://github.com/tjentic/tjentic/issues/714)).

### 3.6 Settings, and what you see

```toml
# .tjentic/config.toml, this repository's own, read at the default branch's tip
[lanes]
skill = "agent:lanes"
```

```text
$ tj lane
judged                session         work                             place      lane  model         reason
2026-12-25T09:12:40Z  claude:3575e8…  Read #497, #604 and #346         agents:l6  L6    Sonnet, low   inventory of three issues
2026-12-25T09:40:02Z  claude:3575e8…  Build the accepted design        here       L4    Opus, high    the design decides how

What each session's own turns spent, in thousands of tokens:

session         name            model         read  read again  wrote
claude:3575e8…  703 code lanes  Fable, xhigh   395        9198    161
                                Opus, high     512       14020    204
claude:81b2c0…  agents:l6       Sonnet, low     61         410      9
```

- It goes back seven days, or `--days` as many as you say.
- `read again` is what came from the model's cache, at a tenth of the price or less.
- A copy's own turns start after the fork. Claude writes the original's turns, with their token counts, into the copy's file too, so TJ leaves out each one whose message ID the original has. Codex writes only the copy's own.
- With no `skill`, no `.tjentic/` folder, or a folder you don't trust, whose plugins TJ doesn't load, TJ uses its own text: each lane's purpose and one line for each place.
- A named skill that the plugins a session did load don't hold stops the session from starting, naming it.

### 3.7 In an app, such as T3 Code

T3 Code keeps each chat's model itself and shows it above the message box. So TJ doesn't switch the agent behind its back. It asks T3 Code to, with T3 Code's own tools, and the chat always shows the model it runs on. The doors, the rule and the answers are the same as in a terminal. Only the last step differs:

| The agent answers | In a terminal | In T3 Code |
| --- | --- | --- |
| `here`, on another model | TJ restarts the tab once the turn ends | TJ sets the chat's model and queues "go on". Once the turn ends, T3 Code opens the chat on that model and sends the message |
| `agents:l1` to `agents:l6` | The tab's `tj` starts and ends it | A `tj` of its own does, beside the chat |
| `tab` | A new terminal tab | A new chat on the lane's model |
| `tab`, as a copy | A new terminal tab | T3 Code forks the chat. TJ sets the copy's model and sends it the task |
| Nothing: `tj restart` | TJ restarts the tab once the turn ends | TJ opens the client again once the turn ends, behind the same chat, and T3 Code sends "go on" |

**What TJ sends for `here`**

```json
{"tool": "t3_thread_configure", "arguments": {"threadId": "…", "modelSelection":
 {"instanceId": "claudeAgent", "model": "claude-opus-5-6", "options": {"effort": "high"}}}}
{"tool": "t3_thread_send", "arguments": {"threadId": "…", "mode": "queue", "clientRequestId": "b310…",
 "message": "TJ restarted this session: …"}}
```

What T3 Code does with these, tried on 0.1.18 with both clients and a fake model, 31 Dec 2026:

- **It takes them only while the chat's turn runs.** So TJ sends them as soon as the agent answers, not when the turn ends.
- **The running turn ends on the old model.** `queue` makes the message the next turn. T3 Code's usual way would put it into the running one.
- **The same `clientRequestId` is delivered once.** TJ uses the restart's own ID, so a repeated answer sends nothing twice.
- **A copy leaves out the turn that is running.** The `fork` argument says so there, so that the agent puts what it needs from that turn into the task.
- **A client that ends while a message is queued fails that turn.** So for `tj restart` TJ keeps the chat's connection open, and changes only what is behind it: Claude's process, or the one thread in Codex's, which can serve other chats.

T3 Code closes a chat's client and opens it again by itself, as `here` makes it. So a subagent there runs until it finishes, `stop` ends it or T3 Code closes, not until the chat's client does. Its agent calls `wait` for the answer, as in Codex: a chat gets no notice.

An app that gives TJ no such tools keeps its chats' models to itself. There `here` on another model is refused, saying why. After an agent's own `tj restart`, the chat goes on with your next message.

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| The agent keeps working after `End your turn` | Not closed: until its turn ends it can still edit files on the old model. Every door is refused meanwhile ([#794](https://github.com/tjentic/tjentic/issues/794)) |
| An agent starts a client from its shell | Claude refuses the forms above, which leave `claude plugin install` and paths such as `src/claude/` alone. Codex's default sandbox has no network, so a client in it can't reach a model. The program's full path, a script, and Codex with full access are not closed ([#795](https://github.com/tjentic/tjentic/issues/795)) |
| A skill forks its own subagent on its own model | Not closed in Claude ([#796](https://github.com/tjentic/tjentic/issues/796)) |
| A copy carries on with the original's work, which fills its history | Its first message says it is a copy, and what its one task is. A test holds that the message is there, not that every model obeys it |
| An agent forks to get away from a full context | It gains nothing: the copy is just as full. TJ doesn't stop it, and the reason is saved and shown |
| An agent describes work to get the lane it wants | The reason is saved and shown beside the lane |
| A restart can't be prepared, such as when a plugin can't be fetched | The client stays open and the restart is dropped. The next door says why, and the agent can ask again |
| An agent is given an item by another session, or its item's next stage, and starts without calling `lane` | Not closed: TJ can't stop work an agent does itself. `tj lane` shows the judgement nobody answered ([#797](https://github.com/tjentic/tjentic/issues/797)) |
| You pick a model with Claude's `/model`, and restart before sending a message | The restart uses the last turn's model, because Claude records the pick only as text for the screen. Yours prints the model it goes on with |
| Another process holds the store while the client closes | TJ waits up to a minute for it |
| The new client doesn't open after the old one has ended | The tab says why and prints the `tj recover` command that opens the conversation |
| You switch Claude's permission mode in the seconds it is writing the call that starts a subagent or a copy, or run `tj fork` yourself before sending anything | It starts with the mode before. `tj fork` prints the one it uses ([#798](https://github.com/tjentic/tjentic/issues/798)) |
| Claude freezes, so TJ kills it | It comes back in plan mode, and a build waits until you switch. Safe, but a nuisance |
| You reach Claude through a gateway that maps `opus` to a model of its own | TJ clears the mapping, as it clears any other ([#799](https://github.com/tjentic/tjentic/issues/799)) |
| The session closes with a restart still due | The restart is dropped, so nothing surprises you when you reopen it. After a crash, an agent that gives the same answer again gets it in its new tab |
| The agent's tool opens a tab with your own terminal command, and its session then closes | A short-lived `tj` starts the terminal and leaves it under no session, so it stays |
| Codex keeps the always-on standards it started with after a restart, and a copy keeps the original's | Codex applies new ones at its next compaction, a gap the [plan](../../plans/migration/PLAN.md#current-checkpoint) records. On-demand skills are new at once |
| A structural change to critical code is judged below L3 ([#346](https://github.com/tjentic/tjentic/issues/346)) | TJ can't tell that from a description. The named skill's rule on it is in front of the agent each time. #346 stays open |
| T3 Code sets the model and then refuses the message | The agent is told that the chat goes on on the new model with your next message |
| You delete the queued message in T3 Code, or send your own first | The next message, whoever sends it, runs on the new model, and the restart counts as done |
| T3 Code changes its tools | The call is refused, the chat stays as it is, and the agent is told why. A test holds the calls TJ makes, not what a later T3 Code does with them |
| A usage limit on the lane's model | The next best model takes the work, as [usage limits](../usage-limits.md) says. `here` and a subagent stay on their own client |

---

## 5. Tests

| Case | Passes when | Tier | Done when |
| --- | --- | --- | --- |
| The rule | `here` stays on the lane's own model and moves from any other, also after `tj recover` or `/model` | Unit, `judgement.rs` | 5 |
| One answer | A second answer, another session's, one at another door and a late one are refused. The same answer again, two at once, one after TJ stopped between saving it and acting on it, and one sent while a restart is due, done or failed leave one item, one tab, one subagent and one restart | Integration, on the real store; unit for a late one | 3 |
| Every door asks | Each door's first call starts, creates, links and offers nothing. The same call with an answer does it, once. The same call with another lane is accepted. After `/clear`, the item belongs to the new conversation, notices for each one the tab had arrive, and the new one can judge an item given to any of them. A tab that couldn't be offered is refused before its answer is saved. Codex starts work after `/new`, and none after `/fork` | Integration, `tests/it/judgements`; native for Codex | 3, 8 |
| Named skill | The text is the named skill's at the pin the session loaded, and TJ's own with none named. A session whose plugins lack the skill doesn't start | Integration | 4 |
| A subagent's lane | Its requests carry the lane's model and effort where your own settings set another. Each variable that would change them is cleared, whether your shell, your settings or the repository's set it | Native, both clients; unit for each variable | 1 |
| A subagent's standards | Its first request lists the project's skills and carries the always-on text | Native, both clients | 1 |
| A subagent's life | It finishes through its parent's restart, and holds off sleep. It ends when the tab closes. A Claude tab gets a notice that it finished or failed, and `wait` then returns the result or the reason, also after `/clear` or a crash. It has the permissions its parent last recorded. A refused call is named in its result. It is refused in a plain `claude`. `wait` and `stop` from any other session, and its own `tj lane` and `tj restart`, are refused | Integration, a dummy client; native for the refused call and the notice | 1, 6 |
| No native subagents | The model is sent no subagent tool, and a forced call starts nothing | Native, both clients, Codex on a model that has `multi_agent_v2` | 2 |
| A tab's lane | As a subagent's | Native, both clients, in the forked tab | 1 |
| Move | After `here` on another lane, the next turn's request carries that lane's model and effort, and the history | Native, both clients | 5, 6, 7 |
| Restart | `tj restart` from an agent waits for its turn to end, then the conversation carries on in the same tab with a skill selected since it started, always-on ones included in Claude. From a person it opens at rest. After a lane move it keeps that lane, and it works twice in a row. A session switched to plan mode comes back in plan mode, with nothing sent since, and in plan mode when Claude had to be killed. A Codex session keeps its own permissions after your settings changed. When preparing fails, the client stays open. One whose client has another conversation open is dropped, and says so. A closed session and one TJ didn't start are refused | Native, both clients; the refusals and failures with a dummy client | 11 |
| Fork | Forked in the middle of the original's turn, the copy's first request carries the history, the lane's model and effort, and TJ's whole first message. The original finishes its turn without the copy's messages and keeps its item. In a tab, as a subagent, and from another worktree | Native, both clients | 12, 13 |
| A forked tab | It owns the item it was given. In both tabs, `here` and `tj restart` then act on that tab's own conversation | Native, both clients | 11, 12 |
| Refused forks | A tab for an item the original owns, that item taken later by the copy or by a copy of the copy, an agent's `--from`, and `--subagent` from a plain shell | Integration | 12, 13 |
| `here` in an app | During the turn that answers, the app is asked once to set the chat's model and once to queue the message, whatever is answered again. A refusal is told to the agent, and the chat can answer again. The next message ends the wait, whoever sends it | Native, both clients, against a stand-in for T3 Code's tools |
| A copy in an app | The app is asked to fork the chat, set the copy's model and send it the task, and the copy takes the handoff. The original keeps its item | As above |
| A subagent in an app | It gets the lane's model and its parent's permissions, finishes after the chat's client was closed and opened again, and ends with the app. `wait` returns what it said | Native, both clients |
| `tj restart` in an app | The next message reaches a client opened since with the same history, a skill selected since and what the app had set, and the app sees no break. When preparing fails, the client stays open | Native, both clients |
| Ways round | Each one section 4 leaves open has a work item naming the client, its version and the case that would close it | By hand: [#794](https://github.com/tjentic/tjentic/issues/794) to [#799](https://github.com/tjentic/tjentic/issues/799) | 10 |
| Shown | `tj lane` lists each judgement, and what each session's own turns spent. A copy's start at nothing | Integration | 9 |

These have no test of their own:

- A restart that is dropped after a minute in which TJ can't read what the client does, or while Codex is in its Plan mode.
- A message you send, a model you switch to, or a lane's restart that is asked for, in the seconds a restart is being prepared.
- A subagent in a folder outside Git, a restart in a folder you didn't trust, and TJ's background runtime updating while a subagent works.

---

## 6. Running it

- **Needs:** [#722](https://github.com/tjentic/tjentic/pull/722), whose folders it uses, then [#732](https://github.com/tjentic/tjentic/pull/732), which makes an update keep the store's records.
- **Update:** `tj` updates itself as usual. The three new tables, and a column each for what a launch and a handoff's tab copy, are one migration, added after the last on `main`, so the store keeps its records and no session has to close. `lane_decisions` stays, and handoffs keep using it.
- **Sessions already open** carry on, but TJ's own tools in them stop, as #732 says, and they keep their client's own subagent tool. `tj recover` reopens each one with this design in force.
- **Rollback:** revert the pull request, close `tj`, and put back the copy the update made, as #732 describes. What was recorded since the update is lost.

---

## 7. Delivery

One pull request, [#755](https://github.com/tjentic/tjentic/pull/755), in this order. It holds these pages too, as Tommy agreed on 25 Dec 2026, so the design and its code are reviewed and merged together. Each step leaves the checks passing.

1. The judgement, its service and table, `[lanes] skill`, `tj lane` and the `lane` tool for `tab`, and the handoff asking first.
2. Restarting: the split of `processes/ending.rs` by platform and the proper close on Windows, the module, `activity()`, the launcher and `tj restart`, for both clients. Then `here`.
3. Subagents on Claude, then on Codex, with `wait`, `stop` and the launch arguments that switch off the clients' own.
4. Forks: the module, `tj fork` and the `lane` tool's `fork`, in a tab and as a subagent.
5. The other doors: `create_item`, `tj item create` and `tj sessions link`.
6. The listing, with what each session's own turns spent.
7. `docs/lanes/README.md`, the plan's lines, a work item for each way round left open, and [one](https://github.com/tommystandards/agent/issues/87) in the lanes skill's publisher for its text on the three places.

Apps come in a second pull request, [#1035](https://github.com/tjentic/tjentic/pull/1035), after TJ's part between an app and the agent, as [that design](../anywhere/design.md) says. Its order:

1. `here`, `lane` and `create_item`'s answer, for both clients.
2. `tab`, and a copy through T3 Code's fork.
3. Subagents, `wait` and `stop`.
4. `tj restart`.
5. `docs/lanes/README.md` and the plan's lines, and this page marked Built.

---

## 8. Rust checklist

The code above answers modules, names, state, behaviour, ports and error enums.

<details>
<summary>The other items</summary>

| Item | Answer |
| --- | --- |
| Crates | One package, unchanged |
| Visibility | The domain modules are `pub` in the library; `cli` items stay `pub(super)` |
| Wiring | `main` reads the clock and the caller once and passes them in; `cli` builds the store, skill and runner adapters |
| Values | A judgement's `Reason`: never empty, built by `new`, with its own error |
| Entities | `Judgement`, `Subagent` and `Restart`, each with a `TypedUuid<Self>`, private fields and `restore`. What an answer starts takes the judgement's ID |
| Aggregates | A `Subagent` names its judgement by ID, and a `Restart` its launch |
| Events | None |
| Wire and row types | The tools' argument structs in `cli::mcp`, where `agents:l6` becomes `Place::Subagent` and its lane, the rows in `sqlite`, and what each client prints or records, in its own folder; no domain type derives serde |
| Storage | Diesel on SQLite. `Judgements::answer` is one conditional write in one transaction |
| Panics | None new |
| Crates compared | `send_ctrlc` closes a client on Windows. `windows-sys` alone needs unsafe code, which this crate forbids; `cosca`, `processkit` and `tokio-process-tools` start the process themselves; `windows-kill` needs a C++ compiler; `winsafe` and `process-wrap` don't offer it. In tests only, `portable-pty` and `vt100` give both clients a terminal on every system, where `tmux` has none on Windows |
| Toolchain | Unchanged, no `unsafe` |

</details>

---

## 9. Open questions

- [ ] When you pick a model yourself, does the next judgement on another lane change it? (owner: Tommy) *Recommendation, and what is built until he says otherwise:* yes, and TJ says so. One manual pick would otherwise switch lanes off for the rest of the conversation.

Not verified: subscription accounts, whether Codex lets go of a conversation when you open another inside it, Bedrock and the other providers, a `wait` longer than 620 s on Codex, Claude's `status` while it waits on a permission prompt, any app but T3 Code, and what a copy's first turn costs on the same model and on another. Code read at `030c9f3`, 25 Dec 2026.
