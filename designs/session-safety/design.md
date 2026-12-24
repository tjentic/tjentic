# An agent leaves other sessions running

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026 |
| Level | Full, as the [requirements](requirements.md) say |
| Requirements | [requirements.md](requirements.md), accepted 24 Dec 2026 |
| Item | [#643](https://github.com/tjentic/tjentic/issues/643) |

## 1. High-level design

- **Closing a tab.** TJ starts Claude and Codex without the address of Kitty or tmux, so a close command an agent runs finds no terminal to talk to. TJ keeps the address for itself, to open and name tabs.
- **Ending a `tj`.** Linux tells a program which process asked it to end. Every command an agent runs carries its session's ID, so `tj` reads who asked and decides:

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["Something asks a tj to end"])
    system{"Is it the system itself,<br>as when its tab closes?"}
    ends("It ends, as today")
    seen{"Can TJ still see<br>which program asked?"}
    agent{"Did an agent's command ask?"}
    hangup{"Is it a hang-up, as a<br>terminal sends when it quits?"}
    own{"Does this tj belong to<br>that agent's session?"}
    stays("It keeps running")
    told("It keeps running, and<br>tells that agent<br>whose session this is")

    start --> system
    system -->|"yes"| ends
    system -->|"no"| seen
    seen -->|"yes"| agent
    seen -->|"no"| hangup
    agent -->|"yes"| own
    agent -->|"no"| ends
    hangup -->|"yes"| ends
    hangup -->|"no"| stays
    own -->|"yes"| ends
    own -->|"no"| told
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "Something asks a tj to end", then = "system" }

[questions.system]
text = "Is it the system itself, as when its tab closes?"
answers = { yes = "ends", no = "seen" }

[questions.seen]
text = "Can TJ still see which program asked?"
answers = { yes = "agent", no = "hangup" }

[questions.hangup]
text = "Is it a hang-up, as a terminal sends when it quits?"
answers = { yes = "ends", no = "stays" }

[questions.agent]
text = "Did an agent's command ask?"
answers = { yes = "own", no = "ends" }

[questions.own]
text = "Does this tj belong to that agent's session?"
answers = { yes = "ends", no = "told" }

[outcomes.ends]
text = "It ends, as today"

[outcomes.stays]
text = "It keeps running"

