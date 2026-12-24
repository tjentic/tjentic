# Design: lanes that TJ's code runs

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Requirements | [Lanes that TJ's code runs](./requirements.md) |
| Work item | [#703](https://github.com/tjentic/tjentic/issues/703) |
| Builds on | The core design's [lanes and delegation](../core.md#35-lanes-and-delegation), decisions [D2 and D6](../core.md#decisions-before-building) |
| Tested | Claude Code 2.1.332 and Codex 0.172.0, on macOS, against a fake model, 24 Dec 2026 |

### In 30 seconds

- An agent asks TJ's `lane` tool about a piece of work. TJ answers with the text of the skill the repository names.
- The agent answers with a place (`here`, `subagent` or `tab`), a lane and a reason. TJ keeps it and acts on it.
- `subagent` starts a headless run of the same client on the lane's model. `tab` opens a tab on it. `here` on another lane restarts the conversation, between turns, on that lane's model.
- The clients' own subagent tools are off, and an agent's `tj handoff` is refused, so `lane` is the only door.

---

## 1. How it works

```mermaid
sequenceDiagram
    participant A as Agent
    participant T as TJ's tools (tj mcp)
    participant S as TJ's store
    participant L as Launcher (tj claude, tj codex)
    participant B as TJ's background runtime
    A->>T: lane(work)
    T->>S: keep the question
    T-->>A: the named skill's text, and a judgement id
    A->>T: lane(judgement, place, lane, reason)
    T->>S: keep the answer
    alt here, on the conversation's own lane
        T-->>A: carry on
    else here, on another lane
        T-->>A: end your turn
        L->>L: client is idle: restart it with resume, on the lane's model and effort
    else subagent
        T->>B: start a headless run on the lane's model and effort
        T-->>A: the subagent's id, for wait
    else tab
        T->>L: open a tab on the lane's model and effort
        T-->>A: tab opened
    end
```

| Decision | Why | What it costs |
| --- | --- | --- |
| Every start goes through `lane`: asking returns the skill, answering starts the work | The skill is in front of the agent at that moment, every time | About 1,000 tokens a judgement |
| The clients' own subagent tools are off, and TJ starts each subagent as a headless run | The only way that forces the judgement and the lane's model in both clients | Subagents leave Claude's own list and show in `tj status`. No typing to a running one yet |
| `here` on another lane restarts the conversation between turns | The only outside way to change model and effort in both clients | About 1.5 s. The history is read once more. A half-typed message is lost in Claude |
| The repository names the skill in `[lanes] skill`, read from the default branch | Same shape as `[review]`, and a session can't swap its own judge | None named: TJ's own text |
| One `judgements` table replaces `lane_decisions` | One thing, one type | The development baseline is rewritten |
| Work an agent does itself is counted and shown, not stopped | Stopping it needs code inside the client | It can still happen |

---

## 2. Worked example: today's failure

1. **A session takes "design #497".** TJ asks before the item is its own.

   ```json
   {"tool": "create_item", "arguments": {"title": "Design tj design", "owner": "self"}}
   ```
   ```json
   {"judgement": "j_9f2c", "skill": "…the named skill's text…",
    "next": "lane({judgement, place, lane, reason})"}
   ```
   ```json
   {"tool": "lane", "arguments": {"judgement": "j_9f2c", "place": "here", "lane": "L1",
    "reason": "consequential design"}}
   ```
   - The session runs on Sonnet, so TJ answers `end your turn` and restarts it on Fable, `xhigh`.

2. **It needs three long issues read.**

   ```json
   {"tool": "lane", "arguments": {"work": "Read #497, #604 and #346 and list what each decides"}}
   {"tool": "lane", "arguments": {"judgement": "j_a771", "place": "subagent", "lane": "L6",
    "reason": "inventory of three issues"}}
   ```
   ```text
   Started a_41 on L6 · Sonnet, low · inventory of three issues. wait({"agent": "a_41"}) returns its result.
   ```

3. **Tommy accepts the design.** `tj design` declares the next stage, and TJ asks again.

   ```json
   {"tool": "lane", "arguments": {"judgement": "j_c310", "place": "here", "lane": "L4",
    "reason": "building an agreed design"}}
   ```
   - TJ restarts the same conversation on L4's model, in the same tab. Fable builds nothing.

---

## 3. File layout

```text
src/
  domain/
    lane.rs                 Lane, Setting, Ladder (today); adds `pub mod judgement;`
    lane/
      judgement.rs          NEW  Judgement, Work, Place, Answer, Outcome, State
      ports.rs              NEW  Judgements (store), Skill (the text to judge from)
      service.rs            NEW  ask(), answer(): the one path every door calls
    subagent.rs             NEW  Subagent, its State
    subagent/ports.rs       NEW  Runner: start, wait, stop
    session.rs              Session gains its lane
    session/ports.rs        Driver gains idle()
    item/handoff.rs         Decision goes; hint() describes `lane`
  cli/
    lane.rs                 NEW  `tj lane`, the same two steps from a shell
    mcp.rs                  Name::{Lane, Wait, Stop}; Create asks first when the owner is `self`
    handoff.rs              an agent's call is refused; a person's is unchanged
    launch.rs               the launcher restarts the client on a recorded move
  claude.rs                 switches off Agent and Workflow; idle() from the session's state file
  codex/settings.rs         switches off Codex's subagent tools; holds TJ's tool calls open
  headless/claude.rs        Runner for Claude (today: review passes only)
  headless/codex.rs         NEW  Runner for Codex
  project/lanes.rs          NEW  reads `[lanes] skill` at the default branch's tip
  sqlite/judgements.rs      NEW  Judgements and subagents in the store
migrations/2026-12-20-000000_baseline/up.sql    judgements, subagents, sessions.lane
docs/lanes/README.md        NEW  how it works, written from the code as built
```

---

## 4. The code

### 4.1 The judgement

```rust
// src/domain/lane/judgement.rs

/// One judgement of a piece of work: where it runs, and on which lane.
#[derive(Debug)]
pub struct Judgement {
    id: TypedUuid<Judgement>,
    asker: session::Handle,
    work: Work,
    state: State,
}

/// What is judged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Work {
    /// Work a conversation wants done.
    Task(String),
    /// A work item the session is taking.
    Item(item::Name),
    /// An item's next stage, which another command declares, such as a design's build.
    Stage { item: item::Name, stage: Stage },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    Asked { at: DateTime<Utc> },
    Answered { answer: Answer, outcome: Outcome, at: DateTime<Utc> },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Answer {
    pub place: Place,
    pub lane: Lane,
    pub reason: Reason, // never empty
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    Here,
    Subagent,
    Tab { title: Title },
}

/// What TJ's code does with an answer. No agent chooses it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// It stays in the conversation, on its own lane.
    Stay,
    /// It stays in the conversation, which moves to this model and effort before its next turn.
    Move(Setting),
    Subagent(Setting),
    Tab { setting: Setting, title: Title },
}

impl Judgement {
    pub fn ask(asker: session::Handle, work: Work, now: DateTime<Utc>) -> Self { … }

    /// Takes the answer once, from the conversation that asked, while the skill's text is recent.
    pub fn answer(
        &mut self,
        by: &session::Handle,
        answer: Answer,
        own: Option<Lane>,      // the conversation's lane; None when a person started it bare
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
    #[error("this judgement is older than {LIMIT_MINUTES} minutes; ask again")]
    Expired,
}
```

The one rule code decides:

```rust
let setting = ladder.setting(answer.lane, client).clone();
match answer.place {
    Place::Here if own == Some(answer.lane) => Outcome::Stay,
    Place::Here => Outcome::Move(setting),
    Place::Subagent => Outcome::Subagent(setting),
    Place::Tab { title } => Outcome::Tab { setting, title },
}
```

### 4.2 The service and its ports

```rust
// src/domain/lane/service.rs: every door calls these two.

/// Keeps the question and returns the text to judge from.
pub fn ask(
    judgements: &impl Judgements,
    skill: &impl Skill,
    asker: session::Handle,
    work: Work,
    now: DateTime<Utc>,
) -> Result<Asked, AskError>;

pub struct Asked { pub judgement: TypedUuid<Judgement>, pub skill: String }

/// Keeps the answer and returns what TJ does with it.
pub fn answer(
    judgements: &impl Judgements,
    ladder: &Ladder,
    by: &session::Handle,
    judgement: TypedUuid<Judgement>,
    answer: Answer,
    now: DateTime<Utc>,
) -> Result<Outcome, AnswerError>;
```

```rust
// src/domain/lane/ports.rs
pub trait Judgements {
    fn save(&self, judgement: &Judgement) -> Result<(), SaveError>;
    fn find(&self, id: TypedUuid<Judgement>) -> Result<Option<Judgement>, FindError>;
    /// The move a conversation is due, if its last answer was one.
    fn due(&self, conversation: &session::Handle) -> Result<Option<Setting>, FindError>;
}

/// The text an agent judges from: the repository's named skill, or TJ's own.
pub trait Skill {
    fn text(&self) -> Result<String, SkillError>;
}
```

```rust
// src/domain/subagent/ports.rs: one adapter per client, in src/headless.
pub trait Runner {
    fn start(&self, parent: &session::Handle, work: &str, setting: &Setting)
        -> Result<Subagent, StartError>;
    fn wait(&self, id: TypedUuid<Subagent>, at_most: Duration) -> Result<Waited, WaitError>;
    fn stop(&self, id: TypedUuid<Subagent>) -> Result<(), StopError>;
}

pub enum Waited { Done(String), Running }
```

### 4.3 The tools

```rust
// src/cli/mcp.rs
enum Name { Watch, Create, Note, Lane, Wait, Stop }
```

| Tool | Arguments | Returns |
| --- | --- | --- |
| `lane` | `work` | The skill's text and a judgement id |
| `lane` | `judgement`, `place`, `lane`, `reason`, and `title` for a tab | What TJ did: carry on, end your turn, a subagent's id, or the tab |
| `wait` | `agent`, `seconds` | The subagent's result, or that it still runs |
| `stop` | `agent` | That it stopped |
| `create_item` | as today, `owner: "self"` | The skill's text and a judgement id first; the item is created on the answer |

- A subagent's own `tj mcp` offers none of `lane`, `wait` or `stop`: one level deep, as the core design says.
- `tj handoff` from an agent is refused with `use the lane tool`. From a person's shell it works as today.

```sh
tj lane 'Read #497, #604 and #346 and list what each decides'     # prints the skill and an id
tj lane j_a771 --place subagent --lane L6 --reason 'inventory of three issues'
```

### 4.4 Moving a conversation

```rust
// src/cli/launch.rs: today the launcher starts the client once and waits for its exit.
loop {
    let screen = driver.start(&start).await?;
    match self.foreground(runtime, &screen, &folder, wrapper, endings, conversation)? {
        Ended::Exit(code) => break Ok(code),
        // A move was due and the client was idle, so TJ ended it.
        Ended::Move { setting, handle } => {
            start.conversation = Conversation::Resume(handle);
            start.setting = Some(setting);
            start.prompt = Some(CONTINUE.to_owned()); // submitted as it opens: nothing is typed
        }
    }
}
```

```rust
// src/domain/session/ports.rs
pub trait Driver {
    // … today's items …
    type IdleError: std::error::Error + Send + Sync + 'static;
    /// Whether the client is between turns.
    async fn idle(&mut self, conversation: &Handle) -> Result<bool, Self::IdleError>;
}
```

| Client | `idle()` reads | Restart |
| --- | --- | --- |
| Claude | `<profile>/sessions/<pid>.json`, which flips within 0.1 s | `claude --resume <id> --model <family> --effort <effort> -- <prompt>` |
| Codex | The rollout's last line is a finished turn | `codex resume <id> -m <model> -c model_reasoning_effort="<effort>" <prompt>` |

### 4.5 Settings

```toml
# .tjentic/config.toml, this repository's own, read at the default branch's tip
[lanes]
skill = "agent:lanes"
```

```toml
# ~/.config/tjentic/config.toml, yours, as today
[lanes.claude.L4]
model = "opus"
effort = "high"
```

- No `skill`, or no `.tjentic/` folder: TJ's own text, which is `Lane::purposes()` and one line for each place.
- A named skill the session's plugins don't hold: the session refuses to start, naming it.

### 4.6 The store

```sql
CREATE TABLE judgements(
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL CHECK(host IN ('codex','claude')), thread TEXT NOT NULL,
    work TEXT NOT NULL, item TEXT REFERENCES items(id), stage TEXT,
    asked_at TEXT NOT NULL,
    place TEXT CHECK(place IN ('here','subagent','tab')),
    lane TEXT CHECK(lane IN ('L1','L2','L3','L4','L5','L6')),
    model TEXT, effort TEXT, reason TEXT, title TEXT,
    outcome TEXT CHECK(outcome IN ('stay','move','subagent','tab')),
    answered_at TEXT
) STRICT;

CREATE TABLE subagents(
    id TEXT PRIMARY KEY,
    judgement TEXT NOT NULL REFERENCES judgements(id),
    thread TEXT, pid INTEGER,
    state TEXT NOT NULL CHECK(state IN ('running','done','failed','stopped')),
    result TEXT
) STRICT;

ALTER TABLE sessions ADD COLUMN lane TEXT;   -- written into the baseline, not a new migration
```

### 4.7 What each client is started with

| Client | Added to the launch | Closes |
| --- | --- | --- |
| Claude | `--disallowedTools Agent Workflow 'Bash(claude *)' 'Bash(*/claude *)'` | Its subagent and workflow tools, and the direct forms of `claude -p` |
| Codex | `-c agents.enabled=false --disable multi_agent_v2`, and `mcp_servers.codex_tui` claimed as disabled | Both sets of subagent tools, and `create_thread` |
| Codex | `mcp_servers.tj.tool_timeout_sec=3600`, `features.code_mode.direct_only_tool_namespaces=["mcp__tj"]` | A `wait` cut off at 300 s, or left unread |
| Subagent, Claude | `claude -p --model <family> --effort <effort>`, with `CLAUDE_CODE_EFFORT_LEVEL` cleared | An inherited effort overriding the lane's |
| Subagent, Codex | `codex exec -m <model> -c model_reasoning_effort="<effort>" -c agents.enabled=false --disable multi_agent_v2` | |

---

## 5. What could go wrong

| Risk | What is done |
| --- | --- |
| The agent keeps working after `end your turn` | TJ restarts only when the client is idle, and refuses that conversation's other TJ tools until it has moved |
| A half-typed message is lost in Claude on a restart | Known limit, stated in the docs. Codex keeps it once its relay is built |
| A subagent needs a permission prompt it can't show | That call fails and its result says so. Prompts in subagents stay with the core design's [section 3.8](../core.md#38-permission-prompts-in-subagents) |
| The client restarts while a subagent runs | The background runtime owns the run, not the tool server, so it carries on and `wait` still answers |
| An agent starts a client from its shell through a script, or a skill forks its own subagent | Not closed. Each is a work item naming the client, its version and the case that would close it |
| An agent describes work to get the lane it wants | The reason is kept and shown beside the lane |
| A usage limit on the lane's model | Unchanged: nothing falls back today |

---

## 6. Tests

| Case | Passes when | Tier | Done when |
| --- | --- | --- | --- |
| The rule | `Here` on the own lane stays; on another lane it moves; a second answer, another session's or a late one is refused | Unit, `judgement.rs` | 3, 5 |
| Ask before start | `lane` with only `work`, and `create_item` with `owner: self`, return the skill's text and start nothing | Integration, `tests/it/lanes.rs` | 3 |
| Named skill | The text is the named skill's at its pin; TJ's own with none named or no `.tjentic/` | Integration | 4 |
| Agent's handoff | `tj handoff --lane` from a session is refused; from a shell it opens a tab | Integration | 8 |
| Subagent's lane | The subagent's requests carry the lane's model and effort when its task asks for another | Native, both clients | 1 |
| No native subagents | The model is sent no subagent tool, and a forced call fails | Native, both clients, with a model that has `multi_agent_v2` | 2 |
| Move | After `here` on another lane, the next turn's request carries that lane's model and effort, and the history | Native, `tmux`, both clients | 5, 6, 7 |
| Shown | `tj status` lists each judgement with work, place, lane, model, effort and reason | Integration | 9 |

---

## 7. Delivery

One pull request, in this order. Each step leaves the checks passing.

1. The judgement, its service and store, `[lanes] skill`, the `lane` tool for `here` and `tab`, and the handoff refusal.
2. Subagents on Claude: `Runner`, `wait`, `stop`, and the launch arguments.
3. Subagents on Codex, and its launch settings.
4. Moving a conversation: `idle()` and the launcher's loop, for both clients.
5. `create_item` asks first. `tj status` shows judgements and what each session's turns spent.
6. `docs/lanes/README.md`, the plan's lines, and a work item for each way round left open.

`tj design` ([#497](https://github.com/tjentic/tjentic/issues/497)) then calls `service::ask` with `Work::Stage` when a design is accepted.

---

## 8. Rust checklist

| Item | Answer |
| --- | --- |
| Crates | One package, unchanged |
| Modules | As [section 3](#3-file-layout) |
| Visibility | The domain modules are `pub` in the library; `cli` items stay `pub(super)` |
| Wiring | `main` reads the clock and the caller once and passes them in; `cli` builds the store, skill and runner adapters |
| Names | `judgement::{Judgement, Work, Place, Answer, Outcome}`, `subagent::Subagent`; no category words |
| Values | `judgement::Reason` and `judgement::Stage`: never empty, built by `new`, each with its own error |
| Entities | `Judgement` and `Subagent`, each with a `TypedUuid<Self>`, private fields and `restore` |
| Aggregates | A `Subagent` holds its judgement by id |
| State | `judgement::State` and `subagent::State`, with transitions as methods that return a result |
| Behaviour | The rule is `Judgement::answer`; no free function but the two in `service` |
| Events | None |
| Ports | `Judgements`, `Skill`, `Runner`, `Driver::idle`: each stands for an outside boundary with two real sides or a store |
| Wire and row types | The tools' argument structs in `cli::mcp` and the rows in `sqlite::judgements`; no domain type derives serde |
| Storage | Diesel on SQLite. `answer` owns one transaction. A missing judgement is `None`; a second answer is `AnswerError::Answered` |
| Error enums | One for each operation, as in [section 4](#4-the-code); a store error crosses as a variant with its source |
| Panics | None new |
| Crates compared | None added |
| Tests | [Section 6](#6-tests) |
| Toolchain | Unchanged, no `unsafe` |

---

## 9. Open questions

- [ ] The vision's sentence, builds on Opus, and counting work an agent does itself (owner: Tommy), as the [requirements](./requirements.md#7-open-questions) ask.
- [ ] How `tj status` lays out a session's judgements (owner: the build).

Not verified: subscription accounts, Linux and Windows, a permission prompt in a subagent, and a `wait` longer than 620 s on Codex. Code read at `411a3766`, 24 Dec 2026.
