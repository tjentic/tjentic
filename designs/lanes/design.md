# Design: lanes that TJ's code runs

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 25 Dec 2026, with his two additions the same day: one restart module with `tj restart`, and `tj fork` |
| Requirements | [Lanes that TJ's code runs](./requirements.md) |
| Work item | [#703](https://github.com/tjentic/tjentic/issues/703) |
| Builds on | The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), decisions [D2 and D6](../core.md#decisions-before-building), and the folders of [TJ with any agent, anywhere](https://github.com/tjentic/tjentic/pull/676) |
| Tested | Claude Code 2.1.332 and Codex 0.172.0, on macOS, against a fake model, 24 and 25 Dec 2026. [What was not](#9-open-questions) |

### In 30 seconds

- Every way an agent starts work asks first. The first call returns the text of the skill the repository names, and starts nothing.
- The agent calls again with a place (`here`, `subagent` or `tab`), a lane and a reason. TJ saves the answer and acts on it.
- `subagent` starts a headless run of the same client on the lane's model. `tab` opens a tab on it. `here` restarts the conversation, between turns, when it isn't on that lane's model already.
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
{"tool": "lane", "arguments": {"judgement": "j_a771", "place": "subagent", "lane": "L6",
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
    /// Its work was judged `here`, on another lane.
    Lane(Setting),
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
            Reason::Lane(setting) => (Some(setting.clone()), Some(CONTINUE.to_owned())),
            Reason::Agent => (fresh.setting.clone(), Some(CONTINUE.to_owned())),
            Reason::Person => (fresh.setting.clone(), None),
        };
        Start { conversation: Conversation::Resume(self.conversation), setting, prompt, ..fresh }
    }
}
```

```sh
tj restart              # this session, when its turn ends
tj restart 5a9002d4-…   # another session of yours, from any shell
```

- Nothing else in TJ ends a client to start it again. A new need, such as reloading after a skill merges ([#614](https://github.com/tjentic/tjentic/pull/614), [#716](https://github.com/tjentic/tjentic/issues/716)), adds a `Reason`.
- `tj restart` takes no lane: an agent changes lane only through a judgement.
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
├── project/lanes.rs           # new: reads `[lanes] skill` at the default branch's tip
└── sqlite/judgements.rs, subagents.rs, restarts.rs   # new: a table each
    sqlite/handoffs.rs         # changed: a handoff can name the conversation its tab copies
migrations/<date>_lanes/       # new: three tables and that column, added to the store you have
docs/lanes/README.md           # new: how it works, written from the code as built
```

### 1.2 Decisions

| Decision | Why | What it costs |
| --- | --- | --- |
| Every start asks first: the first call returns the skill, the second does the work | The skill is in front of the agent at that moment, every time | About 1,000 tokens a judgement |
| The clients' own subagent tools are off, and TJ starts each subagent as a headless run | The only way that forces the judgement and the lane's model in both clients | Subagents leave Claude's own list and show in `tj sessions`. No typing to a running one yet |
| A subagent gets its parent's permissions. A call that would need your yes is refused, and its result names each one | Until TJ can open a subagent for you, there is nowhere to ask you | A subagent can come back with part of its work undone. In `bypassPermissions`, nothing is refused |
| `here` on another model restarts the conversation between turns, through the module `tj restart` uses | The only outside way to change model and effort in both clients, and one way to restart for everything | About 1.5 s. The history is read once more. Claude loses a half-typed message and its background shells |
| A tab or a subagent can start as a copy of the conversation, only when the agent asks for it. The lanes skill should say when: the task needs what was said here, and a prompt would lose it | A side topic keeps what you already explained, and stops filling the original | The whole history is sent again, in full once when the copy is on another model. A copy shares the original's opinions, so an independent review starts with only its task |
| The repository names the skill, read from the default branch | Same shape as `[review]`, and a session can't swap its own judge | None named: TJ's own text |
| The agent chooses between `here` and a subagent for a build. The lanes skill should say: `here` for an item's main build, a subagent for a self-contained part | A main build needs what you said while designing, and your feedback in the same tab. `here` also takes the design's model out of it | The new model carries the design conversation through the build |
| Work an agent does itself is counted and shown, not stopped | Stopping it needs code inside the client | It can still happen |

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
3. **It needs three long issues read.** It asks, and answers `subagent`, `L6`.

   ```text
   Started a_41 on L6 · Sonnet, low · inventory of three issues.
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
| `create_item`, `tj item create` and `tj sessions link`, when the session would own the item | Asks. Creates and links nothing | `here`: creates or links it, then stays or moves. `tab`, with a `tab_title`: creates it with no owner, then offers it to a new tab, a copy with `fork`. `subagent` is refused, because a subagent does only part of an item |
| An item another session gives this one, with `owner` | TJ's message to this session is the first call's result | The `lane` tool |
| An agent's `tj handoff`, with every option it has today | Asks. Offers nothing | `tab`: makes the offer on that lane |
| An agent's `tj fork`, for a task or an item nobody owns | Asks. Copies nothing | `tab`: makes the offer, as a handoff. `subagent`: starts it. Each on that lane, as a copy |
| `tj design`, when a design is accepted | Asks, with `Work::Stage` | As the `lane` tool |

- A person's `tj handoff`, `--retry` and `--cancel` ask nothing. A person's `tj fork` runs on the conversation's own model, or on the `--lane` they give.
- Nor does a tab's new session: its handoff was judged.
- Work for another repository goes through `tj handoff` in that repository's folder, as today.
- A subagent, a copy or not, is refused at every door, and by `tj restart`: TJ knows its conversation. One level deep, as the core design says.

### 3.2 A judgement, asked once and answered once

```rust
// src/domain/lane/judgement.rs
pub struct Judgement {
    id: TypedUuid<Judgement>,
    asker: session::Handle, // the conversation its client has open now, also after /clear
    work: Work,
    request: Digest, // of the first call's arguments, which the second call repeats
    state: State,
}

#[derive(PartialEq, Eq)]
pub enum Work {
    Task(String),
    /// A work item the session would own, by its title.
    Item(String),
    /// An item's next stage, which another command declares, such as a design's build.
    Stage { item: item::Name, stage: Stage },
}

pub enum State {
    Asked { at: DateTime<Utc> },
    Answered { answer: Answer, outcome: Outcome, at: DateTime<Utc> },
}

// src/domain/lane/service.rs
pub fn ask(judgements: &impl Judgements, skill: &impl Skill, asker: session::Handle, work: Work,
    request: Digest, now: DateTime<Utc>) -> Result<Asked, AskError> { … }

pub struct Asked { pub judgement: TypedUuid<Judgement>, pub skill: String }

pub fn answer(judgements: &impl Judgements, ladder: &Ladder, by: &session::Handle,
    running: Option<&Setting>, judgement: TypedUuid<Judgement>, request: Option<&Digest>,
    answer: Answer, now: DateTime<Utc>) -> Result<Outcome, AnswerError> { … }

#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error("no such judgement; ask again")]
    Unknown,
    #[error("another session asked for this judgement")]
    NotYours,
    #[error("this judgement was for other work; ask again")]
    OtherWork,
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

- The same answer sent again, as after a lost reply, returns the same outcome and what it started: the same subagent, tab or item. So `create_item` keeps its promise that a repeat is safe.
- The `lane` tool's second call names only the judgement, so it has no request to compare.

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

- Each subagent has a small TJ process of its own, `tj subagent <id>`, which runs the client and saves the result. So it outlives the tool call, its parent's restart, and an update of TJ's background runtime.
- `wait` reads the saved result. `stop` ends that process and its client.
- When the session ends for good, its launcher stops its subagents. If the launcher was killed, the runtime does, as it ends the client today.

### 3.4 The launcher

```rust
// src/domain/session/ports.rs
pub trait Driver {
    // … today's items …
    type ActivityError: std::error::Error + Send + Sync + 'static;
    /// What the client does now; `None` before its first message.
    async fn activity(&mut self) -> Result<Option<Activity>, Self::ActivityError>;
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
// src/agents/prepare.rs, once a second while the client runs
let Some(activity) = driver.activity().await? else { continue };
if activity.working { continue }
let Some(restart) = restarts.due(&activity.conversation)? else { continue };
// Everything is prepared again before the client ends: plugins, always-on text, skill list and
// notes. `running` is what the client last recorded, so a plain restart keeps a judged lane.
let next = match prepare(&folder, activity.running.clone()).await {
    Ok(fresh) => driver.start(&restart.start(fresh)).await,
    Err(error) => Err(error.into()),
};
let next = match next {
    Ok(next) => next,
    // The client stays open, the doors open again, and the next one says why it didn't move.
    Err(error) => { restarts.fail(restart.id(), &error)?; continue }
};
// Preparing takes seconds, in which you may have sent a message: then wait for that turn too.
if driver.activity().await?.is_none_or(|now| now.working || now.conversation != activity.conversation) {
    continue;
}
client.end().await?;
// `next` runs in the same tab. The restart is done once `next` has the conversation open.
```

| Client | The conversation it has open | Working |
| --- | --- | --- |
| Claude | `sessionId` in `<profile>/sessions/<pid>.json` | Unless `status` is `idle`, or `shell`, which a session resting beside `tj watch` reads |
| Codex | The one the launcher resumed. In a new session, and after `/new`, the newest thread that carries this launch's label, found while it runs, as a handoff's recipient is today. A copy's history holds its original's label too, so a thread that Codex says was forked counts only for the launch that asked for that copy, and only with that launch's own label in the first message after the fork | Unless its latest turn has a `task_complete` or `turn_aborted` event |

- TJ never ends a client mid-turn. While a restart is due, every door is refused, and TJ's other tools still work.

### 3.5 What each client is started with

```sh
# Claude, every session
claude … --disallowedTools Agent Workflow 'Bash(claude -p *)' 'Bash(claude * -p *)' \
        'Bash(claude --print *)' 'Bash(claude * --print *)' 'Bash(codex exec *)' 'Bash(codex * exec *)'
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

- Every launch TJ gives a model, so a tab, a subagent and a restart, runs without the ten variables `tj review` already removes (`OVERRIDES`), such as `ANTHROPIC_DEFAULT_OPUS_MODEL`, which would change the model or effort behind the lane.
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
703 code decides lanes read #497, #604 and #346    a_41      L6    Sonnet, low    inventory of three issues
703 code decides lanes its own turns                               Fable, xhigh   42 calls, 310k tokens
```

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
| The session closes with a restart still due | The restart is dropped, so nothing surprises you when you reopen it |
| Codex keeps the always-on standards it started with after a restart, and a copy keeps the original's | Codex applies new ones at its next compaction, a gap the [plan](../../plans/migration/PLAN.md#current-checkpoint) records. On-demand skills are new at once |
| A structural change to critical code is judged below L3 ([#346](https://github.com/tjentic/tjentic/issues/346)) | TJ can't tell that from a description. The named skill's rule on it is in front of the agent each time. #346 stays open |
| A usage limit on the lane's model | Unchanged: [#617](https://github.com/tjentic/tjentic/issues/617) falls back to the next best model |

---

## 5. Tests

| Case | Passes when | Tier | Done when |
| --- | --- | --- | --- |
| The rule | `here` stays on the lane's own model and moves from any other, also after `tj recover` or `/model` | Unit, `judgement.rs` | 5 |
| One answer | A second answer, another session's, one for other work and a late one are refused. The same answer again, or two at once, start one subagent and create one item | Integration, on the real store | 3 |
| Every door asks | Each door's first call starts, creates, links and offers nothing. The same call with an answer does it, once | Integration, `tests/it/lanes.rs` | 3, 8 |
| Named skill | The text is the named skill's at its pin, and TJ's own with none named, no `.tjentic/` or an untrusted folder | Integration | 4 |
| A subagent's lane | Its requests carry the lane's model and effort when its task asks for another, and with each `OVERRIDES` variable set | Native, both clients | 1 |
| A subagent's standards | Its first request lists the project's skills and carries the always-on text | Native, both clients | 1 |
| A subagent's life | It finishes through its parent's restart and a runtime update. It ends when the tab closes. A refused call is named in its result. Its own `tj lane` and `tj restart` are refused | Integration, a dummy client; native for the refused call | 1, 6 |
| No native subagents | The model is sent no subagent tool, and a forced call fails | Native, both clients, on a model that has `multi_agent_v2` | 2 |
| A tab's lane | As a subagent's, with the same variables set in the sender's shell | Native, both clients | 1 |
| Move | After `here` on another lane, the next turn's request carries that lane's model and effort, and the history. Also in a new `tj codex`, beside `tj watch`, and after `/clear` | Native, `tmux`, both clients | 5, 6, 7 |
| Restart | `tj restart` from an agent waits for its turn to end, then the conversation carries on in the same tab with a skill merged since it started, always-on ones included in Claude. From a person it opens at rest. After a lane move it keeps that lane, and it works twice in a row. When preparing fails, the client stays open and the doors work. A message sent while it prepares is answered first. A closed session, or one TJ didn't start, is refused | Native, `tmux`, both clients | 11 |
| Fork | Forked in the middle of the original's turn, the copy's first request carries the history, the lane's model and effort, and TJ's whole first message. The original finishes its turn without the copy's messages and keeps its item. In a tab, as a subagent, and from another worktree | Native, `tmux`, both clients | 12, 13 |
| A forked tab | It owns the item it was given. In both tabs, `here` and `tj restart` then act on that tab's own conversation | Native, `tmux`, both clients | 11, 12 |
| Refused forks | A tab for an item the original owns, an agent's `--from`, and `--subagent` from a plain shell | Integration | 12, 13 |
| Shown | `tj lane` lists each judgement, and what each session's own turns spent. A copy's start at nothing | Integration | 9 |

---

## 6. Running it

- **Needs:** [#722](https://github.com/tjentic/tjentic/pull/722), whose folders it uses, then [#732](https://github.com/tjentic/tjentic/pull/732), which makes an update keep the store's records.
- **Update:** `tj` updates itself as usual. The three new tables and the handoffs' new column are one migration, added after the last on `main`, so the store keeps its records and no session has to close. `lane_decisions` stays, and handoffs keep using it.
- **Sessions already open** carry on, but TJ's own tools in them stop, as #732 says, and they keep their client's own subagent tool. `tj recover` reopens each one with this design in force.
- **Rollback:** revert the pull request, close `tj`, and put back the copy the update made, as #732 describes. What was recorded since the update is lost.

---

## 7. Delivery

One pull request, based on [#732](https://github.com/tjentic/tjentic/pull/732), which is itself based on #722, in this order. Each step leaves the checks passing.

1. The judgement, its service and table, `[lanes] skill`, `tj lane` and the `lane` tool for `tab`, and the handoff asking first.
2. Restarting: the module, `activity()`, the launcher and `tj restart`, for both clients. Then `here`.
3. Subagents on Claude, then on Codex, with `wait`, `stop` and the launch arguments that switch off the clients' own.
4. Forks: the module, `tj fork` and the `lane` tool's `fork`, in a tab and as a subagent.
5. The other doors: `create_item`, `tj item create` and `tj sessions link`.
6. The listing, with what each session's own turns spent.
7. `docs/lanes/README.md`, the plan's lines, a work item for each way round left open, and one in the lanes skill's publisher for its text on the three places.

Apps come in a second pull request, once TJ's part between an app and the agent is merged ([#676](https://github.com/tjentic/tjentic/pull/676)). Until then an app's chats are as they are today.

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
| Wire and row types | The tools' argument structs in `cli::mcp` and the rows in `sqlite`; no domain type derives serde |
| Storage | Diesel on SQLite. `Judgements::answer` is one conditional write in one transaction |
| Panics | None new |
| Crates compared | None added |
| Toolchain | Unchanged, no `unsafe` |

</details>

---

## 9. Open questions

- [ ] When you pick a model yourself, does the next judgement on another lane change it? (owner: Tommy) *Recommendation, and what is built until he says otherwise:* yes, and TJ says so. One manual pick would otherwise switch lanes off for the rest of the conversation.

Not verified: subscription accounts, Linux and Windows, the narrower rules on `claude -p` and `codex exec` (the wider `Bash(claude *)` was tested), a `wait` longer than 620 s on Codex, Claude's `status` while it waits on a permission prompt, how a model switch shows in T3 Code, what a copy's first turn costs on the same model and on another, and a resume of a conversation that began on Claude's screen (the one tested began headless). Code read at `030c9f3`, 25 Dec 2026.
