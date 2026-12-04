# `tj status` on a terminal: one live screen of every tab

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Brief. It adds a command and one crate, and reverts cleanly (B1). Nothing else depends on it yet (B2). It writes nothing (B3) and gates nothing (B5). It adds a module under `tj/`, which [the vision](../VISION.md#5-how-work-happens) floors at full. Tommy lowered this change to brief on 4 Dec 2026: "ship v1 quickly with a brief design". |
| Item | [#319](https://github.com/tjentic/tjentic/issues/319) |
| Data | [#318](https://github.com/tjentic/tjentic/issues/318) defines what `tj status` knows about each session, its `--json` form and its event stream. This page only draws that data and refreshes it. It adds no store reads, no GitHub queries and no state rules of its own. |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- Run `tj status` in a terminal of its own, Kitty or Windows Terminal, and it fills the screen. It shows one box for each TJ session under the folder you started it in, so run from `~` it shows every project.
- The boxes are grouped by project, and each box's colour shows its state. Whatever needs you comes first: the group with your most urgent box is at the top, and inside each group the boxes are sorted the same way.
- Each box shows the tab's title, its item, its state, its pull requests, one line on what it needs from you, how long since it last moved, and whether `tj recover` from that folder would reopen it.
- The screen redraws itself. It uses #318's events where they exist and re-reads #318's model on a short interval where they don't. `q` quits.
- It never acts. Focusing a tab from a box comes with [#311](https://github.com/tjentic/tjentic/issues/311).

---

## 1. Requirements

From [#319](https://github.com/tjentic/tjentic/issues/319), with the form Tommy chose on 4 Dec 2026.

| # | Requirement |
| --- | --- |
| R1 | Tommy opens a full-screen terminal view in a tab of its own, on Linux (Kitty) and Windows (Windows Terminal). |
| R2 | It shows every TJ session under the folder it was started in, the folder included. Started from his home folder, it shows every project, organisation and repository. |
| R3 | It shows one box per tab, grouped by project, with the box's colour showing its state: running, waiting for Tommy, idle, stopped, or finished and safe to close. The state is also written as a word, so the colour is never the only way to read it. |
| R4 | Each box shows the tab's title, its item as a full URL, its state, its pull requests, what it needs from Tommy in one line, the time since it last moved, and whether `tj recover` from that folder would reopen it. For each pull request: draft or ready, CI, the `tj review` result with its counts, and whether it has decisions for Tommy. Each pull request appears as a full URL. |
| R5 | Whatever needs Tommy sorts first, across all projects. |
| R6 | It updates as things change, without a reload. |
| R7 | It stays readable with 20 tabs, and on a narrow terminal. |
| R8 | It shows the same data as `tj status --json`, because it reads the same model. |

Out of scope for v1: acting from the view (focusing a tab, opening a pull request, approving), filtering to one project, and subagents. [#319](https://github.com/tjentic/tjentic/issues/319) leaves these open.

---

## 2. The screen

Sample data, 100 columns wide:

```text
 tj status  ~                                  3 need you · 9 tabs · 4 projects   updated 4s ago
━ tjentic/tjentic ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
╭ tjentic#318 tj status dashboard ───────────╮ ╭ 150 session lifecycle ────────────────────────╮
│ ● WAITING FOR YOU              14h 02m     │ │ ● WAITING FOR YOU                    38m      │
│ needs: allow `cargo test` (permission)     │ │ needs: decide 2 design points on PR #151     │
│ item  github.com/tjentic/tjentic/issues/318│ │ item  github.com/tjentic/tjentic/issues/150  │
│ PR    #320 draft · CI ✓ · review –         │ │ PR    #151 ready · CI ✓ · review ✓ 0/2 · 2 ? │
│ recover: yes                               │ │ recover: yes                                 │
╰────────────────────────────────────────────╯ ╰──────────────────────────────────────────────╯
╭ 319 dashboard ─────────────────────────────╮ ╭ 187 review gate ─────────────────────────────╮
│ ● RUNNING                      2m          │ │ ○ FINISHED · safe to close           3h 10m   │
│ item  github.com/tjentic/tjentic/issues/319│ │ item  github.com/tjentic/tjentic/issues/187  │
│ PR    none yet                             │ │ PR    #189 merged                            │
│ recover: yes                               │ │ recover: no (finished)                       │
╰────────────────────────────────────────────╯ ╰──────────────────────────────────────────────╯
━ concertable/app ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
╭ concertable#42 venue search ───────────────╮ ╭ concertable#40 seat map ─────────────────────╮
│ ● WAITING FOR YOU              1h 05m      │ │ ◌ IDLE                               25m      │
│ needs: PR #57 blocked: review ✗ 1 blocking │ │ item  github.com/concertable/app/issues/40   │
│ ...                                        │ │ ...                                          │
```

Each box shows the full URL of its item and pull requests, as R4 requires. The mock above shortens them only to fit this page.

| State | Colour | Mark |
| --- | --- | --- |
| Waiting for Tommy | Red border, bold | `●` |
| Running | Green | `●` |
| Idle | Yellow | `◌` |
| Stopped | Grey | `■` |
| Finished, safe to close | Blue | `○` |

- **Order.** A box's urgency is its state, in the table's order. Ties go to the box that has waited longest. A group sorts by its most urgent box, then by name. The header counts what needs Tommy.
- **Size.** Boxes are about 46 columns wide and wrap into as many columns as the terminal fits. Below 50 columns each box takes the whole width. A box's lines are clipped, never wrapped, so every box keeps its height and the grid stays aligned. When the boxes don't fit, the screen scrolls with the arrow keys, `j`/`k` and the page keys, and the "need you" boxes are always on the first screen.
- **Colour.** With `NO_COLOR` set, the screen draws without colour, and each state's word and mark still show it.
- **Keys.** `q` or `Esc` quits, and `r` refreshes now.
- **Staleness.** When a refresh fails, as when `gh` is signed out, the screen keeps the last data, and the header says what failed and when TJ last looked. Unknown is never shown as finished or as fine.

## 3. Refresh

- The view subscribes to the runtime's `tj status` events once #318 provides them, and redraws on each.
- Until then, it re-reads #318's model every 2 seconds for local state (TJ's store). It reads the pull-request fields at the interval #318 sets for its GitHub reads, so the view adds no GitHub traffic of its own.
- Time-since-moved ticks every second from the timestamps already read, with no extra reads.

## 4. Design

| Question | Answer |
| --- | --- |
| Command | `tj status` with no flags, at a terminal. `--json`, and output that isn't a terminal, print #318's one-shot form. The Python `tj` hands `status` over to `tj-listener status`, as it does for `review`, until [core step 8](core.md#68-step-8-cutover-to-one-tj). |
| Modules | `cli::status` is the command, shared with #318. Its `view` submodule draws the screen from #318's model and owns the order, the colours and the keys. It is the only code that uses the TUI crate. |
| Domain types | None of its own. The view reads #318's session-status type. It adds a private `Urgency` order on #318's state enum, which lives in the view because the order is about the screen, not about the session. |
| Errors | The terminal's setup and teardown errors go to the binary edge through `anyhow`, like the other commands. A raw-mode terminal is always restored, on error and on Ctrl+C, through ratatui's `init`/`restore`, which installs a panic hook. |
| Concurrency | One thread. A crossterm `poll` with a 250 ms timeout waits on keys, resizes and the next tick. When #318's events arrive, they come through the runtime client that step 2f already has. |
| Tests | Unit tests draw sample models into ratatui's `TestBackend` and assert: needs-Tommy boxes come first across groups; each state has its word and colour; a 40-column terminal gives one box per row; a failed refresh keeps the data and says so; every pull request and item is a full URL. The `run` check takes a screenshot in Kitty of the installed `tj status` for the pull request. |

### Crate choice

The view needs a terminal library to draw bordered boxes in a grid that reflows on resize, styled text, and raw-mode key input, on Linux and Windows. Compared on crates.io, 4 Dec 2026:

| Crate | Latest | Direct dependents | Fit |
| --- | --- | --- | --- |
| **ratatui** 0.30 | Jun 2026 | 7,311 | Immediate-mode widgets: blocks with borders and titles, layout, styles and a test backend. Uses crossterm by default, which supports Windows Terminal, and re-exports it, so TJ takes no second dependency. **Chosen.** |
| cursive 0.21 | Aug 2024 | 162 | Retained-mode views with their own event loop. No release in over two years, and far fewer dependents. |
| tuirealm | — | — | A component framework built on ratatui. It adds structure a read-only screen doesn't need. |
| crossterm alone | Apr 2025 | 8,899 | The backend ratatui uses. On its own, TJ would hand-write borders, layout, clipping and reflow, which ratatui provides. |

ratatui is taken with its default `crossterm` backend only, and no other features.

## 5. Steps

1. **v1, today:** the view on #318's model, with the polling refresh. The pull request shows a before-and-after summary and a screenshot.
2. Redraw on #318's events once the runtime sends them.
3. Acting from the view, filtering to one project and subagents, as Tommy decides on [#319](https://github.com/tjentic/tjentic/issues/319).

## 6. Change log

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
