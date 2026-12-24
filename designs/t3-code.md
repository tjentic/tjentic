# Use TJ inside T3 Code

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Owner | Tommy |
| Items | [#545](https://github.com/tjentic/tjentic/issues/545), and the live view across machines that [#642](https://github.com/tjentic/tjentic/issues/642) asks for |
| Level | Brief: a new feature with several approaches. It adds a program, changes no stored data and reverts cleanly. |
| Scope | Claude conversations. Codex needs a page of its own ([why](#risks-and-limits)). |

### In 30 seconds

- [T3 Code](https://github.com/pingdotgg/t3code) is the screen: one app that shows the conversations of every machine you link, live.
- TJ installs a second program, `tj-claude`. You name it once per machine as T3 Code's Claude program.
- Each Claude conversation T3 Code opens then has the project's pinned plugins, TJ's tools and the always-on standards, as `tj claude` gives in a terminal.
- `tj claude` and `tj codex` stay as they are.

## Requirements

**Problem.** Work on one machine can't be seen from another until it is pushed: #620 showed nothing for 5 hours 24 minutes. T3 Code already shows it live, but the Claude it starts has none of TJ's plugins, tools or standards, and `tj claude` refuses the arguments T3 Code passes.

**For** a developer who uses TJ on more than one machine.

**Goals**

- A Claude conversation opened in T3 Code follows the same standards as one opened with `tj claude`.
- From any linked machine you see what the others are working on, unpushed work included, with no report or extra repository.
- No agent in T3 Code picks the model for work it delegates through T3 Code.

**Non-goals:** changing T3 Code, showing conversations started in a terminal, stopping two machines from taking one item, and replacing or cancelling [TJ's own view](core.md#42-how-claudes-conversation-is-shown), which is decided after using this.

**Constraints:** Linux, macOS and Windows; Claude Code runs unmodified; TJ uses only the client's own interface.

**Done when**

1. In T3 Code, a new and a resumed conversation each list the project's plugins at their pins, TJ's tools and the always-on standards, and keep T3 Code's own instructions.
2. Two projects with different plugins, open at once, each get their own.
3. T3 Code's sign-in check, version check and thread titles work as with `claude`.
4. The agent isn't offered T3 Code's `delegate_task` or `create_threads`.
5. A plugin that can't be had at its pin stops the conversation, and T3 Code or TJ's report list says which.
6. A second linked machine shows the conversation while it runs.

## Approach

T3 Code runs one program with Claude's arguments, and talks to it over standard input and output. `tj-claude` is that program:

1. **It decides whether this is a conversation:** the arguments ask for `stream-json` input and carry `--session-id` or `--resume`. Anything else, such as `--version` or a thread title, runs `claude` with the same arguments, untouched.
2. **It prepares a conversation as `tj claude` does:** the same update check, plugin pins, launch record and cleanup, in the folder T3 Code chose. The conversation's ID is the one in the arguments.
3. **It adds TJ's arguments to T3 Code's:** the plugin folders, TJ's tools, the subagents' standards, and `--disallowedTools` for T3 Code's two delegation tools. It joins both `--settings` values into one, where T3 Code's value wins except for which plugins are on.
4. **It adds the standards to the first message.** T3 Code's `initialize` message replaces instructions given as arguments, so TJ appends its own to that message's `appendSystemPrompt`. Every other byte passes unchanged both ways.
5. **It ends when either side does,** and passes on Claude's exit code. TJ's messages go to standard error, never to standard output.

| Choice | Chosen | Instead of |
| --- | --- | --- |
| How T3 Code reaches TJ | A second program in the `tj` package. `cargo install` places and updates it with `tj`, and it is a real program on Windows. | `tj claude` taking any argument: T3 Code's setting holds a program, not a command with a word after it. A script: the Agent SDK can't start one on Windows. |
| How plugins reach Claude | Worked out at each start, from the folder | T3 Code's launch arguments: one fixed value for every project, wrong once a pin moves. Installed plugins: not held at a project's pins. |
| How standards reach Claude | Added to `initialize`, the interface the [Claude driver](core.md#33-claude-driver) already uses | `--append-system-prompt-file`: T3 Code's message replaces it (tested) |
| T3 Code's delegation | Its two tools are off, so work is delegated as in `tj claude` today | Leaving them on: the agent picks the model, which the [principles](../AGENTS.md#principles) refuse. Giving them a lane: later, with TJ's own delegation. |

**Rust checklist.** Structure: one new binary target and one adapter module that reads the client's arguments and first message; the launch code in `cli` is shared, not copied. Domain types: unchanged. Errors: one enum for an `initialize` message TJ can't read, which stops the conversation. Dependencies, storage and toolchain: unchanged.

## Tests

- **Native, with the pinned Claude and a fake API:** done-when 1 (new and resumed), 2, 3 and 4, each read from the request Claude sends; and that a subagent's request carries the standards.
- **Integration, with a stand-in client:** arguments that aren't a conversation pass unchanged; both `--settings` are joined; every message after `initialize` passes byte for byte; the client's processes end when T3 Code stops `tj-claude` or it is killed.
- **By hand, in T3 Code with an empty profile, before merging:** done-when 1 to 6, on two linked machines.

## Risks and limits

| Risk or limit | Answer |
| --- | --- |
| T3 Code hides most start failures: it keeps the program's error text out of the conversation | TJ also records the failure as a report. The build first checks what T3 Code shows. |
| An update before a start took 30 to 158 seconds when TJ was measured, with nothing on screen | T3 Code waits 5 minutes for Claude to start. The [self-update rule](self-update.md#21-commands-that-check-first) stays. |
| T3 Code can rename its tools or change how it starts Claude | A tool TJ doesn't know would be offered. The native test pins today's names, and the docs name the T3 Code version tested. |
| T3 Code's skill menu comes from a check that isn't a conversation, so it may not list the project's plugins | The agent still has them. Accepted for now. |
| Codex | T3 Code runs one Codex process for every project, so plugins must be set per conversation inside that connection. That belongs with the [Codex relay](core.md#41-relay-codexs-terminal). |

**Tested on 24 Dec 2026**, with Claude Code 2.1.357, the Agent SDK 0.3.357 and a fake API: plugins, tools, standards, resuming and switching off the two tools ([results](https://github.com/tjentic/tjentic/issues/545#issuecomment-8018813749)). **Not tested:** the T3 Code app itself, joined settings, standards in subagents, and review notices. T3 Code was read at [`ca6bfa9`](https://github.com/pingdotgg/t3code/tree/ca6bfa9b2c9c3fd86ffe4cbfe5361d964d48a445).
