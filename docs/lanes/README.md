# How TJ decides who does work, and on which model

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent is about to<br>start a piece of work"])
    asks["TJ starts nothing, and shows<br>the agent how to judge it"]
    who{"Who should do the work?"}
    running{"Does the conversation run<br>on that lane's model?"}
    subagent("TJ runs one on the lane's<br>model, and it reports back")
    tab("TJ opens a tab on the<br>lane's model, whose<br>session has the work")
    stays("It goes on")
    moves("TJ restarts it on that<br>model, with its history,<br>once the turn ends")

    start --> asks
    asks --> who
    who -->|"this conversation"| running
    who -->|"a subagent"| subagent
    who -->|"a new tab"| tab
    running -->|"yes"| stays
    running -->|"no"| moves
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "An agent is about to start a piece of work", then = "asks" }
steps.asks = { text = "TJ starts nothing, and shows the agent how to judge it", then = "who" }
questions.who = { text = "Who should do the work?", answers = { "this conversation" = "running", "a subagent" = "subagent", "a new tab" = "tab" } }
questions.running = { text = "Does the conversation run on that lane's model?", answers = { yes = "stays", no = "moves" } }
outcomes.stays = { text = "It goes on" }
outcomes.moves = { text = "TJ restarts it on that model, with its history, once the turn ends" }
outcomes.subagent = { text = "TJ runs one on the lane's model, and it reports back" }
outcomes.tab = { text = "TJ opens a tab on the lane's model, whose session has the work" }
```

</details>

A **lane** is how capable an agent the work needs, from L1, the most, to L6, the least. The agent
picks the lane. TJ's code decides when it must, turns the lane into a model and effort, and starts
the work. Nobody picks a model.

| Lane | For | On Claude | On Codex |
| --- | --- | --- | --- |
| L1 | Critical design, or judging one | Fable, xhigh | Astra, xhigh |
| L2 | High-stakes judgment or review | Opus, xhigh | Sol, xhigh |
| L3 | Investigation, or an open local design choice | Opus, high | Sol, high |
| L4 | Building what is specified, or an ordinary review | Sonnet, high | Terra, high |
| L5 | Mechanical work | Sonnet, medium | Luna, high |
| L6 | Clerical work | Sonnet, low | Luna, medium |

`tj lanes` prints this table with [your own changes](#change-a-lanes-model-or-effort).

## 1. The agent asks, then answers

1. **It says what the work is.** Nothing starts. TJ returns what to judge it by.

   ```sh
   tj lane "List what issues 497, 604 and 346 decide"
   # {"judgement":"3f0c…","next":"Nothing has started. …","skill":"# Capability lanes …"}
   ```
2. **It answers within 10 minutes.** TJ does it.

   ```sh
   tj lane --judgement 3f0c… --place agents:l6 --reason "an inventory of three issues"
   # Started agents:l6 on Sonnet, low: subagent 3f0c…. Go on with your own work, or call `wait` with it …
   ```

Agents have the same thing as a tool, `lane`. Every other way to start work asks first too:

| The agent calls | The first call | The call again, with its answer |
| --- | --- | --- |
| `lane`, `tj lane` | Starts nothing | Does what it answered |
| `create_item`, `tj item create` or `tj sessions link`, for an item it would own | Creates and links nothing | Does it, for this conversation or for a new tab's session |
| `tj handoff` | Offers nothing | Opens the tab |
| `tj fork` | Copies nothing | Opens the tab, or starts the subagent |

- **An item another session gives this one** comes with a judgement in its notice. The agent calls `lane` with
  it, and answers `here`.
- **An answer counts once.** The same answer again finds the same item, tab, subagent or restart,
  also from a new tab after the first one crashed. A different
  one, another session's or one to a different call is refused.
- **A conversation you opened inside Codex** with `/resume` or `/fork` starts no work: TJ would act on the one it
  opened in that tab. The refusal names the `tj recover` command that opens yours.
- **You aren't asked.** From a plain shell, give `--lane` and `--reason` yourself.

### When a design goes on into its build

L1 and L2 are for design, judgment and review, which write no code. So TJ stops the first code a session on one of them
writes, and the agent judges the code before it goes on:

1. **TJ stops the write,** and gives the agent the same text to judge by.

   ```text
   TJ stopped this call before it ran: this session's work was judged L1, for critical design or an
   equally consequential evaluation, and this is code: Write src/export.rs.
   ```
2. **The agent answers `here`, with the code's lane.** TJ restarts the conversation on that lane's model, as for
   [any other answer](#here).
3. **The same write goes through there,** and so does the rest of the build.

| What | How it counts |
| --- | --- |
| Code | Any file in a repository but a Markdown page, a path in `[review] design-paths` and a file Git ignores |
| A write | An edit, a patch, a file a shell command writes, and a `git commit` of code, whatever wrote it. A commit that names its files, or takes only what is staged, isn't held for other changed code |
| The session's lane | The last work it judged `here`, or the lane of the handoff that opened it. A restart, a compaction or `/clear` keeps it, and a conversation you go back to has its own |
| The code's own lane | The agent's to judge. An answer of L1 for the code itself lets it write there, and `tj lane` shows its reason |

- **A handoff that names a design and its build** takes the design's lane. The build is judged when its first code comes.
- **While a restart waits for the turn to end,** TJ stops code too, since it is for the next model to write.
- **A subagent,** TJ's on L1 or L2 or a client's own in such a session, can't move. It is told to say in its last message what code it needs.
- **A session nobody judged,** such as one you opened yourself, writes what it likes.

Each repository [chooses this](#stop-code-on-a-designs-model).

## 2. Where the work runs

| Place | Choose it for | What it knows |
| --- | --- | --- |
| `here` | The item's main work, which needs what you said here | Everything |
| `agents:l1` to `agents:l6` | A part that stands on its own, such as long reading. The name says its lane | Its task, or with `fork` everything |
| `tab` | Separate work, with its own back-and-forth with you | Its task, or with `fork` everything |

### Here

The conversation goes on when it already runs on the lane's model and effort. Otherwise the agent is told to end its turn:

```text
End your turn: this conversation restarts on L4 · Opus, high · the design decides how
```

TJ then restarts it in the same tab, with its history, its permissions and the
[skills as they are now](../sessions/README.md#restart-a-session). Until then no other work starts.

In T3 Code, TJ sets the chat's model there and queues the message that has its agent go on, so the chat always shows
the model it runs on. If you delete that message or send your own first, your next one runs on the new model.

### A subagent

TJ runs the client again without a screen, on the lane's model. The clients' own subagent tools are off, because they
let an agent pick a model.

- **It may do what its session may**, and nobody answers for it. A call that needs your yes is refused, and its result
  lists each one. A Codex session on the `untrusted` approval policy, which Codex no longer takes, gives it read access
  only.
- **The agent reads its answer with the `wait` tool**, and ends it with `stop`. A Claude session is also told when it
  finishes.
- **It goes on through a restart** of its session, and ends when the tab closes. A chat's ends when you quit the app,
  not when the app closes the chat's client and opens it again.
- **It starts no other agent or tab.**

### A copy of the conversation

With `fork`, the subagent or tab starts as a copy of the conversation, for a task that needs what was said in it.

```sh
tj fork "Design the export format" --title "Export format"     # in a tab of its own
tj fork "Read the parser" --subagent                           # does it, and reports back
tj fork "Read the parser" --title "Parser" --from 5a9002d4-…   # you, from any shell
```

- The original goes on, never sees the copy's work and keeps its items. TJ refuses to give a copy one of them.
- The copy may do what the original may, and is told to change files only in a worktree of its own.
- It is as full as the original, so it is no way out of a full context.
- T3 Code copies a chat without the turn that is running, so the agent puts what it needs from that into the task.

## 3. See what was judged, and what it cost

```text
$ tj lane
judged                session         work                                       place      lane  model        reason
2026-12-25T09:12:40Z  claude:3575e8…  List what issues 497, 604 and 346 decide  agents:l6  L6    Sonnet, low  an inventory of three issues
2026-12-25T09:40:02Z  claude:3575e8…  Build the accepted design                 here       L4    Opus, high   the design decides how

