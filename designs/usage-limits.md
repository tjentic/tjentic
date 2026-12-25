# Work goes on at a usage limit

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 25 Dec 2026, with the order he gave that day |
| Level | Brief: new tabs move to another model, work can be marked to wait, and a running session moves too. Large. It reverts cleanly |
| Item | [#744](https://github.com/tjentic/tjentic/issues/744) |
| Already works | `tj review` on Claude: Fable since [#745](https://github.com/tjentic/tjentic/pull/745), every lane with [#753](https://github.com/tjentic/tjentic/pull/753) |
| Diagram | None: one check is added before a tab opens, and the steps in section 2 show it |

### In 30 seconds

- Before TJ opens a tab, it asks the client which models are at a limit. That takes a few seconds and uses no model.
- When the lane's model is at its limit, the tab opens on the same lane of the other client, then on the next lane down of the first, and says so.
- Work marked `--own-model` waits instead: TJ opens nothing, and says when the limit resets.
- A running session that reaches a limit restarts on the next model. This part waits for the restart in the lanes design ([#713](https://github.com/tjentic/tjentic/pull/713)).

---

## 1. Requirements

- **Problem.** On 22 Dec 2026 Fable reached its limit and all L1 work stopped. An agent then redefined L1 in the settings, which changed every session.
- **Rule.** Tommy, 22 Dec 2026: a limit never stops work, unless the work is marked as needing its lane's own model.
- **Order.** Tommy, 25 Dec 2026: first "whatever agent were on", then "l1 of other", then "l2 of the claude".
- **Not in this change.** Moving a conversation that has started to the other client, and changing any lane setting.

Done when:

1. While Fable is at its limit, a tab for Claude's L1 opens on Codex's L1, or on Claude's L2 when Codex is at its limit or not signed in. It opens on Fable again once Fable has room. No setting changes.
2. The sender and the tab both read which model runs, and why.
3. The same handoff with `--own-model` opens no tab, and says when the limit resets.
4. The same three hold from Codex, with Claude as the other client.
5. A running session that reaches a limit goes on, on the next model, with its history.

---

## 2. Worked example

Fable is at its limit until 30 Dec, 2am, and Codex isn't signed in.

1. **An agent hands over a design on L1.** `tj handoff '#700' --lane L1 --reason '…'`
2. **TJ asks Claude for its limits.** The answer says Fable is 100% used.
3. **TJ asks Codex for L1's model there.** Codex refuses, because its sign-in expired, so TJ skips it.
4. **TJ opens the tab on Claude's L2, Opus,** and prints:

   ```text
   tj: opening on claude opus (L2), because claude fable is at its limit until 30 Dec, 02:00 and codex can't be used now
   ```

5. **The next L1 handoff asks again,** so it uses Fable as soon as it has room.

---

## 3. How it works

| Part | Plan | Why |
| --- | --- | --- |
| Reading limits, Claude | The `get_usage` request of its stream-json mode. Tested on 25 Dec 2026 with 2.1.332 and 2.1.358: both named Fable at 100% and its reset time | It costs no model use, and no message text is matched |
| Reading limits, Codex | `account/rateLimits/read` of its app-server | The same reason. Tested the same day with 0.172.0, on an account with room |
| The order | The lane on the sender's client, the same lane on the other client, the next lane down on the sender's, and so on. A model at a limit is skipped in every lane. Below L6, the lanes above are tried, nearest first | Tommy's order, 25 Dec 2026. `tj review` skips Codex, which can't review yet |
| Model and effort | Those the `[lanes]` settings give the lane it opens on | The settings stay the only place that says them |
| A client that would stop to ask | The other client is skipped where it would first ask about the folder or its permission mode, or refuse to start without a personal plugin | A tab nobody watches would wait at the question |
| A Codex model the account isn't offered | Skipped, like one at its limit. Claude doesn't say which it offers | It can't run either |
| Who may offer | Either client offers an item nobody owns, whichever had it last. The offer changes the item only once a recipient takes it | The tab may open on either client, so the item can't be tied to one |
| When TJ can't tell | On the sender's client, the tab opens on the lane's own model, as today. The other client is skipped | A failed check must not stop work, or open a client that can't run |
| `--retry` | Asks again, and keeps `--own-model` | The limit may have changed |
| Usage paid for past the plan | Counts as room, until its own spend limit is reached | The work can run |
| A session resumed with `--to` | Stays on its client | Only that client holds its conversation |
| A running session | The lanes design's restart, on the next model, when the client reports a limit | One way to restart a session |

---

## 4. Decisions

| Decision | Chosen | Instead of |
| --- | --- | --- |
| Which comes first, the other client or a lower lane | The other client, at the same lane (Tommy, 25 Dec 2026) | A lower lane first, which keeps the client but gives up capability |
| When every model of both clients is at a limit | TJ opens no tab, since no model could run in it, and says when the first limit resets | Opening a tab that can only fail |
| Who marks work `--own-model` | Whoever hands it over, a person or an agent, with the reason in `--reason` | A setting per lane, which would stop all of a lane's work |

---

## 5. Tests and risks

- **Tests.** Each "done when" line, with stand-in clients that report limits. A native case reads the limits from each pinned client, so a client that drops the request fails CI.
- **Neither query is documented for this use.** If one changes, the tab opens on the lane's own model, as today.
- **A limit reached between the check and the first turn** is the running session's case.
- **Rust checklist.** A new port reads a client's limits, with an adapter and an error type for each client. The order of lanes stays on the lane. The rest is unchanged.

## 6. Delivery

1. Claude and Codex tabs, with `--own-model`: first.
2. Running sessions: after the lanes design's restart is built. How each client reports a limit mid-session is tested first.

Not verified: a real limit in Codex. Code read at `main`, 25 Dec 2026.
