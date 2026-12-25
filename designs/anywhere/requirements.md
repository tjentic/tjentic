# TJ works with any agent, anywhere it runs: requirements

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 24 Dec 2026, in [#676](https://github.com/tjentic/tjentic/pull/676) |
| Owner | Tommy |
| Items | [#545](https://github.com/tjentic/tjentic/issues/545), [#642](https://github.com/tjentic/tjentic/issues/642), [#606](https://github.com/tjentic/tjentic/issues/606) and the file layout of [#592](https://github.com/tjentic/tjentic/issues/592) |
| Level | Full: it changes the store, uses an app's access to open chats, and decides what an untrusted repository may load |
| Serves | The vision's principle that [TJ works anywhere an agent can be started](../../VISION.md#3-principles) |
| Design | [How it works](design.md) |

### In 30 seconds

- You start an agent where you like, and it gets the same standards, plugins, tools and lanes.
- Every TJ command is one command. What differs between agents or apps stays inside TJ.
- TJ and an app such as T3 Code stay separate programs, and neither repeats the other's work.

## 1. The problem

TJ's sessions work only on a terminal and only in Claude Code and Codex. An app or editor that starts an agent itself gets nothing from TJ, and nothing says so. T3 Code runs many agents and already shows unpushed work on other machines, where #620 showed nothing for 5 hours 24 minutes.

**For** anyone who uses TJ, with whatever agent and wherever they run it.

## 2. Goals

- A conversation gets the same standards, tools and lanes in any agent and wherever it is opened.
- A terminal or app TJ has never heard of works without a change to TJ, apart from opening new chats inside that app.
- From any linked machine you see what the others are working on, with no report or extra repository.

**Non-goals:** changing any app or agent; TJ's own chat screens and dashboard; `tj message`; moving a terminal conversation to another machine; a plugin's hooks, and lanes without your own `[lanes]` settings, in an ACP agent; stopping two machines from taking one item.

**Constraints:** Linux, macOS and Windows. Agents run unmodified, and TJ uses only each agent's own interface.

## 3. Done when

1. In a terminal, in T3 Code and in a test app TJ has no code for, a new and a resumed conversation in Claude Code and Codex get the project's plugins at their pins, TJ's tools and the always-on standards, and keep the app's own instructions. In the two apps, so does one in an agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP), with the plugins' skills but not their hooks.
2. From a T3 Code conversation in each agent, TJ creates a work item, waits for a pull request and delivers its notice. A chat T3 Code has closed is woken for it where the `t3` command is installed, and otherwise gets it with its next message.
3. Two projects with different plugins, open at once in one app, each get their own.
4. An app's other uses of the agent, such as its sign-in check, version check and thread titles, work as before.
5. `tj handoff` is the same command everywhere. From T3 Code it opens a chat there, and that chat owns the item. From a terminal it opens as [#635](https://github.com/tjentic/tjentic/pull/635) does. Both use the lane's model and effort. An ACP agent whose program holds several chats uses a TJ tool that does the same.
6. In T3 Code no agent can use the tools that start another agent at once or change a model. Schedules, which you ask for yourself, stay.
7. When TJ can't start a conversation, the app shows why.
8. A second linked machine shows a T3 Code conversation while it runs.
9. A repository you haven't trusted gives a conversation none of its plugins or standards, in any agent or app. The conversation doesn't start, and says how to trust it.
10. No code outside an agent's own files names that agent, apart from the one list of agents.

There are no open questions.
