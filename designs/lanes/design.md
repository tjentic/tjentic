# Design: lanes that TJ's code runs

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 25 Dec 2026, with his two additions the same day: one restart module with `tj restart`, and `tj fork` |
| Requirements | [Lanes that TJ's code runs](./requirements.md) |
| Work item | [#703](https://github.com/tjentic/tjentic/issues/703) |
| Builds on | The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), decisions [D2 and D6](../core.md#decisions-before-building), and [TJ with any agent, anywhere](../anywhere/design.md), whose folders it uses |
| Tested | Claude Code 2.1.332 and Codex 0.172.0, on macOS, against a fake model, 24 and 25 Dec 2026. [What was not](#9-open-questions) |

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
{"tool": "lane", "arguments": {"judgement": "j_a771", "place": "agents:l6",
 "reason": "inventory of three issues"}}
{"tool": "lane", "arguments": {"judgement": "j_b310", "place": "tab", "fork": true, "tab_title": "Code decides lanes",
 "lane": "L2", "reason": "a side topic that rests on what Tommy said here"}}
{"tool": "wait", "arguments": {"agent": "a_41", "seconds": 600}}
{"tool": "stop", "arguments": {"agent": "a_41"}}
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
    Tab { title: Title, context: Context },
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
    Stay,
    /// It stays in the conversation, which restarts on this model and effort before its next turn.
    Move(Setting),
    Subagent { setting: Setting, context: Context },
    Tab { setting: Setting, title: Title, context: Context },
}

impl Answer {
    /// `running` is what the conversation runs on now, as its client last recorded it.
    fn outcome(self, running: Option<&Setting>, ladder: &Ladder, client: Client) -> Outcome {
        let setting = ladder.setting(self.lane, client).clone();
        match self.place {
            Place::Here if running == Some(&setting) => Outcome::Stay,
            Place::Here => Outcome::Move(setting),
            Place::Subagent { context } => Outcome::Subagent { setting, context },
            Place::Tab { title, context } => Outcome::Tab { setting, title, context },
        }
    }
}
```

- The agent gives a lane, never a model. `Ladder` is today's table, from your own settings.
- `agents:l6` says the place and the lane at once: a subagent, on L6. The `lane` tool lists all six with what each is for, so an agent picks one as it picks any agent. `here` and `tab` take a separate `lane`.
- The rule compares what is running, not what TJ last set, because `tj recover` or `/model` may have changed it.

**Restarting a session, one way for everything**

```rust
// src/domain/session/restart.rs

/// A restart a session is due: the same conversation, in the same tab, between turns.
pub struct Restart {
    id: TypedUuid<Restart>,
    conversation: Handle,
    reason: Reason,
}

pub enum Reason {
    /// Its work was judged `here`, on another lane. The store takes one for each judgement.
    Lane { judgement: TypedUuid<Judgement>, setting: Setting },
    /// Its own agent ran `tj restart`, and carries on after it.
    Agent,
    /// A person ran `tj restart`, and types next.
    Person,
}

impl Restart {
    /// What the client starts with next: `fresh`, prepared again from the repository as it is
    /// now, on the model and effort the conversation runs on, unless the reason changes them.
    pub fn start(&self, fresh: Start) -> Start {
        let (setting, prompt) = match &self.reason {
            Reason::Lane { setting, .. } => (Some(setting.clone()), Some(CONTINUE.to_owned())),
            Reason::Agent => (fresh.setting.clone(), Some(CONTINUE.to_owned())),
            Reason::Person => (fresh.setting.clone(), None),
        };
        Start { conversation: Conversation::Resume(self.conversation), setting, prompt, ..fresh }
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
- Only a session whose launcher is running can restart. For any other, `tj restart` and `here` on another model are refused and name `tj recover`.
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
    from: Handle,
    into: Destination,
}

pub enum Destination {
    Tab,
    Subagent,
}

impl Fork {
    /// `fresh` is prepared as for any new tab or subagent, so it holds the task, the lane's
    /// model and effort, and the launch's label. The copy gets the original's history as well.
    pub fn start(&self, fresh: Start) -> Start {
        let place = match self.into {
            Destination::Tab => TAB,
            Destination::Subagent => SUBAGENT,
        };
        let task = fresh.prompt.as_deref().unwrap_or_default();
        let prompt = Some(format!("{COPY} {place}\n{}\n\n{task}", fresh.label));
        Start { conversation: Conversation::Fork(self.from), prompt, ..fresh }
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
│   ├── lane/judgement.rs      # new: a judgement, its answer and the rule above
│   ├── lane/service.rs        # new: ask and answer, the one path every door calls
│   ├── lane/ports.rs          # new: where judgements are saved, and the text to judge from
│   ├── subagent.rs            # new: a subagent TJ started, and its state
│   ├── subagent/ports.rs      # new: where subagents are saved, and what runs one
│   ├── session/restart.rs     # new: the restart module above
│   ├── session/fork.rs        # new: the fork above
│   └── session/ports.rs       # changed: a driver says what its client does now
├── cli/
│   ├── lane.rs                # new: `tj lane`: asks, answers, and lists judgements
│   ├── restart.rs, fork.rs    # new: `tj restart` and `tj fork`
│   ├── subagent.rs            # new: the hidden command that runs one subagent to its end
│   ├── mcp.rs                 # changed: the lane, wait and stop tools; create_item asks first
│   └── items.rs, sessions.rs, handoff.rs   # changed: ask first when an agent calls them
├── agents/
│   ├── prepare.rs             # changed: restarts the client when one is due, the only code that does,
│   │                          # and opens a tab as a copy when its handoff says so
│   ├── claude.rs, codex/      # changed: the launch arguments, and what the client does now
│   ├── codex/binding.rs       # changed: finds a copy's own thread
│   └── claude/subagent.rs, codex/subagent.rs   # new: runs a subagent on each client
├── processes/ending.rs        # changed: closes a client, and says whether it closed by itself
│   ├── ending/unix.rs         # new file for today's code: macOS and Linux
│   └── ending/windows.rs      # new file for today's code, which gains a proper close
├── project/lanes.rs           # new: reads `[lanes] skill` at the default branch's tip
└── sqlite/judgements.rs, subagents.rs, restarts.rs   # new: a table each
    sqlite/handoffs.rs         # changed: a handoff names its judgement, and what its tab copies
migrations/<date>_lanes/       # new: three tables and those two columns, added to the store you have
docs/lanes/README.md           # new: how it works, written from the code as built
```

- Code that differs by platform sits in a file for each platform, behind one shared interface. Tommy asked for that on 25 Dec 2026. The files this build doesn't touch are [#754](https://github.com/tjentic/tjentic/issues/754).

### 1.2 Decisions

Each is decided. Tommy accepted the design on 25 Dec 2026. The subagent's permissions and the saved tables came out of its reviews, and he accepted both that day too ("yep").

| Decision | Instead of | Why | What it costs |
| --- | --- | --- | --- |
| Every start asks first: the first call returns the skill, the second does the work | A rule in the always-on text, which agents forgot | The skill is in front of the agent at that moment, every time | About 1,000 tokens a judgement |
| The clients' own subagent tools are off, and TJ starts each subagent as a headless run | Real `agents:l1` to `agents:l6` agents inside each client. Claude can hold those to a model, though not a project's own agent files. Codex can't: its agent can still name another model | It forces the judgement and the lane's model in both clients | Subagents leave Claude's own list and show in `tj sessions`. No typing to a running one yet |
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
   {"judgement": "j_9f2c", "skill": "…the named skill's text…",
    "next": "Call create_item again with the same arguments and judgement, place, lane and reason."}
   ```
2. **It calls again with its answer.** TJ creates the item, and restarts the session on Fable once its turn ends.

   ```json
   {"tool": "create_item", "arguments": {"title": "Design tj design", "owner": "self", "type": "Task",
    "judgement": "j_9f2c", "place": "here", "lane": "L1", "reason": "consequential design"}}
   ```
   ```text
   Created #731, which this session owns.
   End your turn: this conversation restarts on L1 · Fable, xhigh · consequential design.
   ```
3. **It needs three long issues read.** It asks, and answers `agents:l6`.

   ```text
   Started agents:l6 as a_41 · Sonnet, low · inventory of three issues.
   ```
4. **A side topic comes up: who decides an agent's lane?** It needs an item and a back-and-forth of its own, and what Tommy has said here. The agent asks through `create_item`, and answers `tab` with `fork`, `L2`.

   ```text
   Created #703, for the new tab.
   Opened "Code decides lanes" on L2 · Opus, xhigh, as a copy of this conversation.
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
| `create_item`, `tj item create` and `tj sessions link`, when the session would own the item | Asks. Creates and links nothing | `here`: creates or links it, then stays or moves. `tab`, with a `tab_title`: creates it with no owner, then offers it to a new tab, a copy with `fork`. A subagent is refused, because it does only part of an item |
| An item another session gives this one, with `owner` | TJ saves the judgement and sends only a notice, with the call to make: `lane` with that judgement. That call returns the skill | As the `lane` tool |
| An agent's `tj handoff`, with every option it has today | Asks. Offers nothing | `tab`: makes the offer on that lane |
| An agent's `tj fork`, for a task or an item nobody owns | Asks. Copies nothing | `tab`: makes the offer, as a handoff. `agents:l1` to `agents:l6`: starts it. Each on that lane, as a copy |
| `tj design`, when a design is accepted | The same, with `Work::Stage` | As the `lane` tool |

- A person's `tj handoff`, `--retry` and `--cancel` ask nothing. A person's `tj fork` runs on the conversation's own model, or on the `--lane` they give.
- Nor does a tab's new session: its handoff was judged.
- An answer counts only at the door that asked. Any other door refuses it and names the call to repeat. The repeat holds the first call's arguments. The answer's own fields, from `judgement` to `fork`, don't count, and nor do a lane and reason given too early.
- Each door takes its caller from the client's live record, not from the ID the client started with. So an item taken after `/clear` belongs to the conversation that took it. `watch_pull_request` does the same.
- `tj watch` serves every conversation its tab has had open, so nothing already waiting is lost after `/clear`. TJ's own message to go on after a sleep goes to the one open now.
- TJ saves which conversation a copy was made from. It refuses a copy the items of every conversation it descends from, at every door and in `watch_pull_request`.
- A conversation you open inside Codex with its own `/resume` or `/fork` isn't one TJ opened. The doors and `tj restart` are refused there, and name `tj recover`.
- Work for another repository goes through `tj handoff` in that repository's folder, as today.
- A subagent, a copy or not, is refused at every door, and by `tj restart`: TJ knows its conversation. One level deep, as the core design says.

### 3.2 A judgement, asked once and answered once

```rust
// src/domain/lane/judgement.rs
pub struct Judgement {
    id: TypedUuid<Judgement>,
    asker: session::Handle, // the conversation its client has open now, also after /clear
    work: Work,
    call: Call, // the door that asked, and a digest of its arguments, which the answer repeats, its own fields apart
    state: State,
}

#[derive(PartialEq, Eq)]
pub enum Work {
    Task(String),
    /// A work item the session would own, by its title.
    Item(String),
    /// An item another session gave it.
    Given(item::Name),
    /// An item's next stage, which another command declares, such as a design's build.
    Stage { item: item::Name, stage: Stage },
}

pub enum State {
    /// Its notice is sent, and nobody has called `lane` yet, which `tj lane` shows.
    Noticed { at: DateTime<Utc> },
    /// The agent has the skill. The answer is due from here.
    Asked { at: DateTime<Utc> },
    Answered { answer: Answer, outcome: Outcome, at: DateTime<Utc> },
}

// src/domain/lane/service.rs
pub fn ask(judgements: &impl Judgements, skill: &impl Skill, asker: session::Handle, work: Work,
    call: Call, now: DateTime<Utc>) -> Result<Asked, AskError> { … }

pub struct Asked { pub judgement: TypedUuid<Judgement>, pub skill: String }

pub fn answer(judgements: &impl Judgements, ladder: &Ladder, by: &session::Handle,
    running: Option<&Setting>, judgement: TypedUuid<Judgement>, call: &Call,
    answer: Answer, now: DateTime<Utc>) -> Result<Outcome, AnswerError> { … }

#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error("no such judgement; ask again")]
    Unknown,
    #[error("another session asked for this judgement")]
    NotYours,
    #[error("another call asked for this judgement; repeat that call with the answer")]
    OtherCall,
    #[error("this judgement was already answered differently")]
    Answered,
    #[error("this judgement is more than 10 minutes old; ask again")]
    Expired,
    #[error("cannot read the judgement")]
    Find(#[source] FindError),
    #[error("cannot save the answer")]
    Save(#[source] SaveError),
}

// src/domain/lane/ports.rs
pub trait Judgements {
    fn add(&self, judgement: &Judgement) -> Result<(), SaveError>;
    fn find(&self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError>;
    /// Saves the answer in one transaction, only while there is none: `false` when there is.
    fn answer(&self, judgement: &Judgement) -> Result<bool, SaveError>;
}

/// The text an agent judges from: the repository's named skill, or TJ's own.
pub trait Skill {
    fn text(&self) -> Result<String, SkillError>;
}
```

- **A repeat is safe.** Each thing a judgement starts, whether an item, a link to one, a tab, a subagent or a restart, is saved under the judgement's ID, which the store takes once. So the same answer sent again returns what exists and starts only what is missing.
  - An item keeps the request ID TJ already saves for it, which the same call always gives, so it needs no new column.
  - A restart keeps its judgement after it is done or has failed. A repeat then says which, and never queues another.
- The `lane` tool's second call names only the judgement, so there only the door is compared.

### 3.3 A subagent

```rust
// src/domain/subagent/ports.rs
pub trait Runner {
    /// Runs `start` headless to its end. `start` is prepared as a session's is, so it holds the
    /// same plugins at their pins, the always-on standards, and its parent's permissions.
    async fn run(&mut self, start: &Start) -> Result<Finished, RunError>;
}

pub struct Finished {
    pub message: String,
    /// Each call the client refused because it needed your yes.
    pub refused: Vec<String>,
}
```

- **The launcher starts it, not the client.** The door saves the subagent, and within a second the launcher starts `tj subagent <id>`, a small TJ process that runs the client and saves the result. So it outlives the tool call, its parent's restart, which ends everything under the client, and an update of TJ's background runtime.
- **It belongs to the tab that started it,** also after `/clear`. `wait` reads the saved result and `stop` ends it.
  - After a crash, both also work in the tab `tj recover` opens, for the conversation that started it and for the last one the old tab had open. The launcher saves that one with the subagent whenever it changes.
  - They are refused anywhere else, a copy included.
- Where no launcher of this version runs, as in a plain `claude` or a tab opened before the update, `agents:l1` to `agents:l6` are refused and name `tj recover`.
- If its process ends with no result, as when its client fails to start, the launcher saves that as the result, with the reason. After a crash took the launcher too, `tj recover` does.
- When it finishes or fails, the tab gets a notice through `tj watch`, which [D4](../core.md#decisions-before-building) allows for this. That is Claude's tab: Codex can't be woken, so its agent calls `wait`.
- It holds off sleep while it runs, as a turn does.
- When the session ends for good, its launcher stops its subagents. If the launcher was killed, the runtime does, as it ends the client today.

### 3.4 The launcher

```rust
// src/domain/session/ports.rs
pub trait Driver {
    // … today's items …
    type ActivityError: std::error::Error + Send + Sync + 'static;
    /// What the client does now; `None` before its first message.
    async fn activity(&mut self) -> Result<Option<Activity>, Self::ActivityError>;
    /// All of a start that can be done while the old client still runs.
    async fn ready(&mut self, start: &Start) -> Result<Ready, ReadyError>;
    async fn open(&mut self, ready: Ready, permissions: Permissions) -> Result<Child, OpenError>;
    /// The permissions it last recorded. A subagent and a copy start with these, read as they start.
    fn permissions(&self, of: &Handle) -> Result<Permissions, PermissionsError>;
}

/// Claude's strictest is plan mode. Codex's is read-only, and asks.
pub enum Permissions { Claude(Mode), Codex { approval: Approval, profile: Profile } }

impl Permissions {
    /// Whether these hold a switch you made at rest, once the client has gone. Codex records one
    /// at once. Claude does as it closes, so one that had to be killed may not have.
    fn certain(&self, closed: bool) -> bool {
        matches!(self, Self::Codex { .. }) || closed
    }
}

/// Today's `history::claude::Activity`, for either client.
pub struct Activity {
    /// The conversation it has open now, which `/clear` and `/new` change.
    pub conversation: Handle,
    pub working: bool,
    /// The model and effort of its last turn: Claude's transcript, or Codex's rollout.
    pub running: Option<Setting>,
}

pub trait Restarts {
    /// Saves one for its conversation. A `Lane` one replaces a plain one, never the reverse.
    fn ask(&self, restart: &Restart) -> Result<(), AskError>;
    fn due(&self, conversation: &Handle) -> Result<Option<Restart>, FindError>;
    fn done(&self, restart: TypedUuid<Restart>) -> Result<(), DoneError>;
    /// Drops one that couldn't be prepared, and keeps why for the session's next door.
    fn fail(&self, restart: TypedUuid<Restart>, why: &dyn std::error::Error) -> Result<(), FailError>;
    /// Drops what a closed session was still due.
    fn clear(&self, conversation: &Handle) -> Result<(), ClearError>;
}
```

```rust
// src/agents/prepare.rs, once a second while the client runs. A read that fails means "not now":
// it is tried again for up to a minute, and the client carries on.
subagents.start_waiting();
let Some(activity) = driver.activity().await else { continue };
if activity.working { continue }
let Some(restart) = restarts.due(&activity.conversation) else { continue };
// Everything that can fail is done first: the conversation has something saved to resume, the
// plugins, always-on text, skill list and notes are prepared again, and the driver writes the
// files its client reads.
let ready = match prepare(&folder, &activity).await {
    Ok(fresh) => driver.ready(&restart.start(fresh)).await,
    Err(error) => Err(error.into()),
};
let ready = match ready {
    Ok(ready) => ready,
    // The client stays open, the doors open, and the next one says why it didn't move.
    Err(error) => { restarts.fail(restart.id(), &error); continue }
};
// Preparing takes seconds, in which you may have sent a message: then wait for that turn too.
if !driver.still_resting(&activity).await { continue }
if client.exited() { break }   // you closed it yourself in that moment: it stays closed
let closed = client.close().await; // false when it had to be killed
// Only now: Claude records a mode you switched to as it closes, and Codex lets one process at a
// time write a conversation. Permissions TJ can't be sure of become the strictest there are.
let permissions = match driver.permissions(&activity.conversation) {
    Ok(last) if last.certain(closed) => last,
    _ => Permissions::strictest(client.kind()),
};
client = driver.open(ready, permissions).await?;   // in the same tab. The restart is now done
```

| Client | The conversation it has open | Working |
| --- | --- | --- |
| Claude | `sessionId` in `<profile>/sessions/<pid>.json` | Unless `status` is `idle`, or `shell`, which a session resting beside `tj watch` reads |
| Codex | The one the launcher resumed. In a new session, and after `/new`, the newest thread that carries this launch's label, found while it runs, as a handoff's recipient is today. A copy's history holds its original's label too, so a thread that Codex says was forked counts only for the launch that asked for that copy, and only with that launch's own label in the first message after the fork | Unless its latest turn has a `task_complete` or `turn_aborted` event |

- TJ never ends a client mid-turn. While a restart is due, every door refuses new work but still answers a repeat, and TJ's other tools work.
- **Where the permissions come from.** Codex saves a switch at once (`thread_settings_applied`). Claude saves it with your next message, before its next call in a running turn, or as it closes. So an agent that asks for a subagent already has your switch on record.
  - `close` asks the client to close, and kills it after five seconds. What it left running is ended after that, and a failure there is reported and stops nothing.
  - A Claude that had to be killed comes back in plan mode, and the tab says so.
  - On Windows TJ kills every client today. This build gives it a proper close there, tested on CI's Windows machine, so your mode comes back as on macOS. If Windows turns out to have none, Claude always comes back in plan mode there, which Tommy accepted on 25 Dec 2026.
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
codex … -c agents.enabled=false --disable multi_agent_v2 \
        -c 'mcp_servers.codex_tui.command="/usr/bin/true"' -c mcp_servers.codex_tui.enabled=false \
        -c mcp_servers.tj.tool_timeout_sec=3600 \
        -c 'features.code_mode.direct_only_tool_namespaces=["mcp__tj"]'
# Codex, a subagent
codex exec -m <model> -c model_reasoning_effort=<effort> -c agents.enabled=false --disable multi_agent_v2 …
# Codex, a restart
codex resume --no-daemon <id> -m <model> -c model_reasoning_effort=<effort> '<prompt>'
# Codex, a copy: in a tab, then as a subagent
codex fork --no-daemon <id> -m <model> -c model_reasoning_effort=<effort> '<prompt>'
codex exec -m <model> -c model_reasoning_effort=<effort> … fork <id> '<prompt>'
```

- Every launch TJ gives a model, so a tab, a subagent and a restart, runs without the ten variables `tj review` already removes (`OVERRIDES`), such as `ANTHROPIC_DEFAULT_OPUS_MODEL`, which would change the model or effort behind the lane. A settings file can set them too, yours or the repository's, so TJ also passes each one empty in `--settings`, which wins over both.
  - On Bedrock, Vertex or Foundry, which `CLAUDE_CODE_USE_BEDROCK` and its like turn on, the family's variable says which model `opus` is there. TJ then passes the one from your shell or your own settings, so a repository's never counts.
- `codex exec` also gets `--skip-git-repo-check` in a folder outside Git, where Codex refuses to start without it.
- The two `codex_tui` settings claim that name, so the model is not sent its `create_thread` tool, which takes a model.
- `--disable multi_agent` and `--disable multi_agent_v2` alone, as the plan records, leave current Codex models their subagent tools ([#714](https://github.com/tjentic/tjentic/issues/714)).

### 3.6 Settings, and what you see

```toml
# .tjentic/config.toml, this repository's own, read at the default branch's tip
[lanes]
skill = "agent:lanes"
```

```text
$ tj lane
SESSION                WORK                        WHERE     LANE  RAN ON         WHY
703 code decides lanes design tj design            here      L1    Fable, xhigh   consequential design
703 code decides lanes read #497, #604 and #346    agents:l6 L6    Sonnet, low    inventory of three issues
703 code decides lanes its own turns                               Fable, xhigh   42 calls, 310k tokens
```

- A subagent reads as `agents:l6` wherever it is shown, with its ID, such as `a_41`, where two could be mixed up.
- A copy's own turns start after the fork. Claude writes the original's turns, with their token counts, into the copy's file too, so TJ leaves out each one whose message ID the original has. Codex writes only the copy's own.
- With no `skill`, no `.tjentic/` folder, or a folder you don't trust, whose plugins TJ doesn't load, TJ uses its own text: each lane's purpose and one line for each place.
- A named skill that the plugins a session did load don't hold stops the session from starting, naming it.

### 3.7 In an app, such as T3 Code

TJ's part sits between the app and the agent there, so there is no terminal screen to restart. The doors, the rule and `Restart` are the same. Only the last step differs:

| | In a terminal | In an app |
| --- | --- | --- |
| Claude, `here` on another model | Resume in the same tab | `set_model`, then `apply_flag_settings {"effortLevel": …}`, in the same chat |
| Codex, `here` on another model | Resume in the same tab | `thread/settings/update` with the model and effort, in the same chat |
| `tj restart` | Resume in the same tab | Resume in a new process behind the same chat |
| `tab` | A new terminal tab | A new chat, opened as a handoff is |
| `tab`, as a copy | A new terminal tab | A new chat: Claude as above, Codex through `thread/fork` |

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| The agent keeps working after `End your turn` | Not closed: until its turn ends it can still edit files on the old model. Every door is refused, and the listing shows what the turn spent. A work item records it |
| An agent starts a client from its shell | Claude refuses the forms above, which leave `claude plugin install` and paths such as `src/claude/` alone. Codex's default sandbox has no network, so a client in it can't reach a model. The program's full path, a script, and Codex with full access are not closed: a work item each |
| A skill forks its own subagent on its own model | Not closed in Claude: a work item |
| A copy carries on with the original's work, which fills its history | Its first message says it is a copy, and what its one task is. A test holds that the message is there, not that every model obeys it |
| An agent forks to get away from a full context | It gains nothing: the copy is just as full. TJ doesn't stop it, and the reason is saved and shown |
| An agent describes work to get the lane it wants | The reason is saved and shown beside the lane |
| A restart can't be prepared, such as when a plugin can't be fetched | The client stays open and the restart is dropped. The next door says why, and the agent can ask again |
| An agent is given an item by another session, or its item's next stage, and starts without calling `lane` | Not closed: TJ can't stop work an agent does itself. `tj lane` shows the judgement nobody answered. A work item |
| You pick a model with Claude's `/model`, and restart before sending a message | The restart uses the last turn's model, because Claude records the pick only as text for the screen. `tj restart` prints the model it uses |
| The new client doesn't open after the old one has ended | The tab says why and prints the `tj recover` command that opens the conversation |
| You switch Claude's permission mode in the seconds it is writing the call that starts a subagent or a copy, or run `tj fork` yourself before sending anything | It starts with the mode before. `tj fork` prints the one it uses. A work item |
| Claude freezes, or Windows has no proper way to close it, so TJ kills it | It comes back in plan mode, and a build waits until you switch. Safe, but a nuisance |
| You reach Claude through a gateway that maps `opus` to a model of its own | TJ clears the mapping, as it clears any other. A work item |
| The session closes with a restart still due | The restart is dropped, so nothing surprises you when you reopen it |
| Codex keeps the always-on standards it started with after a restart, and a copy keeps the original's | Codex applies new ones at its next compaction, a gap the [plan](../../plans/migration/PLAN.md#current-checkpoint) records. On-demand skills are new at once |
| A structural change to critical code is judged below L3 ([#346](https://github.com/tjentic/tjentic/issues/346)) | TJ can't tell that from a description. The named skill's rule on it is in front of the agent each time. #346 stays open |
| A usage limit on the lane's model | Unchanged: [#617](https://github.com/tjentic/tjentic/issues/617) falls back to the next best model |

---

## 5. Tests

| Case | Passes when | Tier | Done when |
| --- | --- | --- | --- |
| The rule | `here` stays on the lane's own model and moves from any other, also after `tj recover` or `/model` | Unit, `judgement.rs` | 5 |
| One answer | A second answer, another session's, one at another door and a late one are refused. The same answer again, two at once, one after TJ stopped between two steps, and one sent while a restart is due, done or failed leave one item, one tab, one subagent and one restart | Integration, on the real store | 3 |
| Every door asks | Each door's first call starts, creates, links and offers nothing. The same call with an answer does it, once. The same call with another lane is accepted. After `/clear`, the item belongs to the new conversation, and notices for either one arrive | Integration, `tests/it/lanes.rs` | 3, 8 |
| Named skill | The text is the named skill's at its pin, and TJ's own with none named, no `.tjentic/` or an untrusted folder | Integration | 4 |
| A subagent's lane | Its requests carry the lane's model and effort when its task asks for another, and with each `OVERRIDES` variable set, in the shell and in each settings file. Also outside Git | Native, both clients | 1 |
| A subagent's standards | Its first request lists the project's skills and carries the always-on text | Native, both clients | 1 |
| A subagent's life | It finishes through its parent's restart and a runtime update, and holds off sleep. It ends when the tab closes. A Claude tab gets a notice that it finished or failed, also after `/clear`, and `wait` then returns the result or the reason, also in the tab `tj recover` opens after a crash, and after `/clear` and then a crash. A parent switched to plan mode, at rest or in a running turn, starts it in plan mode. A refused call is named in its result. It is refused in a plain `claude`. `wait` and `stop` from any other tab, and its own `tj lane` and `tj restart`, are refused | Integration, a dummy client; native for the refused call and the notice | 1, 6 |
| No native subagents | The model is sent no subagent tool, and a forced call fails | Native, both clients, on a model that has `multi_agent_v2` | 2 |
| A tab's lane | As a subagent's, with the same variables set in the sender's shell | Native, both clients | 1 |
| Move | After `here` on another lane, the next turn's request carries that lane's model and effort, and the history. Also in a new `tj codex`, beside `tj watch`, and after `/clear` | Native, `tmux`, both clients | 5, 6, 7 |
| Restart | `tj restart` from an agent waits for its turn to end, then the conversation carries on in the same tab with a skill merged since it started, always-on ones included in Claude. From a person it opens at rest, unless a Codex notice is waiting. After a lane move it keeps that lane, and it works twice in a row. A session switched to plan mode comes back in plan mode, with nothing sent since, and in plan mode when Claude had to be killed. A Codex session switched to read-only comes back read-only. When preparing fails, the client stays open and the doors work. A message sent while it prepares is answered first. One in a folder you didn't trust still works. One that TJ can't read for a minute, or whose Codex client has another conversation open or is in Plan mode, is dropped, and says so. A client you close yourself stays closed. A closed session, one TJ didn't start, and another session's agent are refused | Native, `tmux`, both clients | 11 |
| Fork | Forked in the middle of the original's turn, the copy's first request carries the history, the lane's model and effort, and TJ's whole first message. The original finishes its turn without the copy's messages and keeps its item. In a tab, as a subagent, and from another worktree | Native, `tmux`, both clients | 12, 13 |
| A forked tab | It owns the item it was given. In both tabs, `here` and `tj restart` then act on that tab's own conversation | Native, `tmux`, both clients | 11, 12 |
| Refused forks | A tab for an item the original owns, that item taken later by the copy or by a copy of the copy, an agent's `--from`, and `--subagent` from a plain shell | Integration | 12, 13 |
| Ways round | Each one section 4 leaves open has a work item naming the client, its version and the case that would close it | By hand, before the merge | 10 |
| Shown | `tj lane` lists each judgement, and what each session's own turns spent. A copy's start at nothing | Integration | 9 |

---

## 6. Running it

- **Needs:** [#722](https://github.com/tjentic/tjentic/pull/722), whose folders it uses, then [#732](https://github.com/tjentic/tjentic/pull/732), which makes an update keep the store's records.
- **Update:** `tj` updates itself as usual. The three new tables and the handoffs' two new columns are one migration, added after the last on `main`, so the store keeps its records and no session has to close. `lane_decisions` stays, and handoffs keep using it.
- **Sessions already open** carry on, but TJ's own tools in them stop, as #732 says, and they keep their client's own subagent tool. `tj recover` reopens each one with this design in force.
- **Rollback:** revert the pull request, close `tj`, and put back the copy the update made, as #732 describes. What was recorded since the update is lost.

---

## 7. Delivery

One pull request, based on [#732](https://github.com/tjentic/tjentic/pull/732), in this order. It holds these pages too, as Tommy agreed on 25 Dec 2026, so the design and its code are reviewed and merged together. Each step leaves the checks passing.

1. The judgement, its service and table, `[lanes] skill`, `tj lane` and the `lane` tool for `tab`, and the handoff asking first.
2. Restarting: the split of `processes/ending.rs` by platform and the proper close on Windows, the module, `activity()`, the launcher and `tj restart`, for both clients. Then `here`.
3. Subagents on Claude, then on Codex, with `wait`, `stop` and the launch arguments that switch off the clients' own.
4. Forks: the module, `tj fork` and the `lane` tool's `fork`, in a tab and as a subagent.
5. The other doors: `create_item`, `tj item create` and `tj sessions link`.
6. The listing, with what each session's own turns spent.
7. `docs/lanes/README.md`, the plan's lines, a work item for each way round left open, and one in the lanes skill's publisher for its text on the three places.

Apps come in a second pull request, once TJ's part between an app and the agent is built, as [that design](../anywhere/design.md) says. Until then an app's chats are as they are today.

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
| Values | `Reason` and `Stage`: never empty, built by `new`, each with its own error |
| Entities | `Judgement`, `Subagent` and `Restart`, each with a `TypedUuid<Self>`, private fields and `restore` |
| Aggregates | A `Subagent` holds its judgement by id |
| Events | None |
| Wire and row types | The tools' argument structs in `cli::mcp`, where `agents:l6` becomes `Place::Subagent` and its lane, and the rows in `sqlite`; no domain type derives serde |
| Storage | Diesel on SQLite. `Judgements::answer` is one conditional write in one transaction |
| Panics | None new |
| Crates compared | None added so far. A proper close on Windows may need one, compared here before it is added |
| Toolchain | Unchanged, no `unsafe` |

</details>

---

## 9. Open questions

- [ ] When you pick a model yourself, does the next judgement on another lane change it? (owner: Tommy) *Recommendation, and what is built until he says otherwise:* yes, and TJ says so. One manual pick would otherwise switch lanes off for the rest of the conversation.

Not verified: subscription accounts, Linux and Windows, whether Windows has a proper way to close each client, whether Codex lets go of a conversation when you open another inside it, Bedrock and the other providers, the narrower rules on `claude -p`, `codex exec`, `codex e` and `codex review` (the wider `Bash(claude *)` was tested), a `wait` longer than 620 s on Codex, Claude's `status` while it waits on a permission prompt, how a model switch shows in T3 Code, what a copy's first turn costs on the same model and on another, and a resume of a conversation that began on Claude's screen (the one tested began headless). Code read at `030c9f3`, 25 Dec 2026.
