# Design: no action before its skills

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027. Nothing here is built until the code of [#1081](https://github.com/tjentic/tjentic/pull/1081) is merged, with the check this design asks |
| Requirements | [The requirements](requirements.md) |
| Item | [#884](https://github.com/tjentic/tjentic/issues/884) |
| Builds on | [#1081](https://github.com/tjentic/tjentic/pull/1081), accepted 2 Jan 2027, which says which skills an action needs, and TJ's [relay](../anywhere/design.md), which stands between an app and its agent |

### In 30 seconds

- TJ already asks before an action through a **hook**, a small program that the client runs. If the hook can't run, the action goes ahead. Now it stops.
- In an app, TJ also stands there itself. Claude asks TJ's relay instead of a hook, and Codex writes files and runs commands only through TJ.
- **Is the hook that stops, with the merge check behind it, enough?** In Claude, nearly. In Codex it isn't, because Codex carries on when a hook fails. That is why Codex works through TJ.
- What an agent says still gets past, and so does what a command does inside itself. The merge check of [#1056](https://github.com/tjentic/tjentic/issues/1056) catches the files, once it is built and where a repository sets it to `refuse`.

---

## 1. How an action is held

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    claude["Claude"]:::outside
    subgraph boundary["TJ"]
        relay["TJ's relay, in an app"]:::inside
        hook["TJ's hook"]:::inside
        gate["One question#58; which skills<br>does this need that the<br>agent hasn't had?"]:::inside
    end
    codex["Codex"]:::outside
    machine[("Files and commands")]:::outside

    claude -->|"1 asks before every<br>action, in an app"| relay
    claude -->|"2 asks before<br>every action,<br>in a terminal"| hook
    codex -->|"3 asks before<br>every action"| hook
    codex -->|"4 sends its files<br>and commands, in<br>an app"| relay
    relay -->|"5 asks"| gate
    hook -->|"6 asks"| gate
    relay -->|"7 writes and<br>runs for Codex"| machine

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | The program Claude is connected to is TJ, so Claude asks it. No hook runs |
| 2 | Claude stops the action when the hook can't run |
| 3 | The hook stops the action with the skills' text |
| 4 | What the hook missed stops here, since Codex has no other way to the machine |
| 5 | The relay lets the action go only after a yes |
| 6 | So does the hook |
| 7 | Only after a yes |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ"
inside.relay = { name = "TJ's relay, in an app" }
inside.hook = { name = "TJ's hook" }
inside.gate = { name = "One question: which skills does this need that the agent hasn't had?" }
outside.claude = { name = "Claude" }
outside.codex = { name = "Codex" }
outside.machine = { name = "Files and commands", kind = "store" }
moves = [
    { source = "claude", target = "relay", what = "asks before every action, in an app", detail = "The program Claude is connected to is TJ, so Claude asks it. No hook runs" },
    { source = "claude", target = "hook", what = "asks before every action, in a terminal", detail = "Claude stops the action when the hook can't run" },
    { source = "codex", target = "hook", what = "asks before every action", detail = "The hook stops the action with the skills' text" },
    { source = "codex", target = "relay", what = "sends its files and commands, in an app", detail = "What the hook missed stops here, since Codex has no other way to the machine" },
    { source = "relay", target = "gate", what = "asks", detail = "The relay lets the action go only after a yes" },
    { source = "hook", target = "gate", what = "asks", detail = "So does the hook" },
    { source = "relay", target = "machine", what = "writes and runs for Codex", detail = "Only after a yes" },
]
```

</details>

### 1.1 What is held, and what gets past

| The agent | Claude, app | Claude, terminal | Codex, app | Codex, terminal |
| --- | --- | --- | --- | --- |
| Writes a file, runs a command, or uses another tool | Held | Held | Held | Held |
| Does several things at once | All held | All held | All held | **Only the first** |
| Types into a shell it left open | No such tool | No such tool | Held | **Gets past** |
| Searches the web, or uses another tool that runs at the model's maker | Held | Held | **Gets past** | **Gets past** |
| Writes or runs something while `tj` is missing or killed | Held | Held | Held | Held, if [the guard](#12-key-code) works |
| Uses another tool while `tj` is missing or killed | Held | Held | Held, if the guard works | Held, if the guard works |
| Writes or runs something while `tj` hangs | Held | Held | Held | **Gets past** |
| Uses another tool while `tj` hangs | Held | Held | **Gets past** | **Gets past** |
| Changes files inside a command TJ can't read | **Gets past**, until the merge check | The same | The same | The same |
| Plans, reviews or reports in words | **Gets past**, after its skill where [#1081](https://github.com/tjentic/tjentic/pull/1081) sees it coming | The same | The same | The same |

- A subagent of the client's own is held as its session is. One that TJ runs has no app, so it is held as in a terminal.
- Codex's own screen gets the app's column once it goes through TJ's relay, which the [core design](../core.md#41-relay-codexs-terminal) already decided and which isn't built.

### 1.2 Key code

```text
src/
├── agents/action.rs                        # new: what TJ says before an action, whoever asks, from every gate it asks today
├── agents/hook.rs                          # changed: only carries that answer, and for every tool
├── agents/claude.rs                        # changed: Claude stops when the hook can't run, and hooks stay on
├── agents/claude/protocol/conversation.rs  # changed: adds TJ to the chat's start, and answers Claude
├── agents/codex/settings.rs                # changed: the hook's command line stops when `tj` can't run
├── agents/codex/machine.rs                 # new: stands between Codex and the machine
└── agents/codex/protocol/parameters.rs     # changed: puts each chat on that machine, at every turn
```

```rust
// agents/action.rs: what the hook and the relay both ask. `Call` and `Work` are #1081's
/// Whether an action goes ahead.
pub enum Answer {
    /// It does. At `warn`, with what to tell the agent.
    Go(Option<String>),
    /// It waits, and the agent gets this: the text of the skills it lacks, or how to judge new code.
    Stop(String),
    /// It waits, because TJ can't tell, for this reason. #1081 says when the same call may go.
    Unchecked(String),
}

/// One agent in one session.
pub struct Gate { session: PathBuf, agent: Agent }

impl Gate {
    /// Reads the session's skills, what the agent has had and the gate's setting itself. So every
    /// failure comes out as `Unchecked`, and no caller can let an action go by mistake.
    /// `work` is `None` when TJ can't read what the call does.
    pub fn ask(&self, call: &Call, work: Option<&Work<'_>>) -> Answer { … }
}
```

`ask` joins [#1081's](https://github.com/tjentic/tjentic/pull/1081) `needed`, `lacks`, `give` and `stopped`, and the gate that has new code judged first.

```jsonc
// Claude in a terminal: TJ's --settings
{ "disableAllHooks": false,                     // left out when your own settings turn hooks off
  "hooks": {
    "PreToolUse": [{ "matcher": "*", "hooks": [{ "type": "command", "command": "/path/to/tj",
      "args": ["hook", "reason", "/path/to/skills.json"], "timeout": 60, "onFailure": "block" }] }],
    "PostToolBatch": [{ "hooks": [ … ] }] } }     // #1081's: the skills just given now count as had

// Claude in an app: added to the chat's `initialize`, beside the app's own hooks. Text added to a
// message goes in parts, each under a callback name of its own, since Claude cuts a long one
{ "subtype": "initialize",
  "hooks": {
    "PreToolUse": [{ "matcher": null, "hookCallbackIds": ["tjentic"], "timeout": 60, "onFailure": "block" }],
    "PostToolBatch": [{ "matcher": null, "hookCallbackIds": ["tjentic"] }] } }
```

```text
Codex in an app. An "environment" is a place Codex works in, and its "exec server" does the work there.
TJ runs `codex exec-server --listen stdio` as its child, and stands in front of it:
  initialize           TJ adds "experimentalApi": true to the app's own
  environment/add      {"environmentId": "tjentic-CHAT", "execServerUrl": "ws://127.0.0.1:PORT", "authBearerToken": "…"}
  thread/start, turn/start, and both settings updates
                       {…, "environments": [{"environmentId": "tjentic-CHAT", "cwd": "…"}]}   // and no other
  thread/resume, thread/fork
                       can't name a place, so TJ sends thread/settings/update before it answers the app
  The exec server's initialize, process/terminate, fs/readFile and the others that only read
                       are passed on. Every other method is asked about
  A refused command    shows the agent TJ's reason, with the skills' text
  A refused write      shows only "Failed to write file", so TJ first adds the text to the chat, with
                       thread/inject_items, and refuses once Codex has confirmed it

Codex in a terminal. The guard, in the shell Codex gives a hook, stops the action when `tj` can't run:
  tj hook context skills.json || { echo "TJ couldn't check this" >&2; exit 2; }
```

### 1.3 Decisions

| # | Decision | Status | Why | What it costs |
| --- | --- | --- | --- | --- |
| 1 | An action also waits when `tj` can't answer. #1081 settled the rest: TJ says no when it runs and can't tell | Undecided, Tommy's. Recommended: yes | Otherwise work goes on without its rules, and nobody sees | A missing or broken `tj` stops every agent it opened, even reading files, until it's fixed or you open the client without TJ |
| 2 | TJ answers from outside the client wherever it can, and by its hook where it can't | Decided: the `tjentic:clients` rule | No project or organisation setting for hooks reaches it, and no program starts for each action | Two ways to test for each client |
| 3 | In an app, Codex works through TJ, though Codex calls that interface experimental | Chosen here | When the hook doesn't run, nothing else holds Codex | Codex may change it. TJ then keeps the hook alone for that chat, and `tj report` says so. A command you type while the agent works waits for its turn to end |
| 4 | TJ is asked about every tool | Chosen here | A skill can cover any tool | 5 ms an action, measured with one skill on a Mac |
| 5 | In a terminal, TJ overrides a project's setting that turns all hooks off, and not yours or your organisation's | Chosen here | An agent can write the project's | With yours, TJ says at the start that the session isn't held. In an app yours makes no difference |
| 6 | TJ doesn't run the model itself, or stand between a client and its model | Chosen here | Claude's terms rule it out on a subscription, so every word would be paid for. You'd lose the client's screens too | Words aren't held |

---

## 2. Worked example

Sam works with Codex in an app, on a repository whose skills cover tests and customer email.

1. **The agent writes two test files at once.**
   - TJ's hook stops the first, with the text of `acme:testing`.
   - The second comes before the agent has read a word, so the skill doesn't count as had yet. The hook stops that one too, and only names the skill.
   - Codex reports the end of the reply. The skill now counts as had, and both writes go through when the agent makes them again.
2. **It sends the email with the mail tool.**
   - The hook stops it once, with `acme:customers`, which names `mail/send_*`.
3. **A cleanup deletes `tj`, and the agent pushes.**
   - The hook can't run, so its command line says no. Had Codex carried on, the relay would still have refused, since the relay was already running.
4. **Sam opens Codex without TJ,** pushes, and installs TJ again.
   - The merge check of [#1056](https://github.com/tjentic/tjentic/issues/1056) still asks about any file written that way, where the repository has it refuse.

---

## 3. What a skill's author writes

Nothing for this design. TJ enforces a skill from what [#1081](https://github.com/tjentic/tjentic/pull/1081) has it say:

| To hold | The skill names |
| --- | --- |
| A file, a new file, or text added to a file | `covers-files`, `covers-new-files`, `covers-text` |
| A command | `covers-commands` |
| Any other tool, such as one that sends email | `covers-tools`, which this research asked for |
| Planning, reviewing, or reporting | `covers-moments`, at the first action that shows it |
| What you ask for | `covers-phrases`, in your message |

A skill that says none of these, and isn't always on, holds nothing. `tj skills check` refuses it before it is published.

---

## 4. What stays as it is

- **A session opened with `claude` or `codex`** has nothing of TJ's in it. Its skills load by their descriptions, and the merge check still asks about its files, where it refuses.
- **In a session TJ opened,** the client keeps its own tools, screens, sign-in, permission questions, sandbox and tool servers, and your own hooks.
- **Your permission mode** doesn't matter. TJ is asked in every one, including those that ask you nothing.
- **Commands you type yourself** in a Codex app aren't held. One typed while the agent works runs when its turn ends.
- **Other agents,** which speak the Agent Client Protocol, get no gate here. That protocol lets an app do an agent's writes and commands, which would be TJ's place to stand. It isn't checked.

---

## 5. The ways compared

Whether each can hold an action until its skills are there:

| Way | Files, commands | Inside a command | Other tools | Words | When TJ fails |
| --- | --- | --- | --- | --- | --- |
| The hook as it is today | One at a time | No | No | No | Goes ahead |
| **The hook that stops** | Yes | No | Yes. In Codex not web search or typing | No | Waits. In Codex by a guard not yet tested |
| **Claude asks TJ's relay** | Yes | No | Yes | No | Waits |
| **Codex works through TJ** | Yes | No | No, so the hook is asked | No | Nothing runs |
| The client's permission questions | Only in some modes | No | Only in some modes | No | Waits |
| TJ's own tools in place of the client's | Yes | No | No | No | Waits |
| Folders closed by the operating system | Files only | **Yes** | No | No | No command runs |
| A read-only project, with TJ making the changes | Files only | **Yes** | No | No | Nothing is written |
| Git's own hooks | Commits only | At the commit | No | No | Depends on the hook |
| TJ between the client and its model | Yes | No | Yes | **Yes** | Waits |
| TJ's own agent, #884's first idea | Yes | Its own sandbox decides | Yes | **Yes** | Waits |
| **The merge check** of [#1056](https://github.com/tjentic/tjentic/issues/1056) | At the merge | At the merge | No | No | No merge, where it is set to `refuse` |

This design uses the three ways in bold that hold an action, with the merge check behind them. Nothing holds an agent's thinking.

<details>
<summary>What does each of the three add?</summary>

- **The hook that stops,** with the merge check, gives Claude nearly all of it. It misses several things at once in Codex in a terminal, a `tj` that hangs there, and the last two rows of [1.1](#11-what-is-held-and-what-gets-past).
- **Claude asking TJ's relay** holds no more actions than that. It takes TJ out of Claude's hooks in an app, so nobody's hook settings and no stray output can let an action by.
- **Codex working through TJ** holds files, commands and typed text when Codex's hook doesn't run at all.

</details>

<details>
<summary>Why not the clients' permission questions?</summary>

- **Claude** asks its app in the `manual`, `auto` and `plan` modes, and not in `acceptEdits` or `bypassPermissions`. Rules that make it ask in nearly every mode replace your own choice of what it asks you.
- **Codex** asks about everything only under its `untrusted` policy. When TJ said yes there and the sandbox then made the command fail, Codex ran it again outside the sandbox without asking. Under `never` and `on-request` it didn't.

</details>

<details>
<summary>Why not TJ's own tools?</summary>

It works in both: with the client's editing and shell tools off, TJ's tool refused, then wrote. But the agent loses the client's own tools, and you lose what the client shows and asks about each edit. It holds nothing that the chosen ways don't.

</details>

<details>
<summary>Why not closed folders, or a read-only project?</summary>

- **Closed folders** are the only way that holds what a command does inside itself. On macOS, with Claude, a saved script couldn't write a closed `tests/` folder until the skill was read, while other writes worked.
- It needs a different sandbox on each system, Claude's documentation offers none on Windows itself, and it can't tell a new file or a text. It is the thing to add if scripts keep slipping past [#1087](https://github.com/tjentic/tjentic/pull/1087) and the merge check.
- **A read-only project** stops builds and commits as well. Claude's own edits failed in it.

</details>

<details>
<summary>Why not Git's hooks?</summary>

TJ can set them for one session, and one stopped even `git commit --no-verify`. But they replace the repository's own hooks, one option on the command line gets round them, and they come after the work is done. The merge check comes later still, and no option on a command gets round it.

</details>

<details>
<summary>Why not hold words?</summary>

- **Between the client and its model:** it worked in both. TJ held back a plan, added the skill and asked the model again, and the client never saw the first one.
- Claude sends a subscription's sign-in to whatever stands there, and [Anthropic's terms](https://code.claude.com/docs/en/legal-and-compliance) don't let a developer's program take that. So Claude would need an API key, paid by use, and TJ's own agent would too. OpenAI's terms weren't checked.
- **In an app,** the relay could hold each message back until it is checked. You would lose the text as it is written, for every message, to catch a few.
- Both stay possible. Nothing here stands in their way.

</details>

<details>
<summary>Why does a terminal keep the hook?</summary>

- **Claude:** no way was found for a program outside it to answer before an action when a person uses its own screen. Its mods can hold a call, but they run inside Claude, as a hook does, and only there.
- **Codex:** its screen can work through TJ. By a variable, `CODEX_EXEC_SERVER_URL`, local tool servers then failed to start. Through TJ's relay, with `codex --remote`, they started and TJ held files and commands, with Codex's own place still beside TJ's. That relay is the [core design's](../core.md#41-relay-codexs-terminal) to build, and it then gets this for little more.

</details>

---

## 6. How each part works

**One answer.**
- TJ's hook asks two things today: which skills an action needs, and whether new code was [judged for its lane](../../docs/lanes/README.md#stop-code-on-a-designs-model). `ask` asks both, and whatever a later gate adds, so the relay never holds less than the hook.
- `ask` works out what is lacking and gives it. Where it can't, [#1081's section 5.1](https://github.com/tjentic/tjentic/pull/1081) says what happens, for the relay as for the hook: `Unchecked` with what failed and how to go on, and `Go` for what TJ always lets through, such as a `tj` command.
- The relay names a command as the hook does, by its text and folder. So one that TJ can't read is stopped once, not once by each.

**Only at `refuse`.**
- `onFailure`, the guard, the relay's answers to Claude and Codex's place behind TJ are set only where the gate is at `refuse` when the chat opens.
- At `warn` and `off` today's hook stays instead, in an app too, since Claude waits for a relay that doesn't answer. So a broken `tj` stops nothing there.

**The hook.**
- It prints a refusal for `Stop` and `Unchecked`. Silence counts as a yes in both clients, so TJ always says no in words.
- Claude stops when the hook is missing, exits with an error, is killed or takes too long. It goes ahead when the hook prints something that isn't JSON, which `tj` never does.
- TJ gives up at 20 seconds and refuses. The client waits 60.
- On Windows, Codex gives the hook to PowerShell, so the guard is written for it there. The guard acts only once `tj` ends, so it can't stop a hang.

**Claude in an app.**
- The relay adds its entries to the app's `initialize`, or to TJ's own when the app sends none. It answers the requests that carry its name and passes the rest on.
- The same entries take the place of the hook after a compaction and for #1081's messages.
- A chat starts before `initialize`, so the hook still tells TJ that a chat is a copy. Where it can't, the copy only gets its skills again.
- A plain `claude -p` has no such connection, so it keeps the hook.

**Codex in an app.**
- **Every turn.** Codex goes back to its own place when a request names a folder and no environment. So TJ adds its own to each request that can choose one. A resumed or copied chat opens in Codex's own place, so TJ moves it at once. Codex's own review stays in its chat's place.
- **Reads pass, and the rest is asked about.** That covers writes, deletes, moves, commands and typed text, and any method a later Codex adds. The sandbox that each one names passes through unchanged.
- **Who it is for.** A chat has its own environment and token, which its subagents share. Each command names the chat of the agent that runs it, a subagent's too, and so does the list of each patch. TJ asks for that agent and gives it the text. Typed text names the process of the command that opened the shell.
- **A patch is judged whole.** Codex lists its files and the lines it adds to the app before the first write. TJ waits for that list, looks for `covers-text` in the added lines only, and refuses the first write, which ends the patch.
- **A write that no list names,** or that two agents' lists do, is one TJ can't read.
- **No second place.** With Codex's own `local` environment beside TJ's, Codex ran everything there once TJ's was gone, and said nothing. Alone, TJ's being gone stops everything.
- **Your own commands** need `local`. TJ gives it to the chat for that one command, between the agent's turns, and then takes it away.
- **When the exec server ends,** the action fails. Codex connects again, and TJ starts a new one. It stops with the chat.
- **When Codex refuses `environment/add`,** or the app names environments of its own, that chat keeps the hook alone.

**Several at once.**
- #1081 settles and builds this: a skill counts as had once the reply it was given in has been answered.
- The signals tested for it are Claude's `PostToolBatch` and, in an app, Codex's `thread/tokenUsage/updated`. TJ always receives the second, and keeps it from an app that asked not to get it.

---

## 7. What could go wrong

| Risk | Answer |
| --- | --- |
| `tj` is gone or broken, and every agent stops | The client names the program that failed. A person opens `claude` or `codex` itself and repairs it, or sets `mode = "warn"`, which new sessions follow |
| An update replaces `tj` under an open session | The hook runs the same path, and Cargo puts the new program there only once it is built. Test 14 makes calls while that happens |
| A slow machine reaches the 20 seconds | The action waits, and the agent can make it again. `tj report` counts each one |
| Codex changes its exec server | Each new Codex is tested before `clients.toml` moves. A newer one on a person's machine that refuses it gets the hook alone |
| A new kind of request puts a chat back on Codex's own place | The hook still asks. A test compares Codex's list of requests with those TJ knows at each new pin, as the relay's own does |
| TJ's relay dies in an app | The client loses its connection, and nothing it asked about runs |
| The skills' text can't be added after a refused write | TJ calls #1081's `compacted`, so nothing counts as had. The next write is refused too, the next refused command brings the text, and `tj report` says why |
| Another program on this machine finds TJ's port | It has no token, and is turned away |
| An organisation allows only its own hooks | In a terminal TJ says at the start that the session isn't held. In an app Claude still asks the relay, and Codex's files and commands still come through TJ, but its other tools get past |
| A Claude mod that you installed approves what TJ refused | Claude's documentation allows that on some sign-ins. The merge check still asks. Not tested |
| [#1056's page](https://github.com/tjentic/tjentic/issues/1056) says TJ's hook never stops a session by failing | #1081 already changed that, and decision 1 goes further. Whoever builds step 1 has that line corrected |
| The agent gets round TJ on purpose | Not stopped. The merge check needs a record for each file |

---

## 8. Tests

Native cases run the pinned clients on Linux, macOS and Windows in CI, with a stand-in model. "Each place" is both clients, in a terminal and in an app.

| # | Case | [Done when](requirements.md#4-done-when) |
| --- | --- | --- |
| 1 | In each place, in a subagent of the client's and in one TJ runs, a made-up skill covers a file, a command and a test tool server's tool. Each is refused once with the skill's last line in the next request, and then works | 1 |
| 2 | In each place, `tj` is deleted, then replaced by a program that exits 101, and by one that is killed. A file, a command and a tool server's call don't happen | 2 |
| 3 | The same with one that sleeps, in Claude, and in Codex in an app for the file and the command. In each app, the relay is stopped and then killed during a call, and in Codex the exec server too. Nothing runs anywhere else | 2 |
| 4 | Each row of #1081's section 5.1, and code nobody judged, in an app, through the relay: the same words as the hook's | 3 |
| 5 | At `warn`, case 2 and a `tj` that sleeps let everything through in each place | 8 |
| 6 | A project turns all hooks off at the start, and in a second case the agent writes that. The next write is still refused. With the person's or an organisation's setting, a session in a terminal opens and says it isn't held | 4 |
| 7 | Two writes in one reply, and a file and a command beside one that takes over ten seconds. None happens, the text comes once, and all do when made again. In Codex in a terminal the second happens, and the docs say so | 5 |
| 8 | With this repository's own skills, a hundred checks of an action no skill covers each take under a tenth of a second | 6 |
| 9 | With the hook taken away, Codex in an app writes, deletes, moves, runs and types into an open shell. Each is refused, with all 30,000 characters of the skill in the next request. Each again in a resumed chat, a copied one, a subagent whose parent has the skill, a review, and two chats at once | 1, 2, 7 |
| 10 | With the hook taken away, a patch to two files where a skill covers only the second writes neither. One that edits a file already holding `#[test]`, and adds none, brings no test skill | 1 |
| 11 | `claude` and `codex` opened by themselves get no argument, setting or variable of TJ's. `codex resume` by itself opens a chat that began in TJ's place, and runs a command | 8 |
| 12 | Codex in an app, with and without TJ: a write outside the sandbox, a question for more access, a local tool server, and a command the person types before, during and after a turn, give the same results | 9 |
| 13 | Codex refuses `environment/add`, `thread/inject_items` fails, or the app opts out of `thread/tokenUsage/updated`. The chat works, a covered write is refused until the skill has been given, and then goes | 1, 5 |
| 14 | Calls go on while an update replaces `tj`, and none is let through or wrongly stopped | 2, 6 |
| 15 | A program without the token can't connect | 9 |
| 16 | The docs hold the table in [1.1](#11-what-is-held-and-what-gets-past), and cases 1, 2, 3, 7 and 9 agree with each row they test | 10 |

---

## 9. Running it

- **Before:** #1081's first step and [#749](https://github.com/tjentic/tjentic/pull/749), which change the same files, are merged.
- **Turning it on:** nothing to do. It comes with `tj`'s own update, in sessions opened after it.
- **Going back:** revert the pull request. No data changes, and a chat that began in TJ's place opens without it.

---

## 10. Delivery

One pull request to `main`, in this order, each step passing the build by itself:

| # | Step | Tests | State |
| --- | --- | --- | --- |
| 1 | **The hook stops, in both clients,** and covers every tool. It starts by testing Codex's guard. If that doesn't hold, Codex in a terminal still goes ahead without `tj`, and Tommy hears that first | 1, 2, 3, 5 to 8, 11, 14, in a terminal | Waits for the yes |
| 2 | **Claude in an app asks TJ's relay** | 1 to 7, there | Needs 1 |
| 3 | **Codex in an app works through TJ.** It starts by testing whether Codex asks its hook there, which [section 11](#11-what-was-checked) couldn't | 1 to 5, 7, 9 to 13, 15 and 16, there | Needs 2 |

Each step changes `docs/project-standards/README.md`, whose list of what TJ can't stop becomes the table in [1.1](#11-what-is-held-and-what-gets-past).

<details>
<summary>Checklist answers</summary>

- **Hook as the last resort** (`tjentic:clients`): [section 5](#5-the-ways-compared) says what was tried outside. The hook keeps its `WORKAROUND` label, to go when each client's own screen lets another program answer.
- **Crates:** one package. The WebSocket is `tokio-tungstenite`, which the [core design](../core.md) compared with three others and chose for the relay.
- **Modules:** `agents::action` owns the answer, from gates that each own their rule. `agents::hook` and each client's folder only carry it. `codex::machine` owns Codex's exec server and nothing about skills.
- **Visibility:** `Gate` and `Answer` are public, as `Unread` is. `machine` is private to `codex`.
- **Wiring:** the launch names the session's folder, and `Gate` reads from it. The port and the token are made when a chat opens.
- **Names:** `action::Gate`, `action::Answer`, `codex::machine::Machine`.
- **Values:** the token is a newtype that never prints itself.
- **Entities, aggregates, events, storage:** none new.
- **State:** a skill given and a skill had are #1081's.
- **Ports:** none new. Both callers are real.
- **Wire types:** each client's folder owns its own. Fields TJ doesn't read pass through as they came.
- **Errors:** `HookError` stays, and becomes the reason in `Unchecked`. `machine::StartError` says why Codex has no machine: the exec server didn't start, or Codex refused it.
- **Panics:** none new. One in the working thread is `Unchecked`.
- **Tests:** [section 8](#8-tests). Unit for `ask`, native for the rest.
- **Toolchain:** unchanged.

</details>

---

## 11. What was checked

All of it on macOS, on 2 Jan 2027, with Claude Code 2.1.332 and Codex 0.172.0, new profiles and a stand-in model.

<details>
<summary>What was run, and what came of it</summary>

| Client | Test | Result |
| --- | --- | --- |
| Claude | A hook that is missing, exits 1, exits 101, is killed, is too slow, or prints words or wrong JSON | As today, all seven let a write through. With `onFailure: "block"` only the one that printed words did, as did one that printed nothing |
| Claude | The same in its own screen, with the hook missing | Written today, not written with `block` |
| Claude | All hooks off in a project's, a local or the person's settings, or written by the agent | The gate is off. With `disableAllHooks: false` from TJ it holds in all four |
| Claude | TJ answering through `initialize`, in `bypassPermissions` | A no, no answer, and TJ gone each stop the call. A project's or the person's setting changes nothing. It was asked for files, commands, subagents and their calls, skills, questions, leaving plan mode and a tool server's tool |
| Claude | Two writes in one reply | Counted at once, the second was written. Counted at `PostToolBatch`, neither was, also in a subagent |
| Claude | Text added to a message, by a hook and through `initialize` | It reached the model. With no answer, the model wasn't asked |
| Claude | A compaction, and a subagent's start, told to TJ through `initialize` | Both came, and text given back reached the next request. The start of a copied chat didn't come |
| Claude | 30,000 characters of skills through `initialize` | Whole in a refusal. Added to a message they were cut, and came whole in parts |
| Claude | The end of a turn | The text had reached the app before TJ was asked |
| Codex | Working through TJ in an app, added with `environment/add`, a token and a child on stdio | TJ saw writes, deletes, moves, commands and typed text. A no stopped writes, commands and typed text. A wrong token got nothing |
| Codex | The same in its own screen, through a relay with `codex --remote` | Files and commands passed or were refused, and a local tool server worked, all with `local` beside TJ's environment. When TJ set the environment only at the chat's start, the screen's first turn took it away again |
| Codex | A chat resumed or copied, with the environment given straight after, or at its next turn | It ran through TJ both ways. Resumed without TJ, it ran by itself |
| Codex | Its own review | It ran in the same chat, through TJ |
| Codex | Two chats in one app | Each came through its own environment |
| Codex | A patch of two files, the first refused | Neither was written. The list with the added lines had come before the first write |
| Codex | A command the person types | It failed with TJ's environment alone. Given `local` for that command, it ran between turns, and not during one. The agent's commands still came through TJ |
| Codex | TJ gone | With `local` beside TJ's environment, everything ran there. With TJ's alone, nothing ran |
| Codex | The exec server ended in the middle of a chat | Two commands failed, and the next ran through TJ |
| Codex | The sandbox, and a question for more access | A folder outside stayed closed, and the question reached the person |
| Codex | The skills' text after a refused write | `thread/inject_items` put it in the next request, and the app was shown nothing. 30,000 characters came whole, as they did in a command's refusal |
| Codex | Several commands in one reply, beside a slow one | Counted at once, the second went ahead. Counted at `thread/tokenUsage/updated`, which came after the slow one, the covered ones were all refused and then all passed |
| Codex | Text added to a message with `additionalContext` | It reached the model |
| Codex | Its own subagent, in an app | It worked in its parent's environment. Its command and its patch's list named its own chat. Its refused write brought the text to it and not to its parent, and then it wrote |
| Both | [The other ways](#5-the-ways-compared): permission questions, TJ's own tools, closed folders and a read-only project (Claude), Git's hooks, and standing before the model | As that section says |
| TJ | The installed hook, with one skill | 5 ms a call, the middle of 20 |

</details>

**Not tested:**
- Linux and Windows, a real model, and T3 Code or any other app itself.
- **Codex's own hook, in any way:** whether Codex asks it while TJ's environment is the chat's only one, what follows when it fails, and the guard. Its documentation says that Codex goes on after a failed hook, and that exit code 2 stops the call.
- If Codex doesn't ask its hook there, its other tools get past in an app. Step 3 tests that first, and Tommy hears of it before the merge.
- An organisation's settings in either client, and Claude's web search.
- A skill that names one of Codex's own other tools.

---

## 12. Open questions

- [ ] [Decision 1](#13-decisions): build this, knowing that a missing or broken `tj` then stops every agent it opened (owner: Tommy)
- [ ] Whether Codex's guard holds, and whether Codex asks its hook in TJ's place (owner: whoever builds steps 1 and 3)

Sources: TJ at `3bc0e209`, #1081 at `adeb5ba6`, and the clients' documentation: [Claude Code hooks](https://code.claude.com/docs/en/hooks), [permissions](https://code.claude.com/docs/en/permissions) and [Codex hooks](https://learn.chatgpt.com/docs/hooks), read 2 Jan 2027.
