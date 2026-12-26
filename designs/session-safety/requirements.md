# Requirements: an agent leaves other sessions running

| Fact | Value |
| --- | --- |
| Status | Built in [#711](https://github.com/tjentic/tjentic/pull/711), 25 Dec 2026, as accepted by Tommy on 24 Dec 2026 with the [three gaps](#6-what-still-gets-through) |
| Level | Full: it changes what an agent may do (B5) |
| Item | [#643](https://github.com/tjentic/tjentic/issues/643) |
| Design | [design.md](design.md) |

### In 30 seconds

- An agent can't close another session's tab with the terminal's own command, because TJ no longer gives it the way to.
- An agent that asks another session's `tj` to end is refused, and is told which session it is.
- You can still close any tab, and root commands with `pkexec` keep working.
- An agent that forces an end, or ends a client directly, isn't stopped. Stopping that would break `pkexec`.

---

## 1. The problem

On 23 Dec 2026 an agent closed seven other TJ sessions' tabs with `kitten @ close-tab` and sent `SIGTERM` to their `tj` processes, to free TJ's store. Several still had work left, and Tommy was in the middle of a conversation in one.

Two things let it:
- **The tab.** Kitty puts the address that takes its commands, `KITTY_LISTEN_ON`, in every tab, and TJ passes it on to the client and so to the agent's shell. tmux does the same with `TMUX`.
- **The process.** `tj` ends its session at any `SIGTERM`, whoever sent it.

A skill rule asks agents not to, until TJ stops it.

**Who it's for:** anyone with more than one session open.

---

## 2. Goals

1. **The terminal takes no commands from an agent.** What an agent runs isn't given the address of Kitty or tmux. `tj handoff` still opens a tab, and TJ still names tabs.
2. **A session's `tj` refuses another session's agent.** It keeps running when the request to end comes from what another session runs.
3. **The refusal names the session.** The agent that asked is told which session it tried to end and that TJ refused.
4. **You stay in charge.** Closing a tab, logging out, shutting down and your own `kill` from a plain terminal work as today.

---

## 3. Non-goals

- Stopping an agent that sets out to get round this.
- Stopping an agent from ending its own session, or a `tj` it started itself, as a test does.

---

## 4. Constraints

- No client hooks, no wrapping of commands, no `TJ_*` variables.
- `pkexec` and `sudo` keep working in agent sessions.

---

## 5. Done when

1. In a TJ session's shell, `KITTY_LISTEN_ON` and `TMUX` aren't set, and `kitten @ close-tab` fails. `tj handoff` from that shell still opens a tab beside the sender's.
2. `kill` from one session's shell, sent to another session's `tj`, leaves that session running, and the first session gets a message naming it.
3. The same `kill` from a terminal outside TJ ends the session, and so does closing its tab.
4. A session's agent can still end a `tj` it started itself.
5. Tests cover 1 to 4 on Linux.

---

## 6. What still gets through

| An agent that | Why TJ doesn't stop it |
| --- | --- |
| Uses `kill -9`, or ends another session's Claude or Codex directly | Only Linux itself can refuse that, and the setting that has it do so (`no_new_privs`) stops `pkexec` and `sudo`: `pkexec` then answers "must be setuid root" |
| Finds Kitty's or tmux's address and gives it by hand | The address is a file in `/tmp` that all your programs can open |
| Ends a process on Windows | Windows doesn't ask a process before ending it |

The [item](https://github.com/tjentic/tjentic/issues/643) asks that an agent "cannot" end another session. Tommy accepted these three gaps with this page, and the [plan](../../plans/migration/PLAN.md) records them once this is built. The skill rule keeps the part TJ doesn't refuse.
