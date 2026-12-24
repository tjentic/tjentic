# TJ works anywhere a client runs

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Owner | Tommy |
| Items | [#545](https://github.com/tjentic/tjentic/issues/545), the live view across machines that [#642](https://github.com/tjentic/tjentic/issues/642) asks for, and the opener that [#505](https://github.com/tjentic/tjentic/issues/505) extends to more terminals |
| Level | Brief: a new feature with several approaches. It adds two programs, changes no stored data and reverts cleanly. |
| Scope | Claude Code and Codex, in any terminal, app or editor that lets you choose the program it starts |

### In 30 seconds

- TJ installs two small programs, `tj-claude` and `tj-codex`. Whatever starts `claude` or `codex` can start these instead: a terminal, a desktop app, an editor or a script.
- Every conversation then gets the repository's pinned plugins, TJ's tools and the always-on standards, decided by the same code wherever it runs.
- Nothing in that code knows which app it is in. Only opening a new tab or thread does, through one small part per terminal or app.
- [T3 Code](https://github.com/pingdotgg/t3code) is the first app tested. It also shows every linked machine's conversations live, which is what #642 asks for.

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
        programs["tj-claude and tj-codex"]:::inside
        core["What every session gets"]:::inside
        places["Openers, one per<br>terminal or app"]:::inside
    end
    repo[("The repository")]:::outside
    client["Claude Code or<br>Codex, unmodified"]:::outside

    you -->|"1 type and read"| app
    app -->|"2 starts it<br>as the client"| programs
    programs -->|"3 asks what this<br>folder gets"| core
    core -->|"4 reads its choices"| repo
    programs -->|"5 passes it on with<br>TJ's part added"| client
    core -->|"6 hands over<br>separate work"| places
    places -->|"7 opens a tab<br>or thread"| app

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | You talk to the agent in whichever terminal, app or editor you like. |
| 2 | It runs TJ's program where it would run claude or codex, and talks to it as it would to the client. |
| 3 | The program names the client, the folder and the conversation, never the app. |
| 4 | The repository chooses its plugins and settings. |
| 5 | TJ adds plugins, standards and tools. Every other message passes unchanged, both ways. |
| 6 | A handoff names the folder, title, model, effort and first message. |
| 7 | Only this part knows a terminal or app by name. |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ"
inside.programs = { name = "tj-claude and tj-codex" }
inside.core = { name = "What every session gets" }
inside.places = { name = "Openers, one per terminal or app" }
outside.you = { name = "You", kind = "person" }
outside.app = { name = "Any terminal, app or editor" }
outside.client = { name = "Claude Code or Codex, unmodified" }
outside.repo = { name = "The repository", kind = "store" }
moves = [
    { source = "you", target = "app", what = "type and read", detail = "You talk to the agent in whichever terminal, app or editor you like." },
    { source = "app", target = "programs", what = "starts it as the client", detail = "It runs TJ's program where it would run claude or codex, and talks to it as it would to the client." },
    { source = "programs", target = "core", what = "asks what this folder gets", detail = "The program names the client, the folder and the conversation, never the app." },
    { source = "core", target = "repo", what = "reads its choices", detail = "The repository chooses its plugins and settings." },
    { source = "programs", target = "client", what = "passes it on with TJ's part added", detail = "TJ adds plugins, standards and tools. Every other message passes unchanged, both ways." },
    { source = "core", target = "places", what = "hands over separate work", detail = "A handoff names the folder, title, model, effort and first message." },
    { source = "places", target = "app", what = "opens a tab or thread", detail = "Only this part knows a terminal or app by name." },
]
```

</details>

## 2. Requirements

**Problem.** TJ's sessions work only on a terminal, and its handoffs only in Kitty. An app or editor that starts `claude` or `codex` itself gets no plugins, tools or standards from TJ. One such app, T3 Code, already shows unpushed work on other machines, where #620 showed nothing for 5 hours 24 minutes.

**For** anyone who uses TJ, in whatever they run their agents in.

**Goals**

- A conversation follows the same standards wherever it is opened, in either client.
- A terminal or app TJ has never heard of works without a change to TJ, apart from opening new sessions there.
- From any linked machine you see what the others are working on, with no report or extra repository.

**Non-goals:** changing any app, showing terminal conversations in an app, stopping two machines from taking one item, and replacing or cancelling [TJ's own view](core.md#42-how-claudes-conversation-is-shown).

**Constraints:** Linux, macOS and Windows; both clients run unmodified; TJ uses only each client's own interface.

**Done when**

1. In a terminal, in T3 Code and in a test app TJ has no code for, a new and a resumed conversation in each client list the project's plugins at their pins, TJ's tools and the always-on standards, and keep the app's own instructions.
2. Two projects with different plugins, open at once in one app, each get their own.
3. An app's other uses of the client, such as its sign-in check, version check and thread titles, work as before.
4. `tj handoff` opens the new session where the sender is: a Kitty tab from Kitty, a thread from T3 Code, on the lane's model and effort. Anywhere else it keeps the handoff and prints the one command that opens it.
5. In T3 Code the agent isn't offered the tools that start another agent or change a model.
6. When TJ can't start a conversation, the app shows why.
7. A second linked machine shows a T3 Code conversation while it runs.

## 3. Approach

**One rule:** the code that decides what a session gets takes a client, a folder and a conversation. It is never told the terminal or app. `tj claude` and `tj codex` use it too, so there is one path, not a terminal path and an app path.

1. **Starting.** `tj-claude` and `tj-codex` take exactly the client's own arguments and run the `tj` beside them. A leading path to the real client, which VS Code's Claude extension adds, is accepted. On a terminal they open the client's own screen, as `tj claude` does.
2. **Deciding what is a conversation.** Anything else, such as `--version` or a sign-in check, runs the client untouched.
3. **Preparing it** as today: update check, plugin pins, launch record and cleanup.
4. **Adding TJ's part** through the client's own protocol:

| | Claude Code | Codex |
| --- | --- | --- |
| What an app runs | One process per conversation, speaking `stream-json` | One `codex app-server` for many conversations, speaking JSON-RPC |
| Where TJ adds its part | The arguments, and `appendSystemPrompt` in the first message | Each `thread/start`, `thread/resume` and `thread/fork`: `config` for plugins and tools, `developerInstructions` for standards |
| When standards changed since the last run | The new text replaces the old | The next message also carries the new text, as the [core design](core.md#32-codex-driver) decided |
| How a refusal is shown | Claude's own error result ends the turn | Codex's own error answers the request |

5. **Keeping the app's choices.** Its instructions, permission mode, model and effort stand. Where both set something, TJ decides only which plugins are on and which tools are off.
6. **Opening new sessions.** An opener takes a folder, title, model, effort and first message. This change moves Kitty behind it and adds T3 Code, whose `t3_thread_launch` tool takes all five. TJ calls that with the conversation's own T3 Code access, held in memory and never saved.
7. **Ending** when either side does, passing on the client's exit code. TJ writes only to standard error.

| Choice | Chosen | Instead of |
| --- | --- | --- |
| Where TJ sits | Between the app and the client, speaking the client's protocol | A plugin or setting for each app: every app needs its own, and an unknown one gets nothing. TJ's own app: a bigger project, still open. |
| How an app reaches TJ | Two programs named for the client | `tj claude` with any argument: these settings hold a program, not a command with a word after it. A script: some apps can't start one on Windows. |
| Codex's plugins | Set per conversation | Set when Codex starts: one process serves every project, and [Codex loaded nothing that way](core.md#32-codex-driver) |
| A folder Codex isn't trusted in | Refused, with the command that trusts it | Asking on the terminal: there may be none. Starting without the standards: nobody would know. |
| An update found when Codex's first conversation starts | TJ updates, starts Codex again and repeats the app's opening message | Checking when the process starts: every sign-in check would wait for a build |

**Rust checklist.** One package, two more binary targets that only start `tj`. `cli::launch` splits: preparing a session moves to a module both paths call, and what is left is the terminal's. New modules: `claude::relay` and `codex::relay`, one per protocol, and `openers`, whose port `Opener` has two real adapters, `kitty` (today's `terminal`) and `t3code`. Errors: one enum per relay for a start it refuses, one for a session an opener couldn't open. One launch record per conversation, so a Codex process may hold several. Dependencies, storage and toolchain: unchanged.

## 4. Tests

- **Native, with the pinned clients and a fake model:** done-when 1 to 3, read from the requests each client sends. The same cases run through a terminal, a stand-in for T3 Code and a plain test app, so a case that passes in only one place fails the build.
- **Integration:** other arguments and messages pass byte for byte; a refusal shows its reason and sending again starts; an update puts nothing on standard output; nothing outlives the program; each opener gets the five things a handoff names.
- **A check in the test suite:** only `openers` names a terminal or app.
- **By hand, before merging:** done-when 1 to 7 in T3 Code on two linked machines, and done-when 1 for Claude in VS Code.

## 5. Risks and limits

| Risk or limit | Answer |
| --- | --- |
| An app that gives no way to choose its program can't use TJ | Nothing TJ can do from outside. The docs list the apps tested. |
| OpenAI advises against changing the program in its [Codex editor extension](https://learn.chatgpt.com/docs/developer-settings) | Not promised or tested here. |
| An app TJ has no opener for may offer its own tools that start agents | They stay on, because TJ can't know them. Adding an opener for the app also lists its tools to switch off. |
| T3 Code's tools can change. Off today: `delegate_task`, `create_threads`, `t3_thread_launch`, `t3_thread_configure`. | The docs name the version tested, and a newer one is checked against done-when 5. `schedule_task` stays on: you ask for a schedule yourself. |
| An update takes minutes: 1 minute 18 seconds on 24 Dec 2026. T3 Code waits 5 minutes for Claude and 2 for a Codex conversation. | After that the turn fails, and sending it again continues the build. |
| On Windows TJ can't replace itself while it runs | The refusal says to close TJ's sessions, those in apps included, and gives the command. |
| Each client's own subagents pick a model, as in `tj claude` and `tj codex` today | Unchanged here; the [core design](core.md) replaces them. |

**Tested on 24 Dec 2026** with fake models. Claude Code 2.1.357: plugins, tools, standards, resuming, tools switched off and the error result ([results](https://github.com/tjentic/tjentic/issues/545#issuecomment-8018813749)). Codex 0.172.0, sent what T3 Code sends: two conversations in one process each got only their own plugin and standards, kept T3 Code's text, lost the four tools, and took newer standards after a resume and a fork.

**Not tested:** T3 Code or VS Code themselves, `t3_thread_launch`, repeating Codex's opening message after an update, and Windows. T3 Code was read at [`ca6bfa9`](https://github.com/pingdotgg/t3code/tree/ca6bfa9b2c9c3fd86ffe4cbfe5361d964d48a445).
