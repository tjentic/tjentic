# TJ works with any agent, anywhere it runs: design

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Owner | Tommy |
| Requirements | [What it must do](requirements.md) |
| Builds on | [#635](https://github.com/tjentic/tjentic/pull/635), which opens a handoff in any terminal, and the [core design](../core.md) |

### In 30 seconds

- An app starts TJ's small program in place of the agent: `tj-claude`, `tj-codex` or, for Google's Antigravity, `tj-agy`. In a terminal you run `tj claude` or `tj codex`, as today.
- One shared path works out what the conversation gets. It never asks which agent or app it has.
- Each agent has one small part that speaks its protocol. One part covers every agent that speaks ACP.
- The app still runs the chat. TJ adds its part as the chat starts and passes the rest through.

---

## 1. How it fits together

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    you(["You"]):::outside
    app["Any terminal, app or editor"]:::outside
    subgraph boundary["TJ"]
        parts["One part per protocol#58;<br>Claude, Codex, ACP"]:::inside
        core["What every session gets"]:::inside
        open["Opens or messages a chat"]:::inside
    end
    repo[("The repository")]:::outside
    agent["The agent, unmodified"]:::outside

    you -->|"1 type and read"| app
    app -->|"2 starts it<br>as the agent"| parts
    parts -->|"3 asks what this<br>folder gets"| core
    core -->|"4 reads its choices"| repo
    parts -->|"5 passes it on with<br>TJ's part added"| agent
    core -->|"6 hands over<br>work or a notice"| open
    open -->|"7 opens a tab<br>or thread, or<br>messages one"| app

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You talk to the agent in whichever terminal, app or editor you like. |
| 2 | It runs TJ's program where it would run the agent, and talks to it as it would to the agent. |
| 3 | The part names the agent, the folder and the conversation, never the app. |
| 4 | The repository chooses its plugins and settings. |
| 5 | TJ adds standards, plugins and tools. Every other message passes unchanged, both ways. |
| 6 | A handoff names the folder, title, model, effort and first message. A notice names the conversation. |
| 7 | Only this part knows a terminal or app by name. |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ"
inside.parts = { name = "One part per protocol: Claude, Codex, ACP" }
inside.core = { name = "What every session gets" }
inside.open = { name = "Opens or messages a chat" }
outside.you = { name = "You", kind = "person" }
outside.app = { name = "Any terminal, app or editor" }
outside.agent = { name = "The agent, unmodified" }
outside.repo = { name = "The repository", kind = "store" }
moves = [
    { source = "you", target = "app", what = "type and read", detail = "You talk to the agent in whichever terminal, app or editor you like." },
    { source = "app", target = "parts", what = "starts it as the agent", detail = "It runs TJ's program where it would run the agent, and talks to it as it would to the agent." },
    { source = "parts", target = "core", what = "asks what this folder gets", detail = "The part names the agent, the folder and the conversation, never the app." },
    { source = "core", target = "repo", what = "reads its choices", detail = "The repository chooses its plugins and settings." },
    { source = "parts", target = "agent", what = "passes it on with TJ's part added", detail = "TJ adds standards, plugins and tools. Every other message passes unchanged, both ways." },
    { source = "core", target = "open", what = "hands over work or a notice", detail = "A handoff names the folder, title, model, effort and first message. A notice names the conversation." },
    { source = "open", target = "app", what = "opens a tab or thread, or messages one", detail = "Only this part knows a terminal or app by name." },
]
```

</details>

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| One shared path, with a part per protocol: Claude Code, Codex, ACP | Decided | A feature is written once. Going through ACP for Claude and Codex would lose their own plugins. | Every start |
| An untrusted repository gives nothing, in any agent or app. `tj trust` asks you once, on a terminal. | Proposed | An app shows no trust question, and a repository's plugins can run commands as you | What an app's first chat in a new repository does |
| TJ uses a T3 Code chat's own access, only to open and message chats | Proposed | `tj handoff` and notices then work there. It is held in memory, never saved. | What TJ may do in T3 Code |
| In T3 Code, `delegate_task`, `create_threads`, `t3_thread_launch` and `t3_thread_configure` are off for agents | Proposed | With them an agent picks its own model, past the lanes | Agents in T3 Code use `tj handoff` |
| Generic by default: a file for one agent, app or terminal only where something can't be generic | Decided | Tommy, 20 and 24 Dec 2026 | The layout of `src/` |
| The store starts again | Proposed | It allows only two agents today. TJ copies the old one beside it first. | Every session closes once, at the update |
| Two pull requests: the file moves, then the features | Proposed | Moves alone are quick to check and stop blocking other work | Accepting this page asks for the split |

---

## 2. Worked example

1. **You open a chat in T3 Code with Codex, in the `tjentic` repository.**
   - T3 Code starts `tj-codex`, which starts `codex` and passes messages between them.
2. **T3 Code asks Codex for a new conversation.**
   - `tj-codex` asks the installed `tj` what this folder gets. `tj` checks for its own update and that you trust the repository.
   - It adds the plugins at their pins, the standards and TJ's tools to that request.
3. **The agent runs `tj handoff`** for separate work, on lane L4.
   - TJ opens a T3 Code chat on that lane's model. Its first line is `TJ handoff 7d0c…`, followed by the task.
   - The new chat's `tj-codex` reads that line and takes the item for the new chat before the agent sees the message.
4. **You open a chat in a repository you haven't trusted.** T3 Code shows:

```text
TJ hasn't started this conversation: you haven't trusted /home/you/projects/demo.
Its plugins can run commands as you. To trust it, run in a terminal: tj trust /home/you/projects/demo
```

---

## 3. The boundary

TJ and an app are separate programs. Neither copies the other, and each works without the other.

| The app does | TJ does |
| --- | --- |
| Shows and saves the chat, starts and stops the agent, asks you for approvals, lists models, links machines | Standards, plugins at their pins, lanes, work items, pull request waits, handoffs and who owns an item |

TJ reads only the messages it has to add to or answer, and passes the rest on unread. Where the app already does something TJ needs, such as opening a chat, TJ asks the app.

| Command | Where it works |
| --- | --- |
| `tj handoff`, work items, lanes, reviews, plugin reloads, pull request waits | Everywhere, from the same code |
| `tj recover` | Any terminal: it reopens the chat in the terminal you run it in. T3 Code's chat list does this job there. |
| `tj message`, and continuing on another machine | Not built by this change. In a terminal they'd go in `terminal/`; T3 Code has its own. |

---

## 4. Starting a conversation

### 4.1 What counts as a conversation

| Agent | A conversation | Passed to the agent untouched | Refused, saying why |
| --- | --- | --- | --- |
| Claude Code | `stream-json` input with an ID from `--session-id` or `--resume` | `--no-session-persistence`, which T3 Code uses for titles, and its other commands, such as `--version` and the sign-in check | `stream-json` input with no ID, `--continue` or `--fork-session` |
| Codex | `thread/start`, `thread/resume` and `thread/fork` in `codex app-server` | Its other requests and commands | A thread request TJ can't read |
| ACP | `session/new`, `session/load`, `session/resume` and `session/fork` | Its other requests, `--version` and its sign-in | The agent's own terminal screen: TJ can't add its part there, so run the agent itself |

A start in none of these columns is refused too. So no conversation runs without TJ's part unless you chose that.

### 4.2 Trust

Before anything of the repository's is read, TJ checks that you trust it. It accepts the agent's own record, which Claude Code and Codex keep, or your answer to `tj trust`, which covers every agent. A worktree takes its repository's answer. `tj trust` asks on a terminal and takes no `--yes`, so an agent can't answer for you.

### 4.3 What TJ adds

| | Claude Code | Codex | ACP agents |
| --- | --- | --- | --- |
| Speaks | `stream-json`, one process per conversation | JSON-RPC, one `codex app-server` for many | JSON-RPC, one process for one or more |
| Standards | `appendSystemPrompt` in the first message, with `--system-prompt-snapshot off` so a resume gets the current ones, and the subagents' file `tj claude` passes | `developerInstructions` on each thread request | The agent's own field where it has one, as Antigravity does. Otherwise ahead of the first message, and each later message carries one line naming the TJ tool that returns them, because a compaction can drop the first. |
| TJ's tools | Its arguments | `config` on the same requests | `mcpServers` on the session requests |
| Plugins | Loaded by Claude | Loaded by Codex, through `config` | Their skills, listed and opened through a TJ tool. ACP has no plugins, so their hooks don't run. |
| Memory notes | Its settings, as in `tj claude` | As in `tj codex` | With the standards, saved through TJ's tool |
| Tools switched off | `--disallowedTools` | `config` | TJ stands between the agent and T3 Code's tool server, and leaves the four out of its list |
| A plugin's new pin | Between turns, a resume in a new process with the new folders, as the [core design](../core.md#33-claude-driver) decided. `reload_plugins` would leave the old copy loaded beside the new. | A new folder beside the old one, and a resume with the new text | The skills tool gives the new version; changed standards go in with the next message |
| A lane's model | TJ's table | TJ's table | Your `[lanes]` settings, set through the agent's `model` option. Without one, a handoff to it is refused and says so. |
| A refusal | Its own error ends the turn | Its own error answers the request | Its own error answers the request |

[#614](https://github.com/tjentic/tjentic/pull/614) decides when a running session reloads; this change gives each part its place to do it. Where Codex keeps the old standards, the new ones go in with its next message, as the [core design](../core.md#32-codex-driver) decided.

**The app's choices stand:** its instructions, permission mode, model and effort. TJ decides only which plugins are on and which tools are off. Permission lists are joined, and a refusal in either wins, so Claude still can't edit the notes folder directly.

**A conversation resumed while its last process is still ending** waits up to 10 seconds for it, then is refused.

### 4.4 Which conversation is calling

Claude Code and Codex name the conversation themselves, as today. ACP doesn't, so TJ gives each ACP conversation's tools their own random token as an argument, and ties it to the conversation's ID when the agent returns one. ACP agents hand work over with a `handoff` tool, which every agent gets and which runs the same code as `tj handoff`. Run in an ACP agent's shell, the command says to use the tool.

### 4.5 Updates and names

The small program only passes messages. For each new conversation it runs the installed `tj`, which checks for an update as every start does. So a program an app keeps open for days still prepares each conversation with the current `tj`, and an update never interrupts another conversation. If an update changes how the two talk, new conversations are refused until you restart the app, and the message says so.

`cargo install` places one extra program, `tj-agent`. TJ gives it a name for each agent beside `tj`: a hard link, or a copy on Windows. It refreshes them after each install and update, and when your settings name a new agent. `tj agents` prints each one's path, for an app's settings.

---

## 5. Handoffs and notices

`tj handoff` finds where it runs and opens the chat there. In a terminal that is #635's work. In T3 Code, `T3CODE_THREAD_ID` marks the sender, `t3_thread_launch` takes the folder, title, model, effort and first message, and `t3_thread_send` delivers a notice. The chat uses the sender's own agent setting, or the only one T3 Code lists for another agent; with several, the handoff is refused and names them.

The first line carries the handoff's ID, as in the worked example. An ID works once, for a handoff still waiting. In an app TJ has no file for, a handoff opens in your default terminal, and a notice goes in with your next message.

---

## 6. File layout

Generic by default. Rust pairs each folder with a file of the same name that lists what is in it, such as `agents.rs` for `agents/`; the folder holds the code. This is the whole of `src/` once the change is built:

```text
src/
  main.rs, lib.rs
  cli/               one small file per command: reads its arguments, prints the result
  bin/tj-agent.rs    the small program an app starts; only calls agents/relay.rs
  domain/            the rules, with no files or network: agents, items, lanes, sessions, reviews, plugins

  agents.rs          only lists the files in agents/
  agents/
    trust.rs         shared: whether you trust this repository
    prepare.rs       shared: works out the plugins, standards, tools and lane a chat gets
    relay.rs         shared: passes messages between the app and the agent
    notices.rs       shared: gives a running chat its messages and notices
    claude/          starts Claude Code and speaks its protocol
    codex/           starts Codex and speaks its protocol
    acp/             the same for every agent that speaks ACP
      antigravity.rs only what Antigravity does differently

  terminal.rs        picks the terminal and opens a session in it
  terminal/
    script.rs, system.rs, template.rs    any terminal, on each system, or your own command
    tmux.rs, kitty.rs, ghostty.rs        only how each opens a tab beside yours
    recover.rs       tj recover, in any terminal
  app/
    t3code.rs        only how T3 Code opens or messages a chat, and its tools to switch off

  history/           saved chats: shared, claude.rs, codex.rs
  notes/             memory notes: shared, claude.rs
  plugins/           marketplace, pinned copies, reloads: shared, claude.rs
  review/            running a review: shared, claude.rs

  project/           what a repository selects
  github/, azure/    trackers
  sqlite/, ipc/, processes/, update/
  config.rs, folders.rs, worktree.rs and the other single files, without their Claude and Codex parts
```

| Today | Moves to |
| --- | --- |
| `claude.rs`, `claude/monitor.rs`, `hosts/claude/`, `config.rs`'s `[claude]` table, `folders.rs`'s Claude profile | `agents/claude/` |
| `codex.rs`, `codex/`, `hosts/codex/`, `folders.rs`'s Codex profile | `agents/codex/` |
| `Client`'s and `Family`'s variants, their default lanes, and the variables that name a caller | Each agent's own folder |
| The shared part of `cli/launch.rs`, and `cli/handoff.rs`'s claim on a transfer | `agents/prepare.rs` |
| `hosts.rs` | `agents/notices.rs` |
| `sqlite/trust.rs`'s use in `codex/driver.rs` | `agents/trust.rs`, for every agent |
| `claude/memory.rs` | `notes/claude.rs` |
| `claude/installs.rs`, `marketplace`, `revisions` | `plugins/` |
| `headless` | `review/` |
| What `cli/recover.rs` does, beyond its arguments | `terminal/recover.rs` |

---

## 7. Options considered

<details>
<summary>What each choice was made instead of</summary>

| Choice | Chosen | Instead of |
| --- | --- | --- |
| How agents differ | One shared path and one part per protocol. 91% of TJ's code is shared already. | One path with no per-agent parts: each agent starts, takes instructions and reports errors its own way. A full part for each ACP agent: most need little or nothing of their own. |
| Where TJ sits | Between the app and the agent, speaking the agent's protocol | A plugin or setting for each app: every app needs its own, and an unknown one gets nothing. TJ's own app: a bigger project, on hold. |
| How an app reaches TJ | One program, under a name per agent | `tj claude` with any argument: these settings hold a program, not a command with a word after it. A script: some apps can't start one on Windows. |
| Updates | The installed `tj` prepares each conversation | Updating the running program: it would have to stop other conversations' turns |
| Trust in an app | Refuse, and `tj trust` on a terminal | Asking in the chat: another agent can send a message there. Starting without the repository's part: nobody would know. |
| Who owns a handoff's item | An ID in the first line | A variable: T3 Code starts one Codex process for many chats, so it can't differ between them |
| T3 Code's own part | One file, `app/t3code.rs` | None: opening a chat there needs its own tools. A settings table for any app: no second app needs one yet. |
| TJ's tools for other agents | Added by TJ in the conversation | T3 Code's own list of tools: tools without standards or lanes, and only there |

</details>

---

## 8. What could go wrong

| Risk or limit | Answer |
| --- | --- |
| An app that gives no way to choose its program can't use TJ | Nothing TJ can do from outside. The docs list the apps tested. |
| Codex's VS Code extension may not work with TJ | OpenAI says changing the program it starts [can break parts of it](https://learn.chatgpt.com/docs/developer-settings). Codex in a terminal or T3 Code isn't affected. |
| An agent started without TJ's program gets nothing from TJ, and TJ can't warn there | The docs give the setting for each agent. `tj sessions` lists what TJ started. |
| T3 Code's Cursor, Pi, Muse and OpenCode options don't speak ACP | Each would need a part of its own, not promised here. OpenCode also runs through T3 Code's ACP option. |
| An ACP agent with no instructions field may ignore the reminder after a compaction | Only its own field prevents that. The docs say which agents have one. |
| T3 Code can rename its tools | A test checks the four names against the version the docs give; a newer version is checked against done-when 5 and 6. `schedule_task` stays on: you ask for a schedule yourself. |
| An app TJ has no file for may offer its own tools that start agents | They stay on, because TJ can't know them |
| An update takes minutes: 1 minute 18 seconds on 24 Dec 2026. T3 Code waits 5 minutes for Claude and 2 for a Codex conversation. | After that the turn fails, and sending it again continues the build |
| On Windows TJ can't replace itself while it runs | The refusal, which today names only `tj`, also says to close TJ's chats in apps |
| Two copies of one conversation start at once | The store refuses the second, as today |
| Each agent's own subagents pick a model, as in `tj claude` and `tj codex` today | Unchanged here; the [core design](../core.md) replaces them |

---

## 9. Tests

| Tier | Cases |
| --- | --- |
| Native: a fake model, the pinned Claude and Codex, and OpenCode for ACP | Done-when 1 to 4 and 6, read from the requests each agent sends, through a terminal, a stand-in for T3 Code and a plain test app. A resume after the standards changed carries only the new ones. A Claude subagent's request carries them. A moved pin leaves one copy of the plugin. |
| Integration | Done-when 5, 7 and 9: an untrusted repository gives nothing in each agent. Each refused start in 4.1 says why. Sending again after a refusal starts. Other messages pass byte for byte. Nothing but the agent writes to standard output. Stopping and resuming at once works. Nothing outlives the program. A handoff's ID gives the new chat the item, once. An ACP pull request wait belongs to its conversation. An ID with `/`, `..` or `:` stays inside TJ's folders. The names are refreshed after an update. The Windows refusal names chats in apps. |
| A check in the suite | Done-when 10: only `agents/` and files named after an agent name one, and only `terminal/` and `app/` name a terminal or app |
| By hand, before merging | Done-when 1 to 9 in T3 Code on two linked machines, with Claude, Codex and Antigravity on Gemini, and done-when 1 for Claude in VS Code |

---

## 10. Running it

1. Close every TJ session once, because an older `tj` and the new store [can't run together](https://github.com/tjentic/tjentic/issues/641).
2. Update as usual. TJ copies the old store beside the new one and starts empty: saved chats stay, but links from chats to items are made again.
3. In T3 Code, set each agent's program to the path `tj agents` prints. Do the same on each machine.

**To go back,** clear those settings, revert the pull request and put the store's copy back.

---

## 11. Delivery

After [#541](https://github.com/tjentic/tjentic/pull/541), [#535](https://github.com/tjentic/tjentic/pull/535) and #635 merge, since each changes files this moves:

| Pull request, to `main` | Holds | Passes when |
| --- | --- | --- |
| 1. The layout | Section 6's moves, with the visibility they need, and no change in behaviour | Every existing test passes with only its paths changed |
| 2. The features, in order | The shared path, trust and the store; Claude and Codex through apps; T3 Code's file; ACP | Section 9 |

The `tjentic` plugin's `overview` and `clients` skills then change in their own publisher. #592 stays open for the Codex features still missing, such as [reviews](https://github.com/tjentic/tjentic/issues/337).

---

## 12. Rust checklist

| Subject | Answer |
| --- | --- |
| Crates | One package, with one more binary target, `tj-agent` |
| Modules | Section 6. The library holds everything but `cli/`, `main.rs` and `bin/`. What moves out of `cli` and `hosts` becomes public to the binary, and nothing else does. |
| Wiring | `main` reads the settings, builds the list of agents and passes it to each command. That list is the only place an agent is chosen. |
| Values | `domain::agent::Agent`, a checked lowercase name, replaces the `Client` enum. `Model` replaces `Family`; each agent's part checks its own names. `NativeId` replaces the UUID in `Handle`: 1 to 200 characters, none of them control characters. Claude's and Codex's parts still require a UUID. |
| Handles and files | `agent:id` splits at the first `:`, which an agent's name can't hold. Lock files are named by a hash of the handle. |
| Ports | `Driver` gains the agent's name, profile, caller, trust record and default lanes. Opening a chat is a port with two real adapters, `terminal` and `app::t3code`. |
| Storage | The baseline is rewritten. All seven `host` checks go: `sessions`, `launches`, `items`, `messages`, `recipient_launches`, `pr_waits` and `reports`. So does the 36-character check on `messages.native_id`. `trusted_folders` holds one answer for every agent. |
| Errors | One enum per protocol for a start it refuses, one for trust, and one for a chat that couldn't be opened |
| Panics, events | None added |
| Dependencies | ACP's messages use the official crate the [core design](../core.md) chose; T3 Code's tools use `rmcp`, which TJ has |
| Tests, toolchain | Section 9; the toolchain is unchanged |

---

## 13. What was checked

**Tested on 24 Dec 2026** with fake models:

- **Claude Code 2.1.357:** plugins, tools, standards, resuming, tools switched off and the error result ([results](https://github.com/tjentic/tjentic/issues/545#issuecomment-8018813749)).
- **Codex 0.172.0, sent what T3 Code sends:** two conversations in one process each got only their own plugin and standards, kept T3 Code's text, lost the four tools, and took newer standards after a resume and a fork.
- **OpenCode 1.19.6, as an ACP agent TJ has no code for:** a new conversation got the standards and TJ's tools, and its call to create a work item reached a stand-in for TJ.

**Not tested:**

- T3 Code or VS Code themselves, Antigravity or a Gemini model, and Windows.
- `t3_thread_launch`, `t3_thread_send`, and taking an item from a chat's first line.
- For ACP: resuming, skills through a TJ tool, the reminder line, the token and leaving tools out of T3 Code's list.
- Restarting Claude under an app when a pin moves, and joined permission lists.

There are no open questions. TJ's code was read at `d1873d8`, and T3 Code at [`ca6bfa9`](https://github.com/pingdotgg/t3code/tree/ca6bfa9b2c9c3fd86ffe4cbfe5361d964d48a445), on 24 Dec 2026.
