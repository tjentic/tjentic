# An agent leaves other sessions running

| Fact | Value |
| --- | --- |
| Status | Built in [#711](https://github.com/tjentic/tjentic/pull/711), 25 Dec 2026, as accepted by Tommy the same day |
| Level | Full, as the [requirements](requirements.md) say |
| Requirements | [requirements.md](requirements.md), accepted 24 Dec 2026 |
| Item | [#643](https://github.com/tjentic/tjentic/issues/643) |

### In 30 seconds

- **Closing a tab:** TJ starts Claude and Codex without the address of Kitty or tmux, so an agent's close command finds no terminal. TJ keeps the address, to open and name tabs.
- **Ending a session:** Linux tells a program which process asked it to end. Every command an agent runs carries its session's ID, so `tj` sees who asked, and refuses another session's agent.
- **You** close tabs, log out and use `kill` as today, but for the few cases in D3 and D4.

---

## 1. How a request to end is decided

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["Something asks a tj to end"])
    system{"Is it Linux itself, as<br>when its tab closes?"}
    ends("It ends, as today")
    seen{"Can TJ still see which program<br>asked, or what started it?"}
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
text = "Is it Linux itself, as when its tab closes?"
answers = { yes = "ends", no = "seen" }

[questions.seen]
text = "Can TJ still see which program asked, or what started it?"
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
| **D2.** Each session's agent gets a tmux server of its own. Without that, `tmux kill-window` finds yours by itself and closes a window there | To attach to what an agent started in tmux, you use the command in [§3.1](#31-the-terminals-address) |
| **D3.** `tj` refuses an agent's request to end unless that `tj` belongs to the agent's session | Your own `kill` is refused too where it looks like an agent's: typed as `!kill` in Claude, or in a terminal or editor that an agent opened. Close the tab instead |
| **D4.** When the program that asked can't be seen any more, `tj` keeps running | On a busy computer, about 1 in 70 of your `pkill` or `/usr/bin/kill` does nothing, and you send it again. So does one from a script that has already ended |
| **D5.** This covers a session's `tj`, the `tj watch`, `tj mcp`, `tj review` and `tj update` in it, and the background runtime that all sessions share | Nothing |
| **D6.** The agent that asked gets a TJ message naming the session | The agent may mention it |
| **D7.** Two more things get through: an agent that has systemd end a session, as with `systemctl --user stop`, which looks the same as you logging out; and rare signals such as `SIGUSR1`. macOS stays as today, like Windows | More gaps, beside the [three you accepted](requirements.md#6-what-still-gets-through) |

---

## 2. Worked example

Session A works on `#706`. Session B, in another tab, works on `#620`.

1. **A's agent runs `kitten @ close-tab --match title:#620`.**
   - `KITTY_LISTEN_ON` isn't set, so `kitten` finds no Kitty and fails. B's tab stays.
2. **It runs `pkill tj`.**
   - Each `tj` gets `SIGTERM` with the ID of the `pkill` process. That process, or the shell that started it, carries A's session ID.
   - B's `tj` belongs to B, so it keeps running, and so does the runtime. A's own `tj` ends, and A with it.
3. **It runs `kill` with the ID of B's `tj`.**
   - B keeps running. A gets this message:

   > TJ kept session claude:019a… ("#620 Fix tj review") running. A command of this session asked it to end, and only its own agent or the user may. If it has to end, ask the user.

4. **You close B's tab.**
   - Linux itself tells B's `tj`, which ends B as today.

---

## 3. The plan

**Inside the change:** how TJ starts a client, how `tj handoff` finds the terminal, and how a running `tj` takes a request to end. **Outside it:** the clients, the terminals, and the store's tables, which don't change.

### 3.1 The terminal's address

- **What goes:** TJ removes `KITTY_LISTEN_ON`, `KITTY_PUBLIC_KEY`, `TMUX` and `TMUX_PANE` from each client it starts. `KITTY_PID` and `KITTY_WINDOW_ID` stay, since they give no way in and clients read them to know the terminal.
- **Kitty's other way in:** with `allow_remote_control yes`, `kitten` can also ask through the terminal a command runs on. Claude gives its commands none, so it fails there too. The recommended `socket-only` closes it for every client.
- **tmux's other way in:** without `TMUX`, tmux looks in `/tmp/tmux-<user ID>`. So TJ sets tmux's own `TMUX_TMPDIR` to a folder for the conversation in the system's folder for your running programs, `$XDG_RUNTIME_DIR`, or else in TJ's state folder, under a short name, since tmux refuses a path over 107 characters. TJ makes the folder first, since tmux goes back to `/tmp` when it's missing.
- **One for each session,** because tmux gives every window the variables its server started with. In a shared server, B's windows would carry A's session ID, and B's `kill` would count as A's.
- **To attach,** ask the agent for its `TMUX_TMPDIR`, then run `TMUX_TMPDIR=<that folder> tmux attach`. A server an agent leaves running outlives the session, and its folder is found again when you recover the session. A new Codex thread has no ID yet, so its folder is named for the launch, and recovering it starts another. When none runs, TJ removes the folder as the session ends.
- **`tj handoff`** finds the terminal with the variables the sender's `tj` started with, which it already opens the tab with. The `tmux` it asks runs with them too, and the store, which names that `tj`, is opened first. Outside a TJ session it reads its own variables, as today.
- **Tab names** need no change: the session's `tj` asks the terminal itself.
- **A finished session can still close its own tab** ([#150](https://github.com/tjentic/tjentic/issues/150)). Its `tj` keeps the terminal's address and ends by itself, so nothing here refuses it.

### 3.2 Who asked

| The sender | What TJ decides |
| --- | --- |
| Linux itself: a closed tab, Ctrl+C, or any signal that names no sender | It ends |
| A `tj`, known by its program's name, such as the runtime ending what a dead session left | It ends: that is TJ's own work |
| Any other program | TJ reads its variables, then those of each program above it, and stops at the first of these: |
| – one with a session ID: `CLAUDE_CODE_SESSION_ID`, `CLAUDECODE` or `CODEX_THREAD_ID` | That session's agent asked |
| – a `tj` that runs a client | That client's agent asked, though its shell had exited |
| – neither, and the sender still runs or the program that started it does | No agent asked, so it ends |
| – neither, and the sender has exited with only systemd above it | As for one Linux no longer knows |
| A program Linux no longer knows | `SIGTERM`, `SIGINT` and `SIGQUIT` are refused, and `SIGHUP` is obeyed |

- **A program whose variables can't be read,** or read as empty, is passed over and the one above it is read. So an agent's `pkexec kill` is still the agent's, and systemd, which still runs, ends each `tj` at logout. While one ends, or for a moment as it starts another program in its place, Linux hides some or all of its variables. TJ checks that it read all of them from one program, and otherwise reads again for up to half a second; one that still shows none counts as exited.
- **Exited senders are common.** `/usr/bin/kill` had exited before TJ could read its variables in 270 of 500 tries, and its parent was known in all of them.
- **A command left in the background** still carries the ID, though the programs above it have gone. When it has exited too, Linux gives it to another program, such as systemd, and nothing says whose it was, so `tj` refuses and nobody is told. TJ knows such a parent by its terminal session, which a program shares with what started it.
- **The same session.** A `tj` belongs to the agent's session when it carries the same ID, when it runs under that session's client, or when the agent runs directly under it. An agent inside that agent's own commands, such as a reviewer that `tj review` started, isn't directly under it, since the search stops at `tj review`. So an agent can end its own session and the `tj` its test started, also in its own tmux. When only the client's `tj` is left to say who asked, or `/clear` has given the agent's commands another ID, TJ looks up that `tj`'s session in the store before it refuses; a store it can't read refuses.

### 3.3 What the agent is told

- The refusing `tj` stores a TJ message for the asking session, which `tj watch` or the client's queue delivers as it does any other.
- `pkill tj` reaches several `tj` of one session at once, so the message's ID is made from the asker, the session it tried to end and the minute. The store keeps one of each, and adds none while the same text still waits to be given.
- The message goes to the conversation the asker's `tj` started with, since `tj watch` still listens for that one after `/clear`.
- With no session ID to tell, or a store that can't be written, `tj` still refuses, and nobody is told.

### 3.4 Each `tj` it covers

- **A session's `tj`, `tj review` and `tj update`** already end in order when asked, and now ask first who it is.
- **`tj watch` and `tj mcp`** take no such signals today. They now take them to decide, and an accepted one ends them at once, as Linux does today. Once their client has gone, they also end for a sender that can't be seen, since nobody else would end them.
- **The background runtime** ends in order today too. It is covered because an open session connects to it once, as it starts: after another runtime takes over, nothing polls that session's waits for it. It belongs to an agent's session only while the command of that agent that started it still runs, so tests can end theirs, and never through a `tj` that runs as long as its session. A leftover one with no session ends by itself, as today.
- **For the runtime,** the message says it is what every session uses.

---

## 4. Options

All are decided.

| Question | Chosen | Instead of |
| --- | --- | --- |
| How to see the sender | `signal-hook` 0.4 with `extended-siginfo`: TJ forbids `unsafe`, and this gives the sender and its cause | `ctrlc`, which doesn't; `nix`'s `signalfd`, which needs the signals blocked in every thread |
| How to know an agent's command | The ID its client sets | Looking up each parent in the store, which misses a command left in the background and fails while the store is locked |
| A sender Linux no longer knows | Refuse | Obey, which would lose a session with work in it. A refused `kill` costs only a second one |
| Agents' tmux | A server for each session | One for all, whose windows carry the wrong session's ID; none set, where tmux finds yours |
| Stopping `kill -9` | Not done, as the [requirements](requirements.md#6-what-still-gets-through) say | `no_new_privs`, Landlock or a namespace, which each break `pkexec` |

---

## 5. What could go wrong

| Risk | What happens |
| --- | --- |
| Logout or shutdown | systemd asks, and still runs. TJ can't read its variables and finds no ID above it, so it ends at once |
| An agent retries in a loop | Each is refused, with one message a minute, and none while the last one still waits |
| Two requests arrive together | Linux may merge them into one. If the agent's is the one kept, send yours again |
| An agent deletes TJ's tmux folder | Its own server can't be reached, and tmux would find yours, so the session's `tj` makes the folder again within a quarter of a second |
| A session started by an older `tj` | It keeps the old behaviour until it's reopened |
| macOS and Windows | Requests to end are taken as today, through `ctrlc`. macOS doesn't say whether the system asked, and TJ's CI doesn't run there. The [plan](../../plans/migration/PLAN.md) records both gaps |

---

## 6. Tests

Integration tests on Linux run the real `tj` with stand-in clients, under scratch folders. Senders start from a tmux of the test's own with no session ID, so an agent that runs the tests gets the same result as CI. The numbers are the [requirements'](requirements.md#5-done-when) "Done when".

| Case | Done when |
| --- | --- |
| A client's variables hold no terminal address, and its `tmux kill-window` leaves the server around it alone | 1 |
| `tj handoff` from that client opens a window beside the sender's in a real tmux. Finding Kitty from the sender's variables is a unit test | 1 |
| `kitten @ close-tab` fails in a session: tried by hand in Kitty, which CI doesn't have | 1 |
| Another session's `kill` leaves a session's `tj` running, with one message naming it. The same for its `tj watch`, `tj mcp`, `tj review` and `tj update`, and for the runtime | 2 |
| The same from `/usr/bin/kill`, from a shell that exits at once, from a command left in the background, and with `kill -HUP` | 2 |
| A `kill` with no session ID ends the session, and so does closing its window | 3 |
| A session's `tj` still has the terminal's address, and can close its own window with it | 1, 3 |
| A running sender whose variables can't be read, with no ID above it, ends it (unit) | 3 |
| An exited sender with empty variables under a session's client, or with only a program that took it in above it, is refused (unit) | 2 |
| A sender Linux no longer knows: `SIGTERM` refused, `SIGHUP` obeyed (unit) | 2, 3 |
| Two sessions' agents each end a `tj` they started in their own tmux, and neither the other's | 2, 4 |

---

## 7. Running it and delivery

There is nothing to set up and no data to move. It takes effect in each session as it's next opened, and reverting the pull request undoes it. After the merge, the skill rule keeps only what TJ doesn't refuse.

One pull request, [#711](https://github.com/tjentic/tjentic/pull/711), in this order:
1. The terminal's address, with `tj handoff` finding it from the sender's `tj`.
2. Who asked, and the refusal.
3. The message.
4. The docs for [sessions](../../docs/sessions/README.md), [workflows](../../docs/workflows/README.md) and [architecture](../../docs/architecture/README.md), and the gaps in the [plan](../../plans/migration/PLAN.md).

---

## 8. Rust checklist

- **Structure:** one crate and one new module, `processes::asker`, which finds who asked and decides. `processes::signals` keeps `Endings`, which asks it. The address variables are a constant in `terminal`, beside the code that reads them. Everything new is `pub(crate)` unless the `tj` binary uses it.
- **Wiring:** `Endings::take` is given what to do on a refusal, so `processes` doesn't know the store. Each command passes the part that stores the message. `tj review` and `tj update` use `Endings` instead of calling `ctrlc` themselves.
- **Domain types:** `Caller` already turns the variables into a session's `Handle`. New are `Asker`, an enum of the rows in [§3.2](#32-who-asked), and its method that gives the answer: end, or keep running with the session to tell. No entity, aggregate, state or event changes.
- **Ports, wire and row types:** none new.
- **Storage:** one new public operation on `Store` that stores a message once, over today's internal `tell_once`. No schema change.
- **Errors:** `EndingsError` wraps `signal-hook`'s error on Linux and `ctrlc`'s elsewhere. A program that can't be read is one of the `Asker` cases, not an error. No new panics.
- **Dependencies:** `signal-hook` 0.4.6, for Linux only, the common crate for this, which `signal-hook-registry` and tokio's signals come from. Its base, `signal-hook-registry` 1.4.9, is already in TJ's lock file. `ctrlc` stays for macOS and Windows.
- **Toolchain:** unchanged. `extended-siginfo` compiles a small C file, as TJ's bundled SQLite already needs.

---

## 9. Open questions

None.

*Tried on this computer on 24 Dec 2026, with Kitty 0.51.1 and tmux 3.8: which programs carry the ID, how often a sender has exited or gone (a C program, 300 to 500 signals each, idle and loaded), and tmux with and without `TMUX` and `TMUX_TMPDIR`. The code was read at `cc7a98e0`. Not verified: what Claude and Codex change when `TMUX` is missing, whether Codex gives its commands a terminal, and these rates for the Rust build.*
