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
- TJ installs a second, very small program, `tj-claude`, which runs the `tj` beside it; `tj claude` stays as it is. You name it once per machine as T3 Code's Claude program.
- Each Claude conversation T3 Code opens then has the project's pinned plugins, TJ's tools and the always-on standards, as `tj claude` gives in a terminal.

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
5. When TJ can't start a conversation, such as for a plugin that can't be had at its pin or a refused update, the thread in T3 Code says why.
6. A second linked machine shows the conversation while it runs.

## Approach

T3 Code runs one program with Claude's arguments and talks to it over standard input and output. `tj-claude` hands those arguments to the `tj` beside it, so the update check, the background runtime, TJ's tools and notices all name `tj`, as today. Then `tj`:

1. **Decides whether this is a conversation:** `stream-json` input without `--no-session-persistence`. Anything else, such as `--version`, the sign-in check or a thread title, runs `claude` with the same arguments, untouched.
2. **Prepares it as `tj claude` does:** the same update check, plugin pins, launch record and cleanup, in the folder T3 Code chose. The conversation's ID comes from `--session-id` or `--resume`. A start with neither, or with `--continue` or `--fork-session`, is refused, so none runs without the standards. An ID to resume that neither TJ nor Claude has a record of starts as a new conversation with that ID, because T3 Code resumes a thread even when its first turn was refused.
3. **Adds TJ's arguments to T3 Code's:** the plugin folders, TJ's tools, the subagents' standards, `--system-prompt-snapshot off`, and `--disallowedTools` for T3 Code's two delegation tools.
   - Both `--settings` values become one, where T3 Code's wins except for which plugins are on.
   - T3 Code's permission mode, model and effort stand. TJ's own `permission_mode` setting isn't added.
4. **Adds the standards to the first message.** T3 Code's `initialize` message replaces instructions given as arguments, so TJ appends its own to that message's `appendSystemPrompt`, without how to run `tj handoff` but with what each lane is for. Every other byte passes unchanged both ways.
5. **Says why when it can't start.** TJ answers T3 Code's messages itself and ends the first turn with Claude's own error result, holding the reason and what to do. T3 Code shows that text as the turn's error, and sending again tries the start again.
6. **Ends when either side does,** and passes on Claude's exit code. TJ and the update's `cargo` and `rustup` write only to standard error.

A conversation resumed while its last process is still ending waits up to 10 seconds for it, as T3 Code itself does, then is refused.

| Choice | Chosen | Instead of |
| --- | --- | --- |
| How T3 Code reaches TJ | A second program in the `tj` package, which `cargo install` places beside `tj`. It is a real program on Windows. | `tj claude` taking any argument: T3 Code's setting holds a program, not a command with a word after it. A script: the Agent SDK can't start one on Windows. All of it in `tj-claude`: the update check and the runtime would then run `claude` in place of `tj`. |
| How plugins reach Claude | Worked out at each start, from the folder | T3 Code's launch arguments: one fixed value for every project, wrong once a pin moves. Installed plugins: not held at a project's pins. |
| How standards reach Claude | Added to `initialize`, the interface the [Claude driver](core.md#33-claude-driver) already uses | `--append-system-prompt-file`: T3 Code's message replaces it (tested) |
| How a refusal reaches you | Claude's own error result | Standard error, where T3 Code keeps it only in its log. A TJ report: you would have to know to look. |
| T3 Code's delegation | Its two tools are off; Claude's own subagents work as in `tj claude` today | Leaving them on: the agent picks the model, which the [principles](../AGENTS.md#principles) refuse. Giving them a lane: later, with TJ's own delegation. |

**Rust checklist.** One package, with a second binary target that only starts `tj`; a hidden option of `tj claude` carries the client's arguments. A new module, `claude::relay`, reads those arguments, changes `initialize` and writes the error result. The launch code stays in `cli::launch`, which takes how the client is seated: on the terminal or on pipes. Errors: one enum for a start TJ refuses, one for an `initialize` message it can't read. Domain types, storage, dependencies and toolchain: unchanged.

## Tests

- **Native, with the pinned Claude and a fake API:** done-when 1 to 4, each read from the request Claude sends. The resumed case changes the standards between its starts and sees the new ones. A subagent's request carries the standards.
- **Integration, with a stand-in client:**
  - Other arguments pass unchanged, an unrecognised start is refused, and messages after `initialize` pass byte for byte.
  - Both `--settings` are joined, `permission_mode` isn't added, and the lanes are named without `tj handoff`.
  - A refused update and a missing plugin each end the turn with their reason; once the cause is gone, sending again starts.
  - An update through `tj-claude` puts nothing on standard output. Stopping and resuming at once works, and nothing outlives `tj-claude`.
- **By hand, in T3 Code with an empty profile, before merging:** done-when 1 to 6, on two linked machines.

## Risks and limits

| Risk or limit | Answer |
| --- | --- |
| An agent in T3 Code can't open a new session for separate work: `create_threads` is off, and `tj handoff` needs a Kitty window | You open the thread yourself, and the agent isn't told of a command that would fail. |
| An update runs before a conversation, with nothing on screen. It took 1 minute 18 seconds on 24 Dec 2026; TJ allows up to ten for a first build. | T3 Code waits 5 minutes for Claude to start. After that the turn fails, and sending it again continues the build. The [update rule](rust-only/design.md#27-install-and-self-update) stays. |
| On Windows TJ can't replace itself while it runs, so once `main` moves each start is refused | Close every TJ session, T3 Code's conversations included, and run the command the thread shows. For a start from T3 Code, the refusal names those conversations too. |
| T3 Code can rename its tools or change how it starts Claude | A changed start is refused, with the reason in the thread. A renamed delegation tool would be offered, so the docs name the T3 Code version tested, and a newer one is checked against done-when 4. |
| T3 Code's skill menu comes from its sign-in check, which isn't a conversation, so it may not list the project's plugins | The agent still has them. Accepted for now. |
| Codex | T3 Code runs one Codex process for every project, so plugins must be set per conversation inside that connection. That belongs with the [Codex relay](core.md#41-relay-codexs-terminal). |

**Tested on 24 Dec 2026**, with Claude Code 2.1.357, the Agent SDK 0.3.357 and a fake API: plugins, tools, standards, resuming, switching off the two tools ([results](https://github.com/tjentic/tjentic/issues/545#issuecomment-8018813749)), and the error result reaching the Agent SDK. **Not tested:** the T3 Code app itself, joined settings, standards in subagents, and review notices. T3 Code was read at [`ca6bfa9`](https://github.com/pingdotgg/t3code/tree/ca6bfa9b2c9c3fd86ffe4cbfe5361d964d48a445).
