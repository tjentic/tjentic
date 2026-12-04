# `tj dashboard`: one live screen of every tab

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Brief. It adds a command and one crate, and reverts cleanly (B1). Nothing else depends on it yet (B2). It writes nothing (B3) and gates nothing (B5). It adds a module under `tj/`, which [the vision](../VISION.md#5-how-work-happens) floors at full. Tommy lowered this change to brief on 4 Dec 2026: "ship v1 quickly with a brief design". |
| Item | [#319](https://github.com/tjentic/tjentic/issues/319) |
| Data | [#318](https://github.com/tjentic/tjentic/issues/318) defines `tj status` and what it knows about each session. The dashboard is a separate command that draws that data and refreshes it, and changes nothing about `tj status`. It adds no store reads, no GitHub queries and no state rules of its own. |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- The dashboard is a tab that's always there. When a TJ session starts and no dashboard is running, TJ opens one as the first tab of the window. Tommy clicks it to see every other tab, and never has to type anything to open it.
- It shows one box for each TJ session under your home folder, so every project. `tj dashboard` opens it by hand, from a folder, showing only the sessions under that folder, or jumps to the one already open.
- The boxes are grouped by project, and each box's colour shows its state. Whatever needs you comes first: the group with your most urgent box is at the top, and inside each group the boxes are sorted the same way.
- Each box shows the tab's title, its item, its state, its pull requests, one line on what it needs from you, how long since it last moved, and whether `tj recover` from that folder would reopen it.
- The screen redraws itself. It uses #318's events where they exist and re-reads #318's model on a short interval where they don't. `q` quits.
- It never acts. Focusing a tab from a box comes with [#311](https://github.com/tjentic/tjentic/issues/311).

---

## 1. Requirements

From [#319](https://github.com/tjentic/tjentic/issues/319), with the form Tommy chose on 4 Dec 2026.

| # | Requirement |
| --- | --- |
| R1 | A full-screen terminal view in a tab of its own, on Linux (Kitty) and Windows (Windows Terminal), that is already open when Tommy has sessions running. He doesn't type a command to reach it, and there is only ever one. |
| R2 | It shows every TJ session under his home folder: every project, organisation and repository. Opened by hand from a folder, it shows the sessions under that folder. |
| R3 | It shows one box per tab, grouped by project, with the box's colour showing its state: running, waiting for Tommy, idle, stopped, or finished and safe to close. The state is also written as a word, so the colour is never the only way to read it. |
| R4 | Each box shows the tab's title, its item as a full URL, its state, its pull requests, what it needs from Tommy in one line, the time since it last moved, and whether `tj recover` from that folder would reopen it. For each pull request: draft or ready, CI, the `tj review` result with its counts, and whether it has decisions for Tommy. Each pull request appears as a full URL. |
| R5 | Whatever needs Tommy sorts first, across all projects. |
| R6 | It updates as things change, without a reload. |
| R7 | It stays readable with 20 tabs, and on a narrow terminal. |
| R8 | It shows the same data as `tj status`, because it reads the same model. |

Out of scope for v1: acting from the view (focusing a tab, opening a pull request, approving), filtering to one project, and subagents. [#319](https://github.com/tjentic/tjentic/issues/319) leaves these open.

---

## 2. The screen

A full-screen Kitty tab, 182 columns, drawn by ratatui from sample data in a throwaway spike. The projects and tabs are made up.

![tj dashboard with sample data: a red "Needs you" strip with three tabs, then boxes grouped by project](dashboard.png)

| State | Colour | Mark |
| --- | --- | --- |
| Waiting for Tommy | Red, thick border | `●` |
| Running | Green | `●` |
| Idle | Yellow | `◌` |
| Stopped | Grey | `■` |
| Finished, safe to close | Blue | `○` |

- **Needs you.** Under the header, a red strip lists every tab waiting for Tommy across all projects, one line each, longest wait first: how long, the tab's title, its project and the one-line reason. It is always on screen, so nothing waiting scrolls out of sight.
- **Order.** Below the strip, a box's urgency is its state, in the table's order. Ties go to the box that has waited longest. A group sorts by its most urgent box, then by name. The header counts what needs Tommy.
- **Size.** Boxes are 60 columns wide, enough for a full `https://` URL, and wrap into as many columns as the terminal fits: three on a full-screen Kitty tab of 180 columns. Below 60 columns each box takes the whole width. A pull request's URL and its state take a line each, so a long URL never pushes CI and review off the edge, as an earlier mock with one line did. A box's lines are clipped, never wrapped, so every box keeps its height and the grid stays aligned. On a narrow terminal the header drops its right-hand part before it overlaps the counts, and the strip drops the project column so the reason stays visible; a mock at 62 columns showed both going wrong. When the boxes don't fit, they scroll with the arrow keys, `j`/`k` and the page keys, under the fixed strip.
- **Colour.** With `NO_COLOR` set, the screen draws without colour, and each state's word and mark still show it.
- **Keys.** `q` or `Esc` quits, and `r` refreshes now.
- **Staleness.** When a refresh fails, as when `gh` is signed out, the screen keeps the last data, and the header says what failed and when TJ last looked. Unknown is never shown as finished or as fine.

## 3. Opening it

- **With a session.** Each time `tj claude`, `tj codex`, `tj recover` or `tj handoff` opens a session, TJ checks whether a dashboard is running, and opens one if not. It reaches the terminal the same way the launcher opens a handoff's tab ([`terminal.py`](../src/tjentic/terminal.py)). In Kitty it opens as the first tab (`launch --type=tab --location=first`), titled `dashboard`. A closed dashboard stays closed until the next session starts.
- **Only one.** A running dashboard holds a lock in TJ's state folder. TJ checks the lock before opening a tab, so it never opens a second one. `tj dashboard` with a dashboard already running switches to it in Kitty (`focus-tab`, matched by a tab variable TJ sets).
- **Windows Terminal** can't place a new tab first or switch to an existing one from outside. There the dashboard opens as the last tab, and `tj dashboard` with one running says so and opens nothing. The plan records the gap.
- **Not in a terminal TJ knows,** as over SSH, TJ opens nothing, and `tj dashboard` runs in the current tab.

## 4. Refresh

- The view subscribes to the runtime's session events once #318 provides them, and redraws on each.
- Until then, it re-reads #318's model every 2 seconds for local state (TJ's store). It reads the pull-request fields at the interval #318 sets for its GitHub reads, so the view adds no GitHub traffic of its own.
- Time-since-moved ticks every second from the timestamps already read, with no extra reads.

## 5. Design

| Question | Answer |
| --- | --- |
| Command | `tj dashboard`, a new command of its own, with no flags in v1: it opens the dashboard tab or switches to it, as [Opening it](#3-opening-it) says. The session launchers open the same tab. `tj status` stays as #318 defines it. The Python `tj` hands `dashboard` over to `tj-listener dashboard`, as it does for `review`, until [core step 8](core.md#68-step-8-cutover-to-one-tj). |
| Modules | `cli::dashboard` is the command. It reads #318's model through the function `tj status` uses, draws the screen, and owns the order, the colours and the keys. It is the only code that uses the TUI crate. |
| Domain types | None of its own. The view reads #318's session-status type. It adds a private `Urgency` order on #318's state enum, which lives in the view because the order is about the screen, not about the session. |
| Errors | The terminal's setup and teardown errors go to the binary edge through `anyhow`, like the other commands. A raw-mode terminal is always restored, on error and on Ctrl+C, through ratatui's `init`/`restore`, which installs a panic hook. |
| Concurrency | One thread. A crossterm `poll` with a 250 ms timeout waits on keys, resizes and the next tick. When #318's events arrive, they come through the runtime client that step 2f already has. |
| Tests | Unit tests draw sample models into ratatui's `TestBackend` and assert: the strip lists every waiting tab across projects, longest wait first, and stays on screen while the boxes scroll; each state has its word and colour; a 40-column terminal gives one box per row; a failed refresh keeps the data and says so; every pull request and item is a full URL. The `run` check takes a screenshot in Kitty of the installed `tj dashboard` for the pull request. |

### Crate choice

The view needs a terminal library to draw bordered boxes in a grid that reflows on resize, styled text, and raw-mode key input, on Linux and Windows. Compared on crates.io, 4 Dec 2026:

| Crate | Latest | Direct dependents | Fit |
| --- | --- | --- | --- |
| **ratatui** 0.30 | Jun 2026 | 7,311 | Immediate-mode widgets: blocks with borders and titles, layout, styles and a test backend. Uses crossterm by default, which supports Windows Terminal, and re-exports it, so TJ takes no second dependency. **Chosen.** |
| cursive 0.21 | Aug 2024 | 162 | Retained-mode views with their own event loop. No release in over two years, and far fewer dependents. |
| tuirealm | — | — | A component framework built on ratatui. It adds structure a read-only screen doesn't need. |
| crossterm alone | Apr 2025 | 8,899 | The backend ratatui uses. On its own, TJ would hand-write borders, layout, clipping and reflow, which ratatui provides. |

ratatui is taken with its default `crossterm` backend only, and no other features.

## 6. Steps

1. **v1, today:** the view on #318's model, with the polling refresh. The pull request shows a before-and-after summary and a screenshot.
2. Redraw on #318's events once the runtime sends them.
3. Acting from the view, filtering to one project and subagents, as Tommy decides on [#319](https://github.com/tjentic/tjentic/issues/319).

## 7. Change log

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
| 4 Dec 2026 | Moved from `tj status` to its own command, `tj dashboard`, at Tommy's word: `tj status` is #318's interface, and the dashboard is its own thing. |
| 4 Dec 2026 | TJ opens the dashboard as the first tab when a session starts, so Tommy never types a command to reach it, at his word. |
