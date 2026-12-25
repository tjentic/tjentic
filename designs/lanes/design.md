# Design: lanes that TJ's code runs

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 25 Dec 2026, with his addition the same day: one restart module and `tj restart` |
| Requirements | [Lanes that TJ's code runs](./requirements.md) |
| Work item | [#703](https://github.com/tjentic/tjentic/issues/703) |
| Builds on | The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), decisions [D2 and D6](../core.md#decisions-before-building) |
| Tested | Claude Code 2.1.332 and Codex 0.172.0, on macOS, against a fake model, 24 Dec 2026. [What was not](#7-open-questions) |

### In 30 seconds

- An agent asks TJ's `lane` tool about a piece of work. TJ answers with the text of the skill the repository names.
- The agent answers with a place (`here`, `subagent` or `tab`), a lane and a reason. TJ saves the answer and acts on it.
- `subagent` starts a headless run of the same client on the lane's model. `tab` opens a tab on it. `here` on another lane restarts the conversation, between turns, on that lane's model.
- Every restart goes through one module, which `tj restart` also uses.
- The clients' own subagent tools are off, and an agent's `tj handoff` is refused, so `lane` is the only door.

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

The agent can also choose a new tab, or carry on as it is: [every choice](./requirements.md#1-what-happens).

### 1.1 Key code

```text
src/
├── domain/
│   ├── lane.rs              # changed: declares the three modules below
│   ├── lane/judgement.rs    # new: a judgement, its answer, and the rule that turns it into an outcome
│   ├── lane/ports.rs        # new: where judgements are saved, and the text to judge from
│   ├── lane/service.rs      # new: ask and answer, the one path every door calls
│   ├── subagent.rs          # new: a subagent TJ started, and its state
│   ├── subagent/ports.rs    # new: start, wait for and stop one
│   ├── session.rs           # changed: a session knows its lane
│   ├── session/restart.rs   # new: a restart, why, and what the client starts with next
│   ├── session/ports.rs     # changed: a driver says whether its client is between turns
│   └── item/handoff.rs      # changed: its lane decision becomes a judgement; the hint describes `lane`
├── cli/
│   ├── lane.rs              # new: `tj lane`, the same two steps from a shell
│   ├── mcp.rs               # changed: the lane, wait and stop tools; create_item asks first
│   ├── handoff.rs           # changed: refuses an agent, works for a person as today
│   ├── restart.rs           # new: `tj restart`
│   └── launch.rs            # changed: restarts the client when one is due, the only code that does
├── claude.rs                # changed: switches off Claude's subagent tools; reads its idle state
├── codex/settings.rs        # changed: switches off Codex's subagent tools; holds TJ's calls open
├── codex/driver.rs          # changed: reads its idle state
├── headless/claude.rs       # changed: runs a subagent, beside the review passes
├── headless/codex.rs        # new: runs a subagent on Codex
├── project/lanes.rs         # new: reads `[lanes] skill` at the default branch's tip
├── sqlite/judgements.rs     # new: the judgements and subagents tables, in place of lane_decisions
└── sqlite/restarts.rs       # new: the restarts sessions are due
docs/lanes/README.md         # new: how it works, written from the code as built
```

**The answer, and the one rule code decides**

```rust
// src/domain/lane/judgement.rs

pub enum Place {
    Here,
    Subagent,
    Tab { title: Title },
}

pub struct Answer {
    pub place: Place,
    pub lane: Lane,
    pub reason: Reason, // never empty
}

/// What TJ's code does with an answer. No agent chooses it.
pub enum Outcome {
    /// It stays in the conversation, on its own lane.
    Stay,
    /// It stays in the conversation, which moves to this model and effort before its next turn.
    Move(Setting),
    Subagent(Setting),
    Tab { setting: Setting, title: Title },
}

impl Answer {
    /// `own` is the conversation's lane: `None` when a person started it with no lane.
    fn outcome(self, own: Option<Lane>, ladder: &Ladder, client: Client) -> Outcome {
        let setting = ladder.setting(self.lane, client).clone();
        match self.place {
            Place::Here if own == Some(self.lane) => Outcome::Stay,
            Place::Here => Outcome::Move(setting),
            Place::Subagent => Outcome::Subagent(setting),
            Place::Tab { title } => Outcome::Tab { setting, title },
        }
    }
}
```

- The agent gives a lane, never a model. `Ladder` is today's table, from your own settings.
- `here` on another lane is how a design becomes a build in the same tab.

**A judgement is asked once and answered once**

```rust
// src/domain/lane/judgement.rs

pub struct Judgement {
    id: TypedUuid<Judgement>,
    asker: session::Handle,
    work: Work,
    state: State,
}

pub enum Work {
    /// Work a conversation wants done.
    Task(String),
    /// A work item the session is taking.
    Item(item::Name),
    /// An item's next stage, which another command declares, such as a design's build.
    Stage { item: item::Name, stage: Stage },
}

pub enum State {
    Asked { at: DateTime<Utc> },
    Answered { answer: Answer, outcome: Outcome, at: DateTime<Utc> },
}

impl Judgement {
    pub fn ask(asker: session::Handle, work: Work, now: DateTime<Utc>) -> Self { … }

    pub fn answer(
        &mut self,
        by: &session::Handle,
        answer: Answer,
        own: Option<Lane>,
        ladder: &Ladder,
        now: DateTime<Utc>,
    ) -> Result<&Outcome, AnswerError> { … }
}

#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error("another session asked for this judgement")]
    NotYours,
    #[error("this judgement was already answered")]
    Answered,
    #[error("this judgement is more than 10 minutes old; ask again")]
    Expired,
}
```

- An answer counts only from the conversation that was shown the skill, and only while that text is recent.

**The one path every door calls**

```rust
// src/domain/lane/service.rs

/// Saves what was asked and returns the text to judge from.
pub fn ask(
    judgements: &impl Judgements,
    skill: &impl Skill,
    asker: session::Handle,
    work: Work,
    now: DateTime<Utc>,
) -> Result<Asked, AskError> { … }

pub struct Asked {
    pub judgement: TypedUuid<Judgement>,
    pub skill: String,
}

/// Saves the answer and returns what TJ does with it.
pub fn answer(
    judgements: &impl Judgements,
    ladder: &Ladder,
    by: &session::Handle,
    judgement: TypedUuid<Judgement>,
    answer: Answer,
    now: DateTime<Utc>,
) -> Result<Outcome, AnswerError> { … }
```

```rust
// src/domain/lane/ports.rs
pub trait Judgements {
    fn save(&self, judgement: &Judgement) -> Result<(), SaveError>;
    fn find(&self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError>;
}

/// The text an agent judges from: the repository's named skill, or TJ's own.
pub trait Skill {
    fn text(&self) -> Result<String, SkillError>;
}

// src/domain/subagent/ports.rs: one adapter for each client, in src/headless
pub trait Runner {
    fn start(&self, parent: &session::Handle, work: &str, setting: &Setting)
        -> Result<Subagent, StartError>;
    fn wait(&self, id: TypedUuid<Subagent>, at_most: Duration) -> Result<Waited, WaitError>;
    fn stop(&self, id: TypedUuid<Subagent>) -> Result<(), StopError>;
}

pub enum Waited {
    Done(String),
    Running,
}
```

- The four doors are the `lane` tool, `tj lane`, `create_item` with `owner: "self"`, and `tj design`, which calls `ask` with `Work::Stage`.
- TJ's background runtime owns each subagent's process, so it outlives the tool call and a restart of its parent.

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
    /// What the client starts with next: `last`, with only what the reason changes.
    pub fn start(&self, last: Start) -> Start {
        let (setting, prompt) = match &self.reason {
            Reason::Lane(setting) => (Some(setting.clone()), Some(CONTINUE.to_owned())),
            Reason::Agent => (last.setting.clone(), Some(CONTINUE.to_owned())),
            Reason::Person => (last.setting.clone(), None),
        };
        Start { conversation: Conversation::Resume(self.conversation), setting, prompt, ..last }
    }
}

/// The restarts sessions are due. Whoever wants one asks here; only the launcher does it.
pub trait Restarts {
    fn ask(&self, restart: &Restart) -> Result<(), AskError>;
    fn due(&self, conversation: &Handle) -> Result<Option<Restart>, FindError>;
    fn done(&self, restart: TypedUuid<Restart>) -> Result<(), DoneError>;
}
```

```rust
// src/cli/launch.rs: today the launcher starts the client once and waits for its exit.
loop {
    start.plugins = self.plugins()?; // at the pins as they are now, so a restart loads merged skills
    let screen = driver.start(&start).await?;
    match self.foreground(runtime, &screen, &folder, wrapper, endings, conversation)? {
        Ended::Exit(code) => break Ok(code),
        // One was due and the client was idle, so TJ ended it.
        Ended::Restart(restart) => {
            start = restart.start(start);
            restarts.done(restart.id())?;
        }
    }
}

// src/domain/session/ports.rs
pub trait Driver {
    // … today's items …
    type IdleError: std::error::Error + Send + Sync + 'static;
    /// Whether the client is between turns.
    async fn idle(&mut self, conversation: &Handle) -> Result<bool, Self::IdleError>;
}
```

```sh
tj restart              # this session, when its turn ends
tj restart 5a9002d4-…   # another session of yours, from any shell
```

```text
Claude idle:  <profile>/sessions/<pid>.json has "status":"idle"; any other value counts as busy
Codex idle:   the rollout's open turn_id has an event_msg whose payload type is task_complete or turn_aborted
```

- Nothing else in TJ ends a client to start it again. A new need, such as reloading after a skill merges ([#716](https://github.com/tjentic/tjentic/issues/716)), adds a `Reason`.
- TJ tells every session about `tj restart`, as it does `tj handoff`, so an agent never ends its own client.
- `tj restart` takes no lane: an agent changes lane only through a judgement. It refuses a session TJ didn't start or that is closed, and names `tj recover`.
- TJ never ends a client mid-turn. Until it has restarted, that conversation's other TJ tools are refused.

**What an agent calls**

```json
{"tool": "lane", "arguments": {"work": "Read #497, #604 and #346 and list what each decides"}}
{"tool": "lane", "arguments": {"judgement": "j_a771", "place": "subagent", "lane": "L6",
 "reason": "inventory of three issues"}}
{"tool": "wait", "arguments": {"agent": "a_41", "seconds": 600}}
{"tool": "stop", "arguments": {"agent": "a_41"}}
```

```sh
tj lane 'Read #497, #604 and #346 and list what each decides'    # prints the skill and an id
tj lane j_a771 --place subagent --lane L6 --reason 'inventory of three issues'
```

- A subagent's own tools offer none of `lane`, `wait` or `stop`: one level deep, as the core design says.

**Settings**

```toml
# .tjentic/config.toml, this repository's own, read at the default branch's tip
[lanes]
skill = "agent:lanes"
```

- With no `skill`, or no `.tjentic/` folder, TJ uses its own text: each lane's purpose and one line for each place.
- A named skill the session's plugins don't hold stops the session from starting, naming it.

**What each client is started with**

```sh
# Claude, every session
claude … --disallowedTools Agent Workflow 'Bash(claude *)' 'Bash(*/claude *)'
# Claude, a subagent, with CLAUDE_CODE_EFFORT_LEVEL removed from its environment
claude -p --model <family> --effort <effort> --disallowedTools Agent Workflow …
# Claude, a restart
claude --resume <session-id> --model <family> --effort <effort> "<prompt>"

# Codex, every session
codex … -c agents.enabled=false --disable multi_agent_v2 \
        -c 'mcp_servers.codex_tui.command="/usr/bin/true"' -c mcp_servers.codex_tui.enabled=false \
        -c mcp_servers.tj.tool_timeout_sec=3600 \
        -c 'features.code_mode.direct_only_tool_namespaces=["mcp__tj"]'
# Codex, a subagent
codex exec -m <model> -c model_reasoning_effort=<effort> -c agents.enabled=false --disable multi_agent_v2 …
# Codex, a restart
codex resume --no-daemon <id> -m <model> -c model_reasoning_effort=<effort> '<prompt>'
```

- The two `codex_tui` settings claim that name, so the model is not sent its `create_thread` tool, which takes a model.

- `--disable multi_agent` and `--disable multi_agent_v2` alone, as the plan records, leave current Codex models their subagent tools ([#714](https://github.com/tjentic/tjentic/issues/714)).

### 1.2 Decisions

| Decision | Why | What it costs |
| --- | --- | --- |
| Every start goes through `lane`: asking returns the skill, answering starts the work | The skill is in front of the agent at that moment, every time | About 1,000 tokens a judgement |
| The clients' own subagent tools are off, and TJ starts each subagent as a headless run | The only way that forces the judgement and the lane's model in both clients | Subagents leave Claude's own list and show in `tj status`. No typing to a running one yet |
| `here` on another lane restarts the conversation between turns, through one restart module that `tj restart` also uses | The only outside way to change model and effort in both clients, and one way to restart for everything that needs it | About 1.5 s. The history is read once more. A half-typed message is lost in Claude |
| The repository names the skill, read from the default branch | Same shape as `[review]`, and a session can't swap its own judge | None named: TJ's own text |
| One `judgements` table replaces `lane_decisions` | One thing, one type | The development baseline is rewritten |
| The agent chooses between `here` and a subagent for a build. The lanes skill should say: `here` for an item's main build, a subagent for a self-contained part | A main build needs what you said while designing, and your feedback in the same tab. `here` also takes the design's model out of it | The new model carries the design conversation through the build |
| Work an agent does itself is counted and shown, not stopped | Stopping it needs code inside the client | It can still happen |

---

## 2. Worked example: today's failure

1. **A session on Sonnet takes "design #497".** TJ asks before the item is its own.

   ```json
   {"tool": "create_item", "arguments": {"title": "Design tj design", "owner": "self"}}
   ```
   ```json
   {"judgement": "j_9f2c", "skill": "…the named skill's text…"}
   ```
   ```json
   {"tool": "lane", "arguments": {"judgement": "j_9f2c", "place": "here", "lane": "L1",
    "reason": "consequential design"}}
   ```
   ```text
   End your turn: this conversation moves to L1 · Fable, xhigh · consequential design.
   ```

2. **It needs three long issues read.** It asks, and answers `subagent`, `L6`.

   ```text
   Started a_41 on L6 · Sonnet, low · inventory of three issues.
   ```

3. **Tommy accepts the design.** `tj design` declares the build, and TJ asks again.

   ```json
   {"tool": "lane", "arguments": {"judgement": "j_c310", "place": "here", "lane": "L4",
    "reason": "building an agreed design"}}
   ```
   - TJ restarts the same conversation on L4's model, in the same tab. Fable builds nothing.

---

## 3. What could go wrong

| Risk | What is done |
| --- | --- |
| The agent keeps working after `end your turn` | TJ restarts only when the client is idle, and refuses that conversation's other TJ tools until it has moved |
| A half-typed message is lost in Claude on a restart | A known limit, said in the docs |
| A restart ends the shells Claude runs in the background | The conversation is told they stopped, as the core design found ([Claude driver](../core.md#33-claude-driver)). TJ's subagents are not touched |
| Two restarts are asked for at once | One is due for each conversation, and a lane's setting is kept over a plain restart |
| A subagent needs a permission prompt it can't show | That call fails and its result says so. Prompts in subagents stay with the core design's [section 3.8](../core.md#38-permission-prompts-in-subagents) |
| The client restarts while a subagent runs | The background runtime owns the run, so it carries on and `wait` still answers |
| An agent starts a client from its shell through a script, or a skill forks its own subagent | Not closed. Each is a work item naming the client, its version and the case that would close it |
| An agent describes work to get the lane it wants | The reason is saved and shown beside the lane |
| A usage limit on the lane's model | Unchanged: nothing falls back today |

---

## 4. Tests

| Case | Passes when | Tier | Done when |
| --- | --- | --- | --- |
| The rule | `here` on the own lane stays, and on another lane moves. A second answer, another session's or a late one is refused | Unit, `judgement.rs` | 3, 5 |
| Ask before start | `lane` with only `work`, and `create_item` with `owner: "self"`, return the skill's text and start nothing | Integration, `tests/it/lanes.rs` | 3 |
| Named skill | The text is the named skill's at its pin, and TJ's own with none named or no `.tjentic/` | Integration | 4 |
| An agent's handoff | `tj handoff --lane` from a session is refused. From a shell it opens a tab | Integration | 8 |
| A subagent's lane | Its requests carry the lane's model and effort when its task asks for another | Native, both clients | 1 |
| No native subagents | The model is sent no subagent tool, and a forced call fails | Native, both clients, on a model that has `multi_agent_v2` | 2 |
| Move | After `here` on another lane, the next turn's request carries that lane's model and effort, and the history | Native, `tmux`, both clients | 5, 6, 7 |
| Restart | `tj restart` from an agent waits for its turn to end, then the same conversation carries on in the same tab, with a skill merged since it started. From a person it opens idle. Mid-turn, nothing ends | Native, `tmux`, both clients | 11 |
| Shown | `tj status` lists each judgement with its work, place, lane, model, effort and reason | Integration | 9 |

---

## 5. Delivery

One pull request, in this order. Each step leaves the checks passing.

1. The judgement, its service and store, `[lanes] skill`, the `lane` tool for `here` and `tab`, and the handoff refusal.
2. Subagents on Claude: the runner, `wait`, `stop`, and the launch arguments.
3. Subagents on Codex, and its launch settings.
4. Restarting: the restart module, `idle()`, the launcher's loop and `tj restart`, for both clients. Then `here` on another lane, which asks for one.
5. `create_item` asks first. `tj status` shows judgements and what each session's turns spent.
6. `docs/lanes/README.md`, the plan's lines, a work item for each way round left open, and one in the lanes skill's publisher for its text on the three places.

---

## 6. Rust checklist

The key code answers modules, names, state, behaviour, ports and error enums.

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
| Wire and row types | The tools' argument structs in `cli::mcp` and the rows in `sqlite::judgements`; no domain type derives serde |
| Storage | Diesel on SQLite. `answer` owns one transaction. A missing judgement is `None` |
| Panics | None new |
| Crates compared | None added |
| Toolchain | Unchanged, no `unsafe` |

</details>

---

## 7. Open questions

- [ ] How `tj status` lays out a session's judgements (owner: the build).

Not verified: subscription accounts, Linux and Windows, a permission prompt in a subagent, a `wait` longer than 620 s on Codex, Claude's `status` while it waits on a permission prompt, and a resume of a conversation that began on Claude's screen (the one tested began headless). Code read at `411a3766`, 24 Dec 2026.