[outcomes.told]
text = "It keeps running, and tells that agent whose session this is"
```

</details>

| Decision | What you notice |
| --- | --- |
| **D1.** Agents don't get Kitty's or tmux's address | Nothing in Kitty. In tmux, Claude and Codex can't tell from `TMUX` that they run in it |
| **D2.** An agent's own `tmux` commands use a tmux server apart from yours. Without this, `tmux kill-window` finds your server by itself and closes a window there | To attach to something an agent started in tmux, you use the command [§2.1](#21-the-terminals-address) gives |
| **D3.** `tj` refuses an agent's request to end unless the agent's session started that `tj` | Nothing. Closing a tab, logging out and your own `kill` end it as today |
| **D4.** When the program that asked is already gone, `tj` keeps running | About 1 time in 500, a `kill` you send with `pkill` or `/usr/bin/kill` does nothing and you send it again. 7 in 500 on a busy machine |
| **D5.** This covers every `tj` that keeps running: a session's, the shared background runtime, and `tj watch`, `tj mcp`, `tj review` and `tj update` | Nothing |
| **D6.** The agent that asked gets a TJ message naming the session | The agent may mention it to you |

---

## 2. The plan

**Inside the change:** how TJ starts a client, how `tj handoff` finds the terminal, and how a running `tj` takes a request to end. **Outside it:** the clients, the terminals, and the store's tables, which don't change.

### 2.1 The terminal's address

- **What goes.** TJ removes `KITTY_LISTEN_ON`, `KITTY_PUBLIC_KEY`, `TMUX` and `TMUX_PANE` from every client it starts. `KITTY_PID` and `KITTY_WINDOW_ID` stay: they give no way in, and clients read them to know the terminal.
- **tmux finds a server without `TMUX`.** It looks in `/tmp/tmux-<user>`. So TJ also sets tmux's own `TMUX_TMPDIR` to the folder `tmux` in TJ's state folder, which it makes first, since tmux goes back to `/tmp` when the folder is missing. All your TJ sessions share it, so a server an agent starts outlives its session as today. To attach: `TMUX_TMPDIR=~/.local/state/tjentic/tmux tmux attach`.
- **`tj handoff`** reads the terminal's variables from the sender's `tj`, which started with them, instead of from the agent's shell. It already opens the tab with that environment; now it finds the terminal with it too. Outside a TJ session it reads its own, as today.
- **Tab names** need no change: the session's `tj` asks the terminal itself.

### 2.2 Who asked

- **The sender.** The signal carries the sender's process ID, or says that it came from the system. A closing tab and Ctrl+C come from the system.
- **The agent.** TJ reads the environment of the sender, then of each process above it, and stops at the first with a client's marker: `CLAUDE_CODE_SESSION_ID`, `CLAUDECODE` or `CODEX_THREAD_ID`. That one names the session. With none, no agent asked. A command an agent left running in the background still carries the marker, though its parent has gone.
- **The same session.** A `tj` belongs to the agent's session when it carries the same ID, when it runs under that session's client, or when the agent runs under it. So an agent can end the `tj` its test started, in its own tmux too, and its own session.
- **A process that can't be read,** such as root's, is passed over and the one above it is read. `pkexec kill` from an agent is therefore still the agent's.
- **Gone before TJ looks.** `/usr/bin/kill` exits as soon as it has asked. TJ reads the sender first, before anything slower. If it has still gone, `SIGTERM` and `SIGINT` are refused and `SIGHUP` is obeyed.

### 2.3 What the agent is told

The refusing `tj` stores a TJ message for the asking session, which `tj watch` or the client's queue delivers as it does any other:

> TJ kept session claude:019a… ("#620 Fix tj review") running. A command of this session asked it to end, and only its own agent or the user may. If it has to end, ask the user.

- For the background runtime, the message says it is the runtime that every session uses.
- `pkill tj` reaches several `tj` of one session at once, so the message's ID is made from the asker, the session it tried to end and the minute. The store keeps one of each.
- With a marker but no session ID, or when the store can't be written, `tj` still refuses. It then reports that nobody was told, and the session goes on.

---

## 3. Decisions in the detail

All are decided.

| Question | Chosen | Instead of |
| --- | --- | --- |
| How to see the sender | `signal-hook` 0.4 with `extended-siginfo`: TJ forbids `unsafe`, and it gives the sender on Linux and macOS | `ctrlc`, which doesn't give it; `nix`'s `signalfd`, which is Linux only and needs the signals blocked in every thread |
| How to know an agent's process | The marker its client sets | Looking up each parent in the store, which misses a command left in the background and fails while the store is locked |
| An unreadable sender | Refuse | Obey, which would lose a session with work in it. A refused `kill` costs only a second one |
| Agents' tmux | One folder for all TJ sessions | A folder for each session, whose servers nobody could reach once it ends |
| Stopping `kill -9` | Not done, as the [requirements](requirements.md#6-what-still-gets-through) say | `no_new_privs`, which breaks `pkexec` and `sudo` |

---

## 4. What could go wrong

| Risk | What happens |
| --- | --- |
| You open an editor from an agent's command, then `kill` a session from its terminal | That terminal carries the agent's marker, so `tj` refuses. Close the tab, or use another terminal |
| An agent asks systemd to stop something, such as with `systemctl --user stop` | systemd is the sender, so `tj` ends. Refusing it would block logging out |
| Logout or shutdown | systemd asks and stays, so TJ sees it and ends at once |
| An agent retries in a loop | Each is refused, with one message a minute |
| Two requests arrive together | Linux may merge them into one. If the agent's is the one kept, send yours again |
| A session started by an older `tj` | It keeps the old behaviour until it's reopened |
| Windows | Unchanged: `ctrlc` stays there, and the [plan](../../plans/migration/PLAN.md) records the gap |

---

## 5. Tests

Integration tests on Linux run the real `tj` with stand-in clients, under scratch folders. "Done when" numbers are the [requirements'](requirements.md#5-done-when).

| Case | Done when |
| --- | --- |
| A client's environment has no terminal address, and its `tmux kill-window` leaves the server around it alone | 1 |
| `tj handoff` from that client opens a window beside the sender's in a real tmux; Kitty's detection from the sender's variables is a unit test | 1 |
| A marked shell's `kill`, sent to another session's `tj`, leaves it running and stores one message naming it. The same for the runtime and `tj watch` | 2 |
| The same from a command left in the background, and with `kill -HUP` | 2 |
| An unmarked shell's `kill` ends the session, and so does closing its window | 3 |
| A session's agent ends a `tj` it started, directly and in its own tmux | 4 |
| A sender that has gone: `SIGTERM` refused, `SIGHUP` obeyed (unit) | 2, 3 |

---

## 6. Delivery

One pull request, [#711](https://github.com/tjentic/tjentic/pull/711), in this order:
1. The terminal's address, with `tj handoff` reading it from the sender's `tj`.
2. Who asked, and the refusal.
3. The message.
4. The docs for [sessions](../../docs/sessions/README.md), [workflows](../../docs/workflows/README.md) and [architecture](../../docs/architecture/README.md), and the gaps in the [plan](../../plans/migration/PLAN.md).

There is nothing to set up and no data to move. It takes effect in each session as it's next opened, and reverting the pull request undoes it. After the merge, the skill rule keeps only what TJ doesn't refuse.

---

## 7. Rust checklist

- **Structure:** one crate. `processes::signals` keeps `Endings` and gains the decision; `processes` gains the walk up from any process, which `Ancestor::all` does today only for its own. The list of address variables sits in `terminal`, beside the code that reads them. `tj review` and `tj update` take their signals through `Endings` instead of calling `ctrlc` themselves.
- **Wiring:** `Endings::take` is given what to do on a refusal, so `processes` doesn't know the store. Each command passes the part that stores the message.
- **Domain types:** `Caller` already turns markers into a session's `Handle`. New is one enum for the answer: end, or keep running, with the asking session when it's known. No entity, aggregate, state or event changes.
- **Ports, wire and row types, storage:** none new. The message is stored through `tell_once`, which keeps the first of an ID.
- **Errors:** `EndingsError` wraps `signal-hook`'s error on Unix and `ctrlc`'s on Windows. A process that can't be read isn't an error. No new panics.
- **Dependencies:** `signal-hook` replaces `ctrlc` on Unix. Its base, `signal-hook-registry`, is already in TJ's lock file.
- **Toolchain:** unchanged. `extended-siginfo` compiles a small C file, as TJ's bundled SQLite already needs.

---

## 8. Open questions

None.

*Tried on this machine on 24 Dec 2026, with Kitty 0.51.1 and tmux 3.8: which processes carry the marker, how often a sender has gone (a C program, 500 signals each, idle and loaded), and tmux with and without `TMUX` and `TMUX_TMPDIR`. The code was read at `cc7a98e0`. Not verified: what Claude and Codex change when `TMUX` is missing, how macOS reports a sender, and the 1-in-500 figure for the Rust build.*
