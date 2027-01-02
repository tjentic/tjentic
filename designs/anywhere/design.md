# TJ works with any agent, anywhere it runs: design

| Fact | Value |
| --- | --- |
| Status | Accepted, 24 Dec 2026, on Tommy's go-ahead |
| Owner | Tommy |
| Requirements | [What it must do](requirements.md) |
| Builds on | [#635](https://github.com/tjentic/tjentic/pull/635), which opens a handoff in any terminal, and the [core design](../core.md) |

### In 30 seconds

- An app starts TJ's small program in place of the agent: `tj-claude`, `tj-codex` or, for Google's Antigravity, `tj-agy`. In a terminal you run `tj claude` or `tj codex`, as today.
- One shared path works out what the conversation gets. It never asks which agent or app it has.
- Each agent has one small part that speaks its protocol. One part covers every agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP).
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
| TJ starts an agent only in a folder you trust. `tj trust` asks once for every project on the computer, and `tj trust <folder>` for that folder and everything in it. Either yes holds now and later, for every agent, app and command, and `tj setup` offers the first. Where neither covers a repository, a terminal start asks about that repository alone, and "No" doesn't start the agent. In an app the chat is refused until you say yes in a terminal. A folder outside Git, or one above the chat's folder, is asked about only when it holds an agent's files. Your home folder's own files are yours and aren't asked about. | Refusing in an app: decided, Tommy, 24 Dec 2026. One yes for every project, or for a folder and everything in it: decided, Tommy, [31 Dec 2026](https://github.com/tjentic/tjentic/issues/958). The rest: accepted, 24 Dec 2026. | A question for every repository is tiresome. An app shows no trust question, and a repository's plugins can run commands as you. Codex can record trust without asking, so an agent's own record isn't enough. | One question per machine. After that yes, any project you download can run commands as you without a question. Without it, one question for each repository outside a folder you trust, `tj claude` included. Today "No" to `tj codex` starts Codex with the repository's settings left out; run plain `codex` for that. |
| Your yes to TJ also answers Claude Code's own trust question, wherever TJ starts it in a terminal and the yes covers all that Claude's answer would | Decided, Tommy, [31 Dec 2026](https://github.com/tjentic/tjentic/issues/959) | One yes is meant for every command. Otherwise Claude asks again in each repository. | One value for each repository in Claude's own `.claude.json`, which also holds your sign-in |
| TJ uses T3 Code's access to open and message chats, and stands between ACP agents and T3 Code's tools | Decided | `tj handoff` and notices then work there. A chat's access is held in memory, never saved. A closed chat is woken with T3 Code's own `t3` command. | What TJ may do in T3 Code |
| In T3 Code, `delegate_task`, `create_threads`, `t3_thread_launch` and `t3_thread_configure` are off for agents. `schedule_task` stays. | Decided | With the four an agent picks its own model, past the lanes. You ask for a schedule yourself. | Agents in T3 Code use `tj handoff` |
| Generic by default: a file for one agent, app or terminal only where something can't be generic | Decided | Tommy, 20 and 24 Dec 2026 | The layout of `src/` |
| The store starts again | Decided | It allows only two agents today. TJ copies the old one beside it first. | Every session closes once. Links from chats to items, waiting pull request notices and undelivered messages are made again. Trust answers are kept apart, so later changes to the store don't ask again, but this first one does. |
| ACP agents get less: a plugin's skills but not its hooks, lanes only from your settings, and standards that can fade in a long chat | Decided | ACP has no plugins, and most of these agents have no field for instructions | Antigravity has such a field, so its standards stay |
| A start TJ can't identify is refused, such as Claude's `--continue` in an app. A first message can also fail while TJ updates, after 2 minutes in Codex or 5 in Claude; sending it again works. | Decided | Otherwise a chat would run without your standards, and nobody would know | Rare starts in some apps |
| Two pull requests: the file moves, then the features | Decided | Moves alone are quick to check and stop blocking other work | Accepting this page asks for the split |

---

## 2. Worked example

1. **You open a chat in T3 Code with Codex, in the `tjentic` repository.**
   - T3 Code starts `tj-codex`, which starts `codex` and passes messages between them.
2. **T3 Code asks Codex for a new conversation.**
   - `tj-codex` asks the installed `tj` what this folder gets. `tj` checks for its own update and that you trust the repository.
   - It adds the plugins at their pins, the standards and TJ's tools to that request.
3. **The agent runs `tj handoff`** for separate work, on lane L4.
   - TJ opens a T3 Code chat on that lane's model. Its first line is `TJ handoff 7d0c…`, followed by the task.
   - The new chat's `tj-codex` finds that line and takes the item for the new chat before the agent sees the message.
4. **You open a chat in a repository you haven't trusted.** T3 Code shows:

```text
TJ hasn't started this conversation: you haven't trusted /home/you/projects/demo.
Its plugins can run commands as you. To trust it, run in a terminal: tj trust /home/you/projects/demo
To trust every project on this computer: tj trust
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

TJ reads the columns from left to right, and the first that fits decides.

| Agent | Passed to the agent, as [4.2](#42-trust) allows | A conversation | Refused, saying why |
| --- | --- | --- | --- |
| Claude Code | `--no-session-persistence`, which T3 Code uses for titles and checks; its own commands that open no chat, such as `auth`; `--version` and `--help`; a one-off question: `-p` with no `stream-json` input, `--resume`, `--continue`, `--session-id` or `--fork-session` | `stream-json` input with an ID from `--session-id` or `--resume`, and neither `--continue` nor `--fork-session` | Anything else, such as `--continue`, `-p` with `--resume`, or no ID |
| Codex | Its own commands that open no chat, such as `login`; `exec` without `resume`, a one-off question; `--version` and `--help`; in `app-server`, every other request, `config/read` and `skills/list` included | `thread/start`, `thread/resume` and `thread/fork` in `app-server`, and `turn/start` or `thread/settings/update` when it names a folder other than the chat's | Anything else, such as `exec resume`, `mcp-server`, `app-server` with a `--listen` other than `stdio://`, a request TJ can't read, or its terminal screen, which `tj codex` opens |
| ACP | `--version`, `--help` and its sign-in; every request 4.3 doesn't change | `session/new`, `session/load`, `session/resume` and `session/fork` | Anything else, such as a session request TJ can't read, a way to connect other than standard input and output, or its own terminal screen: TJ can't add its part there, so run the agent itself |

An app that ran its chats with `--no-session-persistence` or as separate one-off questions would get no standards, and the docs say so.

VS Code's Claude extension puts the path of the real `claude` first; TJ accepts it and reads the rest.

### 4.2 Trust

**TJ never starts an agent, or opens a chat, in a folder you haven't trusted.** It checks its own record of your answers, which covers every agent, first. Requests TJ knows only list or read, such as `config/read` and `thread/list`, pass. Any other request that names a folder, in a `cwd` or `cwds` field at any depth, is checked like a conversation's, in Codex and ACP alike.

| Step | Rule |
| --- | --- |
| Which folder | The one the agent will work in: the folder a request or Codex's `--cd` names, otherwise the one the program was started in. A Codex chat resumed or forked with no folder named uses its saved one, which TJ reads from Codex first. The path must be absolute, with no `.` or `..`, or the start is refused. The agent gets it as the app wrote it. TJ keeps the folder its links led to when it was checked, and compares later paths with that. |
| Every project on this computer | A yes from `tj trust` with no folder answers every question below, folders above and other drives included. It is recorded without a path. |
| Whose answer | Otherwise the repository's, recorded by its Git folder, for its main folder, its worktrees and the folders inside them, up to any folder with a `.git` of its own. The main folder is the one the Git folder's own `core.worktree` names, as in a submodule, otherwise its parent; a bare repository has none. A worktree counts only when the repository's own record of it already names that folder. TJ reads those files itself before any Git command runs there, so nothing Git does in the folder can change the record first. Any other folder with a `.git` needs its own yes, recorded by its own path, so Git files someone else wrote can't borrow one. The question and a refusal name the repository by its main folder, where a yes for everything covers every worktree. They name its Git folder instead when a yes for everything in the main folder wouldn't cover every worktree, as in a bare repository or a submodule with worktrees, when that folder doesn't lead back to the repository, or when it is or holds your home folder, or is the top of a drive. |
| Folders above it | One that holds an agent's files needs a yes too, found by these same rules, so a yes for its repository counts. The question is there because Claude Code also starts the servers in a parent's `.mcp.json`. These are the folders above the path as given and as its links lead, and for a worktree its own parents. Only your home folder isn't asked about. |
| A folder outside Git | It needs its own yes when it holds an agent's files, unless it is your home folder. Otherwise there is nothing to trust, so TJ starts and records nothing. It looks again at each start. |
| A repository that holds your home folder | Its yes doesn't cover the folders below, which count as folders outside Git |
| Everything in a folder | A yes from `tj trust <folder>` is recorded by where that folder really is, and counts for each question above about a folder in it, itself included, or about a repository whose Git folder is in it, so a worktree elsewhere is covered. Names are compared whole, so `work` doesn't cover `work-other`. A link in it that leads outside needs a yes for where it leads, and so does a folder above it that holds an agent's files. Given for your home folder, it covers every project there. |

An agent's files are what it loads by itself, such as `.claude/`, `.codex/`, `.mcp.json`, `CLAUDE.md` and `AGENTS.md`. Each agent's part lists its own, and TJ looks for all of them, whichever agent starts.

**Without a yes:**

- **In a terminal,** `tj claude` and `tj codex` ask. "No" doesn't start the agent. A "yes" answers the agents' own questions too: TJ tells Codex the folder is trusted for each session, and gives Claude Code its answer first where the yes covers all of it, as below.
- **In an app,** the conversation is refused. So is a request that moves an open Codex chat there. In a trusted folder the move goes through. TJ's tools then work in the new folder, and the chat keeps the plugins it started with until it is resumed.
  - The message names the first repository or folder that lacks a yes. For a repository it gives `tj trust <folder>`, and says that this trusts everything in it.
  - For a single folder outside Git, such as one above the chat's, it says to start `tj claude` or `tj codex` in the chat's folder in a terminal, which asks about that folder alone. It adds `tj trust <folder>` as the wider choice, but never for your home folder, one above it or the top of a drive.
- **A start that is no conversation,** such as a title or a sign-in, runs in a new, empty folder that TJ makes and then removes, so it has nothing to load.
  - The folder is inside TJ's own state folder, which only you can write to, never a shared temporary one. If a folder above that needs a yes and has none, the start is refused.
  - TJ changes `--cd` to match, adds Codex's `--skip-git-repo-check`, and says on standard error why it moved the start, naming `tj trust`.
- **A program that will hold several chats** starts in such a folder too, since each chat's request names its own. Where a request for a new chat names none, TJ adds the one the app started the program in.
- **`tj review`** keeps its own rule: it runs its reviewer in a checkout with every setting of the repository's left out.
- **`tj trust`** asks whether you trust every project on this computer, any you download or clone later included. "No" takes that yes back and lists the yeses for single folders and repositories, which stay.
- **`tj trust <folder>`** asks about that folder and everything in it. After a yes it asks about each folder above that needs one too, or no start in the folder would work.
  - "No" takes back every yes whose question named that folder, a repository's own from `tj claude` included, also once the folder is gone. It lists the yeses inside, which stay, and names any other that still covers the folder.
  - Before it asks, it says when the folder already has a yes that "No" takes back.
  - In a worktree of a repository without a yes, it first names the repository's own command, since a yes for the worktree's folder covers that worktree alone.
  - Where a wider yes covers the folder, it names that yes and the command that takes it back. It then asks only when the folder has a yes of its own to take back, or a folder above still needs one.
- **`tj setup`** asks about every project, while neither that nor any folder is trusted with everything in it. "No" or Enter goes on to the current repository's own question.
- **Each of the three** asks on a terminal, has no option that answers for you, and refuses to run inside an agent's session. That stops accidents. It can't stop an agent that sets out to get round it, since that agent already runs commands as you.

**Claude Code's own question.** Claude Code asks by itself in a terminal. TJ answers it just before a terminal start, and before it moves work to Claude at a usage limit:

| Part | Rule |
| --- | --- |
| The answer | `projects["<path>"].hasTrustDialogAccepted` set to `true` in Claude's `.claude.json`, the one way [Claude's docs](https://code.claude.com/docs/en/permissions.md#what-runs-before-you-trust-a-folder) give. No flag or setting covers a session or every folder. |
| For which path | The one Claude looks up, with its letters composed as Claude composes them (Unicode NFC): a repository's main folder, a submodule's own, a bare repository's Git folder, or where that is named `.git` the folder that holds it, or the folder itself outside Git. A repository inside another is never covered, so each gets its answer when TJ first starts there. |
| Only after your yes | Your yes must cover all that Claude's answer covers. For a repository that is every worktree, so a yes that holds one worktree of a bare repository isn't enough. For a folder outside Git, and one that holds a bare repository as `.git`, it is everything in the folder, so only `tj trust <folder>` or `tj trust` is. Your home folder gets no answer, since Claude keeps none for it. |
| How it is written | TJ takes the lock Claude takes, the folder `.claude.json.lock`, and reads the file again. It puts in that one value and leaves every other byte. Just before it swaps the new file in, it checks that nobody wrote the file meanwhile, since Claude sometimes writes without the lock. The file keeps its permissions and any link to it. |
| When it can't | No file yet, one TJ can't read, a lock that stays held, an older `.config.json` in the profile that Claude reads instead, or a shared Git folder whose name doesn't end in `.git` or `.bare` and that isn't a submodule's, which Claude's versions record differently, or on Linux and Windows a path that composing would change: TJ changes nothing and starts Claude, which asks as before. At a usage limit TJ then doesn't move work to Claude. |
| In an app | Nothing is written: Claude asks no question there |
| "No" to `tj trust` | TJ no longer starts there. Claude's answer stays, for Claude started without TJ. |

The answers are in a file of their own beside the store, so a new store keeps them. The answers you gave for Codex before this change aren't copied, because they were for Codex alone.

This matters in an app: Claude Code 2.1.358, started as an app does, ran an untrusted repository's hook without asking. An agent's own record doesn't count either: Codex 0.172.0 wrote `trusted` for a new folder without asking, when a program started a thread there with a write sandbox.

### 4.3 What TJ adds

| | Claude Code | Codex | ACP agents |
| --- | --- | --- | --- |
| Speaks | `stream-json`, one process per conversation | JSON-RPC, one `codex app-server` for many | JSON-RPC, one process for one or more |
| Standards | `appendSystemPrompt` in the first message, after the app's own text, whether the app put that in the message or in a flag. An app that sends no `initialize` gets one from TJ, whose answer TJ keeps. With `--system-prompt-snapshot off` so a resume gets the current ones, and the subagents' file `tj claude` passes | `developerInstructions` on each thread request | The agent's own field where it has one, as Antigravity does. Otherwise ahead of the first message, and each later message carries one line naming the TJ tool that returns them, because a compaction can drop the first. A message that starts with `/` is left alone, so the agent still sees its command. |
| TJ's tools. They ask TJ's small program for the chat's current folder, since the program may have started elsewhere. | Its arguments | `config` on the same requests | `mcpServers` on the session requests |
| Plugins | Loaded by Claude | Loaded by Codex, through `config` | Their skills, listed and opened through a TJ tool. ACP has no plugins, so their hooks don't run. |
| Memory notes | Its settings, as in `tj claude` | As in `tj codex` | With the standards, saved through TJ's tool |
| Tools switched off | `--disallowedTools` | `config`, on both of T3 Code's servers, `t3-code` and `t3-code-direct` | TJ stands between the agent and T3 Code's tool server. It leaves the four out of lists and searches, and refuses them by name, also inside T3 Code's `tool_call`. It removes the `T3_ACP_MCP_*` variables, which let a shell reach the same tools when the agent has none, so schedules stay through the tool server only. |
| A plugin's new pin | Between turns, a resume in a new process with the new folders, as the [core design](../core.md#33-claude-driver) decided. `reload_plugins` would leave the old copy loaded beside the new. | A new folder beside the old one, and a resume with the new text | The skills tool gives the new version; changed standards go in with the next message |
| A lane's model | TJ's table | TJ's table | Your `[lanes]` settings, set through the agent's `model` option. Without one, a handoff to it is refused and says so. |
| A refusal | Its own error ends the turn | Its own error answers the request | Its own error answers the request |

[#614](https://github.com/tjentic/tjentic/pull/614) decides when a running session reloads; this change gives each part its place to do it. Where Codex keeps the old standards, the new ones go in with its next message, as the [core design](../core.md#32-codex-driver) decided.

**The app's choices stand:** its instructions, permission mode, model and effort. TJ decides only which plugins are on and which tools are off. Permission lists are joined, and a refusal in either wins, so Claude still can't edit the notes folder directly.

**A conversation resumed while its last process is still ending** waits up to 10 seconds for it, then is refused.

### 4.4 Which conversation is calling

Claude Code and Codex name the conversation themselves, as today. ACP doesn't, so TJ gives each ACP conversation's tools their own random token as an argument, and ties it to the conversation's ID when the agent returns one.

`tj handoff` in an ACP agent's shell finds TJ's small program among its parent processes, and so the conversation. Where that program holds several, the command can't tell which one asks, and says to use the `handoff` tool. Every agent gets that tool, and it runs the same code.

### 4.5 Updates and names

The small program passes messages. For each new conversation it runs the installed `tj`, which checks for an update as every start does, prepares the conversation and exits. So a program an app keeps open for days still prepares each conversation with the current `tj`.

**The small program owns its conversations,** as the long-lived `tj claude` does today. `tj` records each launch, and holds its plugin copies, under the small program's process rather than its own. Copies are held per conversation, so closing one chat releases only its own. The small program also holds a lock for each copy a chat uses, in TJ's own folder and not in the copy. TJ takes the same lock before it deletes a copy, so it never deletes one in use, even after the store starts again.

When the agent refuses to open a conversation, the record that request made ends. Otherwise a record ends:

| Agent | A conversation's record ends |
| --- | --- |
| Claude Code | With its process |
| Codex | When the app closes the thread or its process ends |
| ACP | On `session/close`, or when its process ends |

Resuming a conversation the same program still holds keeps its record. Only one held by another program waits, as in 4.3.

The small program never opens the store. It asks the installed `tj` for each write, so it can't keep an old store in use or meet one it doesn't know.

**An update never stops another conversation's turn,** with two limits:

- If it changes how the two programs talk, new conversations are refused until you restart the app, and the message says so.
- If it changes the store's layout, TJ's tools in chats already open fail until you reopen them. A terminal session that is still open also keeps the old store in use, so new conversations wait until it closes. [#641](https://github.com/tjentic/tjentic/issues/641) owns both.

`cargo install` places one extra program, `tj-agent`. TJ gives it a name for each agent beside `tj`: a hard link, or a copy on Windows. `tj agents` makes and refreshes the names and prints each one's path, for an app's settings.

Both installers and the update run it, and so does the command a Windows refusal prints. Windows can't overwrite a program that is running, so a copy in use is renamed aside first and removed later.

You add another ACP agent in your own `config.toml`, never in a repository's, because it names a program to run:

```toml
[agents.opencode]
command = ["opencode", "acp"]
files = ["opencode.json", ".opencode"]   # what it loads from a folder, for the trust check
```

Both keys are required.

---

## 5. Handoffs and notices

`tj handoff` finds where it runs and opens the chat there. In a terminal that is #635's work.

In T3 Code, the agent's own marker names the sender's conversation, as today, and `T3CODE_THREAD_ID`, which T3 Code sets for each chat, says the chat is in T3 Code.

The small program that runs the sender's chat holds that chat's access, so `tj handoff` asks it, over TJ's own local socket, to call `t3_thread_launch` with the folder, title, model, effort and first message. The new chat uses the sender's own agent setting, or the only one T3 Code lists for another agent; with several, the handoff is refused and names them.

**Who owns the item.** The first line carries the handoff's ID, as in the worked example. An ID works once, for a handoff still waiting. T3 Code wraps an ACP agent's first message in its own instructions, so `app/t3code.rs` finds your text inside them.

**A notice** goes in through the same access while the chat is open. T3 Code ends an idle chat's agent, after 2 minutes by default, and its access with it.

TJ then wakes the chat with `t3 thread send`, where T3 Code's `t3` command is installed. Without it, and in an app TJ has no file for, the notice goes in with your next message. A handoff from such an app opens in your default terminal.

---

## 6. File layout

Generic by default. Rust pairs each folder with a file of the same name that lists what is in it, such as `agents.rs` for `agents/`; the folder holds the code. This is the whole of `src/` once the change is built:

```text
src/
  main.rs, lib.rs
  cli/               one small file per command: reads its arguments, prints the result
  bin/tj-agent.rs    the small program an app starts; only calls agents/relay.rs
  domain/            the rules, with no files or network: agents, items, lanes, sessions, reviews, plugins

  session.rs         lists the shared session modules
  session/
    startup.rs       works out the plugins, standards, tools and lane a chat gets
    context.rs       selects the host once per invocation
    presence.rs      checks whether the owning session is open
  agents.rs          only lists the files in agents/
  agents/
    trust.rs         shared: whether you trust this repository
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
  app.rs             selects the app and exposes its thread status and session variables
  app/
    t3code.rs        thread identity and activity, opening or messaging a chat and tools to switch off

  history/           saved chats: shared, claude.rs, codex.rs
  notes/             memory notes: shared, claude.rs
  plugins/           marketplace, pinned copies, reloads: shared, claude.rs, codex.rs
  review/            running a review: shared, claude.rs

  project/           what a repository selects
  github/, azure/    trackers
  sqlite/, ipc/, processes/, update/
  config.rs, folders.rs, worktree.rs and the other single files, without their Claude and Codex parts
```

**Plain moves,** the first pull request:

| Today | Moves to |
| --- | --- |
| `claude.rs`, `claude/monitor.rs`, `hosts/claude/` | `agents/claude/` |
| `codex.rs`, `codex/`, `hosts/codex/` | `agents/codex/` |
| `hosts.rs` | `agents/notices.rs` |
| `claude/memory.rs` | `notes/claude.rs` |
| `claude/installs.rs`, `marketplace`, `revisions` | `plugins/` |
| `headless` | `review/` |
| What `cli/plugins.rs`, `notes.rs`, `update.rs` and `selection.rs` do beyond their arguments | `plugins/`, `notes/`, `update/` and `project/` |
| What `cli/recover.rs` does beyond its arguments | `terminal/recover.rs` |
| What `cli/launch.rs` and `presence.rs` do beyond their arguments, and `cli/handoff.rs`'s claim on a transfer | `session/startup.rs` |

These leave `cli/` for the library, so what they take from `cli` today, such as `Invocation` and `Service`, moves first: what a command was started with becomes plain values it passes.

- **What several commands share** gets a small file beside what it works on: `ipc/runtime.rs`, `sqlite/lock.rs`, `project/items.rs`, `project/pinned.rs`, `update/gate.rs`, `update/program.rs`, `notes/session.rs` and `plugins/upstream.rs`. Arguments that several commands take are in `cli/arguments.rs`.
- **The background program's own work,** polling and delivering, stays in `cli.rs` and `cli/runtime.rs` until the second pull request moves it to `agents/notices.rs` with its Claude and Codex branches.
- **The moved code has its own error types** with today's messages, because the library may not use `anyhow`.

**Reshaped,** in the second pull request:

| Today | Becomes |
| --- | --- |
| `Client`'s and `Family`'s variants, their default lanes, and the variables that name a caller | Each agent's own folder |
| The Claude and Codex branches in `cli.rs` and in `cli/`'s `mcp.rs`, `sessions.rs`, `items.rs`, `review.rs` and `launch.rs`, `terminal/recover.rs` and `session/startup.rs` | Methods of each agent's `Driver` |
| `config.rs`'s `[claude]` table, `folders.rs`'s two profiles, and the profile variables and `--host claude` in `cli/handoff.rs` | Each agent's own folder |
| Codex's trust question in `cli/codex.rs`, and its record in `codex/driver.rs` and `sqlite/trust.rs` | `agents/trust.rs`, for every agent |
| `project/selection.rs`'s reading of each agent's settings files, `Selection::of_session` and `of_review` in `domain/plugin.rs`, and `Place::Codex` in `domain/plugin/replica.rs`, `revisions/copies.rs`, `ipc/` and `cli/runtime.rs` | `plugins/claude.rs` and `plugins/codex.rs`. The lists in a repository's files must still agree, and a difference is still refused, with a message made from the list of agents. A copy's place becomes TJ's own folder or a named agent's profile. |
| `codex_holding` in `processes.rs` | `agents/codex/` |
| `update.rs`'s refusals that name `claude` and `codex` | Text made from the list of agents |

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
| Trust | Don't start, and `tj trust` on a terminal, for every project or one folder | A yes for each repository alone: a question for every project you ever open. An option for the wider yes: the common case would need the longer command. Asking in the chat: another agent can send a message there. Starting without the repository's part: each agent leaves out different files, and in an app nobody would know. The agent's own record: Codex can write it without asking. |
| Who owns a handoff's item | An ID in the first line | A variable: T3 Code starts one Codex process for many chats, so it can't differ between them |
| Waking a closed T3 Code chat | T3 Code's own `t3 thread send`, which signs itself in on that machine for the one call | Saving the chat's access: T3 Code ends it with the chat, and TJ would hold a secret on disk |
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
| An agent's list of files misses one it loads | A folder outside Git, or one above, could load it without a question. A repository is always asked about. Each new agent version is checked against its list. |
| A chat can reach other folders: ones the app adds with `--add-dir`, or ones below where it started | Claude Code loaded an added folder's skills, but not its hooks, servers or `CLAUDE.md`. Only the start folder and those above it are checked. |
| Claude Code may keep an entry in `~/.claude/projects` for each new folder of TJ's | Not tested. T3 Code's titles name their own folder. If entries pile up, TJ removes its own when the start ends. |
| A title or one-off question in an untrusted folder can't read the project, and a relative path in its arguments finds nothing | It runs without them, or fails and the app says so. A file it writes there is lost. TJ's line on standard error says why, and after your yes it runs in the project. |
| A yes covers what comes later: another branch, someone's fork you check out, or a new project at the same path | A yes is for the repository or folder, not its contents. `tj trust <folder>` takes it back. |
| A yes for every project covers one you download only to look at | The question says so. To be asked about such projects, trust the folder that holds your own with `tj trust <folder>` instead. The same command takes each yes back. |
| An older `tj`, or a chat it opened, reads a yes for every project, or for a folder and everything in it | It may not know that kind, and then refuses to start or move a chat until it is updated and the chat reopened. The file's layout number stays the same, so files without a new kind work in both, and TJ still reads every kind saved before. |
| A new Codex version adds a request that opens or moves a chat | One that names a folder is checked at run time (4.2). One that names none could open a chat in its saved folder until TJ knows it, so a test compares Codex's and ACP's requests with the ones TJ knows at each new pin and fails on a new one. |
| Files appear in a folder while its chat is open | The agent may load them, as in any chat you opened. The next start asks. |
| Claude Code's `.claude.json` holds your sign-in, and every Claude session writes it | TJ writes it once for each repository, as 4.2 says. A Claude that writes without its lock in the instant between TJ's last check and the swap would lose that one save. Claude's own saves have the same gap, and a longer one. |
| Two copies of one conversation start at once | The store refuses the second, as today |
| Each agent's own subagents pick a model, as in `tj claude` and `tj codex` today | Unchanged here; the [core design](../core.md) replaces them |

---

## 9. Tests

| Tier | Cases |
| --- | --- |
| Native: a fake model, the pinned Claude and Codex, and OpenCode for ACP | Done-when 1 to 4 and 6, read from the requests each agent sends, through a terminal, a stand-in for T3 Code and a plain test app. The stand-in offers both of T3 Code's Codex servers and, for ACP, its `tool_call`, its shell command and its wrapped first message. A resume after the standards changed carries only the new ones. A Claude subagent's request carries them. A moved pin leaves one copy of the plugin. |
| Trust: integration, with the hook and server cases native | Done-when 9: no agent starts in an untrusted repository, also when its own record trusts it, and after "No" in a terminal. A title, a sign-in, `exec --cd` and an ACP program started there run in a new folder of TJ's, gone afterwards, and none of the repository's hooks or servers runs. A folder outside Git with an agent's files is asked about, one without isn't, and one that gains them is asked about at the next start. An agent's files in a folder above are asked about, above a repository, a worktree or the home folder too, but not in the home folder itself. A yes covers no folder below one outside Git, nor below a repository that holds the home folder. A linked project and a linked home work, and are checked where they lead and where they are. A submodule and a separate Git folder start after a yes. A `.git` file or `core.worktree` that names a trusted repository gets no yes, also when the worktree record it names is over a day old, and a bare repository gives none to its parent. A relative path or one with `..` is refused. TJ's folder is inside its state folder, and "No" to `tj trust` takes back a yes. A yes for every project covers a repository anywhere, folders above it included. A yes for a folder covers a repository cloned there later and a worktree elsewhere of one there. It covers neither a repository outside, one in a folder whose name only starts the same, nor one a link in it leads to. An agent's files above it are asked about in the same run. The command in a refusal, answered yes, lets every worktree of that repository start. Taking it back leaves the yeses to single repositories, and a file of answers from before it still counts. A start in a repository's subfolder asks nothing more, and a title is refused when a folder above it holds an agent's files and has no yes. A request TJ doesn't know is checked when it names a folder, and a new one in a pinned version fails the test. A moved Codex chat is refused in an untrusted folder. A Codex chat resumed with no folder named opens in its saved one, and a message that names the chat's own folder runs no `tj`. Claude's own question is answered for a repository, a worktree, a submodule, a bare repository and a folder outside Git, each by the path Claude uses, and natively Claude opens without it. Nothing is written without a yes, or with one for less than Claude's answer covers: one worktree of a bare repository, one folder alone, or a bare `.git` without the folder around it. Nor is it for the home folder, with no file, one that isn't JSON, an older file Claude reads instead or a held lock. Another save made meanwhile is kept. A work item, a wait and a note from a chat go to its own project when its program started in another folder, or the chat moved. |
| Integration | Done-when 5 and 7: `tj trust`, with a folder and without, and `tj setup` refuse inside a session. Each refused start in 4.1 says why, one that fits two columns takes the first, and one that fits none is refused. Sending again after a refusal starts. Other messages pass byte for byte. Nothing but the agent writes to standard output. Stopping and resuming at once works, and so does resuming in the same program. Neither a moved pin nor a new store deletes a copy an open chat uses. A chat the agent refuses to open leaves no record. An app that sends no `initialize` still gets the standards. An app's own instructions stay, sent either way. The `handoff` tool works in a program that holds two chats. Nothing outlives the program. A handoff's ID gives the new chat the item, once. A notice wakes a closed chat, or waits for its next message. An ACP pull request wait belongs to its conversation. An ID with `/`, `..` or `:` stays inside TJ's folders. The names are refreshed after an update. The Windows refusal names chats in apps. |
| A check in the suite | Done-when 10: an agent is named only in its own folder under `agents/` and in files named after it, and only the `terminal` and `app` modules and their children name a specific terminal or app. Session startup uses those modules through their shared interfaces. It allows the one list of agents in `agents.rs`, the lines that declare a module, and `.claude-plugin`, the plugin format's folder. |
| By hand, before merging | Done-when 1 to 9 in T3 Code on two linked machines, with Claude, Codex and Antigravity on Gemini, and done-when 1 for Claude in VS Code |

---

## 10. Running it

1. Close every TJ session once, because an older `tj` and the new store [can't run together](https://github.com/tjentic/tjentic/issues/641).
2. Update as usual. TJ copies the old store beside the new one and starts empty: saved chats stay, and [section 1](#1-how-it-fits-together) lists what is made again.
   - TJ needs a new answer. Before your first chat in an app, run `tj trust` for every project, or `tj trust <folder>` for one folder.
3. In T3 Code, set each agent's program to the path `tj agents` prints. Do the same on each machine.

**To go back,** clear those settings, take back the yes for every project with `tj trust` and each one for a folder with `tj trust <folder>`, revert the pull request and put the store's copy back. An older `tj` can't read them.

---

## 11. Delivery

The moves don't wait for [#535](https://github.com/tjentic/tjentic/pull/535) and [#541](https://github.com/tjentic/tjentic/pull/541), which change some of the same files. Git carries their changes across a move: in a trial merge on 24 Dec 2026, moving the whole files added one conflict to each, beside the 12 and 43 they already have with `main`.

| Pull request, to `main` | Holds | Passes when |
| --- | --- | --- |
| 1. The layout | [Section 6](#6-file-layout)'s plain moves, with the visibility they need, and no change in behaviour | Every existing test passes with only its paths changed |
| 2. The features, in order | The shared path, trust and the store; Claude and Codex through apps; T3 Code's file; ACP | [Section 9](#9-tests) |

The `tjentic` plugin's `overview`, `clients` and `concepts` skills then change in their own publisher. #592 stays open for the Codex features still missing, such as [reviews](https://github.com/tjentic/tjentic/issues/337).

---

## 12. Rust checklist

| Subject | Answer |
| --- | --- |
| Crates | One package, with one more binary target, `tj-agent` |
| Modules | [Section 6](#6-file-layout). The library holds everything but `cli/`, `main.rs` and `bin/`. What moves out of `cli` and `hosts` becomes public to the binary, and nothing else does. |
| Wiring | `main` reads the settings, takes the list of agents from `agents.rs` and passes it to each command. That list is the only place an agent is chosen. |
| Names | Section 6's modules supply the context: `agent::Agent`, `relay::Relay`, `app::t3code::Access` |
| Values | `domain::agent::Agent`, a checked lowercase name, replaces the `Client` enum. `Model` replaces `Family`; each agent's part checks its own names. `NativeId` replaces the UUID in `Handle`: 1 to 200 characters, none of them control characters. Claude's and Codex's parts still require a UUID. |
| Entities, aggregates | None added. A launch stays the root of one conversation's record, so one program holds several launches. |
| State | A transfer keeps its states; a chat's first line is one more way to accept an offered one. A launch gains no state: it ends as 4.5 says. |
| Behaviour | What differs per agent is a method of its `Driver`; reading and changing messages are methods of each protocol's own message types |
| Wire types | Each protocol part and `app/t3code.rs` own theirs, and read only the fields TJ changes. The rest of a message is kept as it came. |
| Handles and files | `agent:id` splits at the first `:`, which an agent's name can't hold. Lock files are named by a hash of the handle. |
| Ports | `Driver` gains the agent's name, profile, caller and default lanes. Opening a chat is a port with two real adapters, `terminal` and `app::t3code`. |
| Storage | The baseline is rewritten. All seven `host` checks go: `sessions`, `launches`, `items`, `messages`, `recipient_launches`, `pr_waits` and `reports`. So does the 36-character check on `messages.native_id`. `copies.codex_home` becomes an agent's name and profile. `trusted_folders` is dropped. The answers go in a file of their own, which starts empty and is replaced whole at each answer, under a lock. A `loaded` row names the conversation as well as the process. |
| Errors | One enum per protocol for a start it refuses, one for trust, and one for a chat that couldn't be opened |
| Panics, events | None added |
| Dependencies | ACP's requests and answers use the official crate the [core design](../core.md) chose. TJ reads only the fields it changes, in the message as it came, and refuses a session request where it can't; T3 Code's tools use `rmcp`, which TJ has |
| Tests, toolchain | [Section 9](#9-tests); the toolchain is unchanged |

---

## 13. What was checked

**Tested on 24 Dec 2026** with fake models:

- **Claude Code 2.1.357:** plugins, tools, standards, resuming, tools switched off and the error result ([results](https://github.com/tjentic/tjentic/issues/545#issuecomment-8018813749)).
- **Claude Code 2.1.358 and trust,** started as an app does: a repository's hook ran whether or not its own record trusted the folder. So did a title request, `-p` with `--no-session-persistence`. Servers in a parent folder's `.mcp.json` ran too. With `--setting-sources user` the repository's hook, tool server, skills and agents were all left out.
- **Claude Code 2.1.332 and 2.1.358 and their own trust question,** in a terminal: each asked in a new folder, kept the yes under the path 4.2 gives, and didn't ask once that value was set. For a worktree of a Git folder with any other name, such as `hidden`, 2.1.358 kept it under `worktrees:<path>` and 2.1.332 under the path. An answer for a folder also covered the plain folders in it, beside a bare `.git` too. With the file a link, each took the lock beside the link. Each took the lock folder to save. With the lock held by another program, each still made some saves without it.
- **Codex 0.172.0, sent what T3 Code sends,** both of its tool servers included: two conversations in one process each got only their own plugin and standards, kept T3 Code's text, lost the four tools, and took newer standards after a resume and a fork. Without TJ's change all four were there.
- **OpenCode 1.19.6, as an ACP agent TJ has no code for:** a new conversation got the standards and TJ's tools, and its call to create a work item reached a stand-in for TJ. It ran a folder's own `opencode.json` server without asking.
- **Started in an empty folder,** OpenCode and `codex app-server` ran none of a project's servers until a chat named the project, and that chat then opened there. `codex exec` started in one with `--skip-git-repo-check`.
- **Git 2.56.1:** five commands run in a folder whose `.git` file borrowed a 3-day-old worktree record left the record as it was. Only `git worktree repair`, run there by hand, rewrote it.

**Not tested:**

- T3 Code or VS Code themselves, Antigravity or a Gemini model, and Windows.
- `t3_thread_launch`, `t3_thread_send`, `t3 thread send`, and taking an item from a chat's first line.
- For ACP: resuming, skills through a TJ tool, the reminder line, the token, finding the parent program and keeping T3 Code's tools from the agent.
- Restarting Claude under an app when a pin moves and joined permission lists.

There are no open questions. TJ's code was read at `d1873d8`, and T3 Code at [`ca6bfa9`](https://github.com/pingdotgg/t3code/tree/ca6bfa9b2c9c3fd86ffe4cbfe5361d964d48a445), on 24 Dec 2026.
