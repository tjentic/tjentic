# TJ works with any agent, anywhere it runs

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Owner | Tommy |
| Items | [#545](https://github.com/tjentic/tjentic/issues/545), the live view across machines that [#642](https://github.com/tjentic/tjentic/issues/642) asks for |
| Also does | The file layout of [#592](https://github.com/tjentic/tjentic/issues/592), as Tommy set it on 20 Dec 2026, and [#606](https://github.com/tjentic/tjentic/issues/606). #592 stays open for the Codex features still missing, such as [reviews](https://github.com/tjentic/tjentic/issues/337). |
| Builds on | [#635](https://github.com/tjentic/tjentic/pull/635), which opens a handoff in any terminal |
| Level | Brief: a new feature with several approaches. It rewrites the development store's baseline, which needs no higher level. |
| Scope | Claude Code, Codex and agents that speak the [Agent Client Protocol](https://agentclientprotocol.com) (ACP), such as Google's Antigravity, which runs Gemini models. In any terminal, app or editor that lets you choose the program it starts. |

### In 30 seconds

- Whatever starts an agent starts TJ's small program for it instead: `tj-claude`, `tj-codex` or, for Antigravity, `tj-agy`. That can be a terminal, a desktop app, an editor or a script.
- Every conversation then gets the repository's standards and plugins, TJ's tools and its lanes, decided by one shared path. Each agent has one small part that speaks its protocol, as in [T3 Code](https://github.com/pingdotgg/t3code).
- One part covers every ACP agent, so a new one usually needs a setting and not new code.
- Nothing in the shared path knows which app it is in. T3 Code is the first app tested, and shows every linked machine's conversations live, which is what #642 asks for.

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

## 2. Requirements

**Problem.** TJ's sessions work only on a terminal, only in Claude Code and Codex, and a handoff never opens in an app. An app or editor that starts an agent itself gets nothing from TJ, and nothing says so. T3 Code runs many agents and already shows unpushed work on other machines, where #620 showed nothing for 5 hours 24 minutes.

**For** anyone who uses TJ, with whatever agent and wherever they run it.

**Goals**

- A conversation gets the same standards, tools and lanes in any agent and wherever it is opened.
- A terminal or app TJ has never heard of works without a change to TJ, apart from opening new sessions there.
- From any linked machine you see what the others are working on, with no report or extra repository.

**Non-goals:** changing any app or agent, TJ's own dashboard or [view](core.md#42-how-claudes-conversation-is-shown), showing terminal conversations in an app, and stopping two machines from taking one item.

**Constraints:** Linux, macOS and Windows; agents run unmodified; TJ uses only each agent's own interface.

**Done when**

1. In a terminal, in T3 Code and in a test app TJ has no code for, a new and a resumed conversation in Claude Code and Codex get the project's plugins at their pins, TJ's tools and the always-on standards, and keep the app's own instructions. In the two apps, so does one in an ACP agent.
2. From a T3 Code conversation in each agent, TJ creates a work item, waits for a pull request and delivers its notice.
3. Two projects with different plugins, open at once in one app, each get their own.
4. An app's other uses of the agent, such as its sign-in check, version check and thread titles, work as before.
5. `tj handoff` is the same command everywhere. From T3 Code it opens a chat there; from any terminal it opens the new session as [#635](https://github.com/tjentic/tjentic/pull/635) does, in a tab beside the sender's where the terminal allows it and otherwise in your default terminal. Both use the lane's model and effort.
6. In T3 Code the agent isn't offered the tools that start another agent or change a model.
7. When TJ can't start a conversation, the app shows why.
8. A second linked machine shows a T3 Code conversation while it runs.
9. No code outside an agent's own part asks which agent it is.

## 3. Approach

**Who does what.** TJ and an app such as T3 Code are separate programs. Neither copies the other, and each works without the other.

| The app does | TJ does |
| --- | --- |
| Shows and saves the chat, starts and stops the agent, asks you for approvals, lists models, links machines | Standards, plugins at their pins, lanes, work items, pull request waits, handoffs and who owns an item |

TJ reads only the messages it has to add to or answer, and passes the rest on unread. Where the app already does something TJ needs, such as opening a thread, TJ asks the app to do it.

**One rule:** the shared path takes an agent, a folder and a conversation, and decides everything the session gets. It never asks which agent or app it has. `tj claude` and `tj codex` use it too. Each TJ tool, such as creating a work item, has one implementation that every agent calls and that behaves the same in each.

1. **Starting.** TJ installs one small program under a name for each agent, and the name says which agent it stands for. It takes exactly the agent's own arguments and runs the `tj` beside it. A leading path to the real agent, which VS Code's Claude extension adds, is accepted. On a terminal, Claude Code and Codex open their own screen, as today.
2. **Deciding what is a conversation.** Anything else, such as `--version` or a sign-in check, runs the agent untouched.
3. **Preparing it** as today: update check, plugin pins, launch record and cleanup.
4. **Adding TJ's part** through the agent's own protocol:

| | Claude Code | Codex | ACP agents |
| --- | --- | --- | --- |
| Speaks | `stream-json`, one process per conversation | JSON-RPC, one `codex app-server` for many | JSON-RPC, one process for one or more |
| Standards | `appendSystemPrompt` in the first message | `developerInstructions` on each `thread/start`, `thread/resume` and `thread/fork` | The agent's own field where it has one, as Antigravity does; otherwise ahead of the first message, as T3 Code does |
| TJ's tools | Its arguments | `config` on the same requests | `mcpServers` on `session/new`, `session/load` and `session/resume` |
| Plugins | Loaded by Claude | Loaded by Codex, through `config` | Their skills, listed and opened through a TJ tool. ACP has no plugins, so their hooks don't run. |
| A plugin's new pin | Its `reload_plugins` message, and a resume for changed standards | A new folder beside the old one, and a resume with the new text | The skills tool gives the new version; changed standards go in with the next message |
| A lane's model | TJ's table | TJ's table | Your `[lanes]` settings, set through the agent's `model` option. Without one, a handoff to it is refused and says so. |
| A refusal | Its own error ends the turn | Its own error answers the request | Its own error answers the request |

   The shared path says that a pin moved, and each part applies it its own way. [#614](https://github.com/tjentic/tjentic/pull/614) decides when a running session reloads; this change only gives each part its place to do it.

   Standards that changed since a conversation last ran go in with its next message where the agent keeps the old ones, as the [core design](core.md#32-codex-driver) decided for Codex.

5. **Keeping the app's choices.** Its instructions, permission mode, model and effort stand. Where both set something, TJ decides only which plugins are on and which tools are off.
6. **Opening or messaging a chat.** The commands and the text they send are generic. Terminals work as #635 built them. An app needs a small file only when it opens chats its own way: T3 Code's uses `t3_thread_launch`, which takes everything a handoff names, and `t3_thread_send`, which delivers a notice. TJ uses the conversation's own T3 Code access, held in memory and never saved. Elsewhere a notice goes in with your next message.
7. **Ending** when either side does, passing on the agent's exit code. TJ writes only to standard error.

| Choice | Chosen | Instead of |
| --- | --- | --- |
| How agents differ | One shared path and one part per protocol. 91% of TJ's code is shared already. T3 Code does the same, with thousands of lines per agent. | One path with no per-agent parts: each agent starts, takes instructions and reports errors its own way. A full part for each ACP agent: most need little or nothing of their own. Claude and Codex through ACP: they'd lose their own plugins and reloads. |
| Where TJ sits | Between the app and the agent, speaking the agent's protocol | A plugin or setting for each app: every app needs its own, and an unknown one gets nothing. TJ's own app: a bigger project, still open. |
| How an app reaches TJ | One program, installed under a name per agent | `tj claude` with any argument: these settings hold a program, not a command with a word after it. A script: some apps can't start one on Windows. |
| TJ's tools for other agents | Added by TJ in the conversation | T3 Code's own list of tools for every agent: it would give tools without standards or lanes, and only in T3 Code |
| Codex's plugins | Set per conversation | Set when Codex starts: one process serves every project, and [Codex loaded nothing that way](core.md#32-codex-driver) |
| A folder Codex isn't trusted in | Refused, with the command that trusts it | Asking on the terminal: there may be none. Starting without the standards: nobody would know. |
| An update found when Codex's first conversation starts | TJ updates, starts Codex again and repeats the app's opening message | Checking when the process starts: every sign-in check would wait for a build |

**File structure.** Generic by default. An agent, app or terminal gets a file of its own only for what can't be done generically. Rust pairs each folder with a file of the same name that lists what is in it, such as `agents.rs` for `agents/`; the folder holds the code. This is the whole of `src/` once the change is built:

```text
src/
  main.rs, lib.rs
  cli/               one small file per command: reads its arguments, prints the result
  domain/            the rules, with no files or network: items, lanes, sessions, reviews, plugins

  agents.rs          only lists the files in agents/
  agents/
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
  config.rs, folders.rs, worktree.rs and the other single files, as today
```

| Today | Moves to |
| --- | --- |
| `claude.rs`, `claude/monitor.rs`, `hosts/claude/` | `agents/claude/` |
| `codex.rs`, `codex/`, `hosts/codex/` | `agents/codex/` |
| The shared part of `cli/launch.rs` | `agents/prepare.rs` |
| `hosts.rs` | `agents/notices.rs` |
| `claude/memory.rs` | `notes/claude.rs` |
| `claude/installs.rs`, `marketplace`, `revisions` | `plugins/` |
| `headless` | `review/` |
| What `cli/recover.rs` does, beyond its arguments | `terminal/recover.rs` |

| Command | Where it works |
| --- | --- |
| `tj handoff`, work items, lanes, reviews, plugin reloads, pull request waits | Everywhere, from the same code |
| `tj recover` | Any terminal: it reopens the chat in the terminal you run it in. T3 Code's chat list does this job there. |
| `tj message`, and continuing on another machine | Not built by this change. In a terminal they'd go in `terminal/`; T3 Code has its own. |

**Rust checklist.** One package, one more binary target. The store's six columns that allow only `claude` or `codex` take any agent name, and a conversation's ID is the agent's own text, since ACP's isn't a UUID. `cli::launch` splits: preparing a session moves to a module every path calls. `agents` holds the shared path and one module per protocol; `antigravity` is there for its own instructions field. Opening a session is one port with two real adapters, `terminal` and `app::t3code`. Errors: one enum per protocol for a start it refuses, one for a session that couldn't be opened. One launch record per conversation. ACP's messages use the official crate the [core design](core.md) chose. Toolchain: unchanged.

**Order of work,** in two pull requests, after [#541](https://github.com/tjentic/tjentic/pull/541), [#535](https://github.com/tjentic/tjentic/pull/535) and #635 merge, since each changes files this moves. First the moves alone, with no change in behaviour, so other work isn't blocked for long. Then the shared path and the store; Claude and Codex through apps; T3 Code's file; and ACP, each step passing on its own.

## 4. Tests

- **Native, with a fake model, the pinned Claude and Codex, and OpenCode as the ACP agent:** done-when 1 to 4, read from the requests each agent sends. The same cases run through a terminal, a stand-in for T3 Code and a plain test app, so a case that passes in only one place fails the build.
- **Integration:** other arguments and messages pass byte for byte; a refusal shows its reason and sending again starts; an update puts nothing on standard output; nothing outlives the program; T3 Code and a terminal each get the five things a handoff names; an ACP agent with no lane settings refuses a handoff.
- **A check in the test suite:** only `terminal/` and `app/` name a terminal or app, and only an agent's own file names an agent.
- **By hand, before merging:** done-when 1 to 8 in T3 Code on two linked machines, with Claude, Codex and Antigravity on Gemini, and done-when 1 for Claude in VS Code.

## 5. Risks and limits

| Risk or limit | Answer |
| --- | --- |
| An app that gives no way to choose its program can't use TJ | Nothing TJ can do from outside. The docs list the apps tested. |
| OpenAI advises against changing the program in its [Codex editor extension](https://learn.chatgpt.com/docs/developer-settings) | Not promised or tested here. |
| An agent started without TJ's program gets nothing from TJ, and TJ can't warn there | The docs give the setting for each agent. `tj sessions` lists what TJ started. |
| T3 Code's Cursor, Pi, Muse and OpenCode options don't speak ACP | Each would need a part of its own, not promised here. OpenCode also runs through T3 Code's ACP option. |
| An ACP agent's own terminal screen isn't covered | It has no shared protocol there. It works in apps and editors that speak ACP. |
| The store's baseline changes, so TJ starts a new store the first time it opens the old one | It copies the old one beside it first, as every baseline change does. |
| An app TJ has no part for may offer its own tools that start agents | They stay on, because TJ can't know them. Adding a part for the app also lists its tools to switch off. |
| T3 Code's tools can change. Off today: `delegate_task`, `create_threads`, `t3_thread_launch`, `t3_thread_configure`. | The docs name the version tested, and a newer one is checked against done-when 5. `schedule_task` stays on: you ask for a schedule yourself. |
| An update takes minutes: 1 minute 18 seconds on 24 Dec 2026. T3 Code waits 5 minutes for Claude and 2 for a Codex conversation. | After that the turn fails, and sending it again continues the build. |
| On Windows TJ can't replace itself while it runs | The refusal says to close TJ's sessions, those in apps included, and gives the command. |
| Each client's own subagents pick a model, as in `tj claude` and `tj codex` today | Unchanged here; the [core design](core.md) replaces them. |

**Tested on 24 Dec 2026** with fake models. Claude Code 2.1.357: plugins, tools, standards, resuming, tools switched off and the error result ([results](https://github.com/tjentic/tjentic/issues/545#issuecomment-8018813749)). Codex 0.172.0, sent what T3 Code sends: two conversations in one process each got only their own plugin and standards, kept T3 Code's text, lost the four tools, and took newer standards after a resume and a fork.

OpenCode 1.19.6, as an ACP agent TJ has no code for: a new conversation got the standards and TJ's tools, and its call to create a work item reached a stand-in for TJ. The added part named no agent, only the protocol.

**Not tested:** T3 Code or VS Code themselves, resuming an ACP conversation, plugin skills through a TJ tool, Antigravity or a Gemini model, `t3_thread_launch` and `t3_thread_send`, work items and notices from an app, repeating Codex's opening message after an update, and Windows. T3 Code was read at [`ca6bfa9`](https://github.com/pingdotgg/t3code/tree/ca6bfa9b2c9c3fd86ffe4cbfe5361d964d48a445).