What each session's own turns spent, in thousands of tokens:

session         name             model         read  read again  wrote
claude:3575e8…  703 code lanes   Fable, xhigh   395        9198    161
                                 Opus, high     512       14020    204
claude:81b2c0…  agents:l6        Sonnet, low     61         410      9
```

- **`read again`** is what came from the model's cache, which costs less than a first read.
- **A copy starts at nothing.** What its original spent is the original's.
- **`not judged yet`** is an item another session gave, whose judgement its agent hasn't asked for.
- It goes back 7 days. `--days 30` goes back further.

### See what each plan has left

```text
$ tj usage
client  counts       window   used  left  resets
claude  every model  5 hours   12%   88%  Wed 30 Dec, 07:30
claude  every model  1 week    41%   59%  Thu 31 Dec, 03:30
claude  Fable        1 week   100%    0%  Thu 31 Dec, 03:30

codex: Install the native Codex CLI and put it on PATH
```

- **It asks each client about the account it is signed in with.** That takes a few seconds and uses no model.
- **It lists every window the plan has,** with reset times in your time zone. Plans differ: one may have no 5-hour window.
- **A client that can't say what is left gives its reason** under the table, and the other is still shown.
- **`--json` prints the same for a program:** percentages as numbers, and reset times as RFC 3339.
- **An agent calls TJ's `usage` tool,** which answers that JSON in a Claude or Codex session.
- **Usage you pay for beyond the plan isn't shown.**

## 4. Settings

### What agents judge by

A project names one of its selected plugins' skills in `.tjentic/config.toml`:

```toml
[lanes]
skill = "agent:lanes"
```

- TJ reads the setting from the main branch, so a session can't change what it is judged by.
- A session reads the skill at the pin it started with. One whose plugins lack the skill doesn't
  start, and TJ names the setting.
- Without the setting, TJ gives the lanes and places above.

### Stop code on a design's model

```toml
# .tjentic/config.toml
[gates.lanes.code]
mode = "refuse"
```

| Value | What TJ does |
| --- | --- |
| `refuse` | Stops the code until its agent has judged it |
| `warn`, the default | Lets it, and tells the agent once to judge it. Only a session with [TJ's hook](../project-standards/README.md#skills-before-a-step) is told |
| `off` | Lets it, and says nothing |

TJ reads it from the main branch of the repository the session was launched in. Where TJ can't tell what the session's
work was judged, the code goes through and `tj report` says why.

### Change a lane's model or effort

Set its `model` family, its `effort` or both in `config.toml` in TJ's settings folder (`~/.config/tjentic`, under
`$XDG_CONFIG_HOME`, or `%APPDATA%\tjentic`):

```toml
[lanes.claude.L4]
model = "opus"
effort = "high"
```

A family is `opus`, `sonnet`, `haiku` or `fable` for Claude, and `astra`, `sol`, `terra` or `luna` for Codex, where TJ
runs the newest model of the family that Codex lists. When a lane's model is at its limit,
[the next one takes the work](../workflows/README.md#when-a-model-is-at-its-limit).

## 5. What TJ can't do yet

- **An app other than T3 Code keeps its chats' models to itself.** `here` on another model is refused there. The agent is
  told to choose a subagent or a tab, or to ask you to pick the model.
- **An agent can't merge a copied chat back.** TJ hides T3 Code's own tools that start, copy or merge chats, because they
  would start work without a lane. You still can, in T3 Code.
- **A chat isn't told when its subagent finishes.** Its agent learns it from `wait`, as in a Codex session.
- **An agent told to end its turn can still edit pages** on the old model until it does, and code too where the repository
  doesn't [refuse it](#stop-code-on-a-designs-model) ([#794](https://github.com/tjentic/tjentic/issues/794)).
- **Nothing stops long reading on a costly model.** Nor does TJ see code that a program writes until it is committed.
- **An agent can start a client from its shell** by the program's full path or through a script. TJ has Claude refuse
  the plain commands, such as `claude -p` and `codex exec` ([#795](https://github.com/tjentic/tjentic/issues/795)).
- **A Claude skill that says `context: fork`** runs in a subagent of Claude's own, on a model it picks
  ([#796](https://github.com/tjentic/tjentic/issues/796)).
- **An agent given an item can start it without judging it.** `tj lane` then lists it as `not judged yet`
  ([#797](https://github.com/tjentic/tjentic/issues/797)).
- **A subagent or copy can miss a permission mode you switched to seconds before**
  ([#798](https://github.com/tjentic/tjentic/issues/798)).
- **TJ clears a gateway's own mapping of a model family,** except on Bedrock, Vertex and Foundry
  ([#799](https://github.com/tjentic/tjentic/issues/799)).
- **A Codex session isn't told when its subagent finishes** either.
