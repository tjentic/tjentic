# Work goes on at a usage limit

| Fact | Value |
| --- | --- |
| Status | Proposed 25 Dec 2026 |
| Level | Brief: new tabs move to another model, work can be marked to wait, and a running session moves too. Large, and section 4 leaves Tommy a choice. It reverts cleanly |
| Item | [#744](https://github.com/tjentic/tjentic/issues/744) |
| Already works | `tj review` on Claude: Fable since [#745](https://github.com/tjentic/tjentic/pull/745), every lane with [#753](https://github.com/tjentic/tjentic/pull/753) |
| Diagram | None: one check is added before a tab opens, and the steps in section 2 show it |

### In 30 seconds

- Before TJ opens a tab, it asks the client which models are at a limit. That takes about a second and uses no model.
- When the lane's model is at its limit, the tab opens on the next model, and says so.
- Work marked `--own-model` waits instead: TJ opens nothing, and says when the limit resets.
- A running session that reaches a limit restarts on the next model. This part waits for the restart in the lanes design ([#713](https://github.com/tjentic/tjentic/pull/713)).

---

## 1. Requirements

- **Problem.** On 22 Dec 2026 Fable reached its limit and all L1 work stopped. An agent then redefined L1 in the settings, which changed every session.
- **Rule.** Tommy, 22 Dec 2026: a limit never stops work, unless the work is marked as needing its lane's own model.
- **Not in this change.** Moving a conversation to the other client, and changing any lane setting.

Done when:

1. A tab for L1 opens on Opus while Fable is at its limit, and on Fable once it resets, with no setting changed.
2. The sender and the tab both read which model runs, and why.
3. The same handoff with `--own-model` opens no tab, and says when the limit resets.
4. The same three hold in Codex.
5. A running session that reaches a limit goes on, on the next model, with its history.

---

## 2. Worked example

Fable is at its limit until 30 Dec, 2am.

1. **An agent hands over a design on L1.** `tj handoff '#700' --lane L1 --reason '…'`
2. **TJ asks Claude for its limits.** The answer says Fable is 100% used.
3. **TJ opens the tab on Opus,** at L1's effort, and prints:

   ```text
   tj: opened on opus, because fable, L1's model, is at its limit until 30 Dec, 2am
   ```

4. **The next L1 handoff asks again,** so it uses Fable as soon as it has room.

---

## 3. How it works

| Part | Plan | Why |
| --- | --- | --- |
| Reading limits, Claude | The `get_usage` request of its stream-json mode. Tested on 25 Dec 2026 with 2.1.358: it named Fable at 100% and its reset time | It costs no model use, and no message text is matched |
| Reading limits, Codex | `account/rateLimits/read` of its app-server | The same reason. Only its shape was seen, because the sign-in here had expired |
| The order | Claude as in `tj review`: Fable, then Opus, then Sonnet; Opus and Sonnet for each other. Codex: Astra, then Sol, then Terra | One order everywhere |
| When TJ can't tell | The tab opens on the lane's own model, as today | A failed check must not stop work |
| `--retry` | Asks again, and keeps `--own-model` | The limit may have changed |
| A running session | The lanes design's restart, on the next model, when the client reports a limit | One way to restart a session |

---

## 4. Decisions

| Decision | Proposed | Instead of |
| --- | --- | --- |
| When every model of the client is at a limit | **Tommy chooses.** Proposed: TJ opens nothing, says when the first limit resets, and names the command that uses the other client | Opening the tab on the other client unasked. It may not be signed in, and it runs under other permissions |
| Who marks work `--own-model` | Whoever hands it over, a person or an agent, with the reason in `--reason` | A setting per lane, which would stop all of a lane's work |

---

## 5. Tests and risks

- **Tests.** Each "done when" line, with stand-in clients that report limits. A native case reads the limits from each pinned client, so a client that drops the request fails CI.
- **Neither query is documented for this use.** If one changes, the tab opens on the lane's own model, as today.
- **A limit reached between the check and the first turn** is the running session's case.
- **Rust checklist.** A new port reads a client's limits, with an adapter and an error type for each client. The model order stays on the model family. The rest is unchanged.

## 6. Delivery

1. Claude and Codex tabs, with `--own-model`: buildable once this page is accepted.
2. Running sessions: after the lanes design's restart is built. How each client reports a limit mid-session is tested first.

Not verified: `get_usage` on the pinned Claude 2.1.332, and a real limit in Codex. Code read at `main`, 25 Dec 2026.
