# `tj dashboard`: one live screen of every tab

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026, in [#322](https://github.com/tjentic/tjentic/pull/322). He decided the same day that this change builds the session data layer that #318's `tj status` will share, because #318 had none yet. |
| Level | Brief. It adds a command and one crate, and reverts cleanly (B1). Nothing else depends on it yet (B2). It writes nothing (B3) and gates nothing (B5). It adds a module under `tj/`, which [the vision](../VISION.md#5-how-work-happens) floors at full. Tommy lowered this change to brief on 4 Dec 2026: "ship v1 quickly with a brief design". |
| Item | [#319](https://github.com/tjentic/tjentic/issues/319) |
| Data | [#318](https://github.com/tjentic/tjentic/issues/318) defines `tj status` and what it knows about each session. The dashboard is a separate command that draws that data and refreshes it, and changes nothing about `tj status`. It adds no store reads, no GitHub queries and no state rules of its own. |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- The dashboard is a tab that's always there. When a TJ session starts and no dashboard is running, TJ opens one as the first tab of the window. Tommy clicks it to see every other tab, and never has to type anything to open it.
- It shows one box for each TJ session under your home folder, so every project. `tj dashboard` opens it by hand, from a folder, showing only the sessions under that folder, or jumps to the one already open.
- The boxes are grouped by project, and each box's colour shows its state. Whatever needs you comes first: the group with your most urgent box is at the top, and inside each group the boxes are sorted the same way.
- Each box shows the tab's title, its item, its state, its pull requests, one line on what it needs from you, and how long since it last moved.
- The screen redraws itself. It uses #318's events where they exist and re-reads #318's model on a short interval where they don't. `q` quits.
- Click a box, or a line in the strip, and TJ switches to that tab. A filter bar along the bottom narrows the screen to one project or one state, by click or by key.

---

## 1. Requirements

From [#319](https://github.com/tjentic/tjentic/issues/319), with the form Tommy chose on 4 Dec 2026.

| # | Requirement |
| --- | --- |
| R1 | A full-screen terminal view in a tab of its own, on Linux (Kitty) and Windows (Windows Terminal), that is already open when Tommy has sessions running. He doesn't type a command to reach it, and there is only ever one. |
| R2 | It shows every TJ session under his home folder: every project, organisation and repository. Opened by hand from a folder, it shows the sessions under that folder. |
| R3 | It shows one box per tab, grouped by project, with the box's colour showing its state: running, waiting for Tommy, idle, stopped, or finished and safe to close. The state is also written as a word, so the colour is never the only way to read it. |
| R4 | Each box shows the tab's title, its item as a full URL, its state, its pull requests, what it needs from Tommy in one line, and the time since it last moved. For each pull request: draft or ready, CI, the `tj review` result with its counts, and whether it has decisions for Tommy. Each pull request appears as a full URL. |
| R5 | Whatever needs Tommy sorts first, across all projects. |
| R6 | It updates as things change, without a reload. |
| R7 | It stays readable with 20 tabs, and on a narrow terminal. |
| R8 | It shows the same data as `tj status`, because it reads the same model. |
| R9 | Clicking a tab's box, or its line in the strip, switches to that tab. Tommy chose this on 4 Dec 2026. |
| R10 | Tommy can filter the screen to one project, or to the tabs in one state, by clicking or by key, and see at a glance which filter is on. |

Out of scope for v1: other actions from the view (opening a pull request, approving), and subagents.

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
- **Colour.** A box's border says what the tab needs from Tommy before what it is doing: red when it waits at a prompt, amber when it has points to decide, and otherwise its state's colour: green running, cyan idle, grey stopped or unknown, blue finished. A box that needs Tommy also has a thick border. The tones are muted rather than the terminal's bright defaults, so only what needs Tommy stands out. With `NO_COLOR` set, the screen draws without colour, and each state's word and mark still show it.
- **Filter bar.** The bottom line lists `All` and each project, then each state, with how many tabs each holds: `All 9 · tjentic/tjentic 5 · example/app 2 · … │ waiting 3 · running 2 · idle 2 · stopped 1 · finished 1`. Clicking one filters to it, and clicking it again clears it. A project and a state can be on together. The one that's on is drawn inverted, and the header names it. The "Needs you" strip ignores the filters, so nothing waiting is ever hidden.
- **Going to a tab.** Clicking a box or a strip line switches to that tab, as [Going to a tab](#4-going-to-a-tab) says. The dashboard stays open behind it.
- **Keys.** Everything the mouse does has a key: arrow keys or `h`/`j`/`k`/`l` move a highlight between boxes and `Enter` goes to that tab; `p` cycles the project filter, `s` the state filter, and `a` clears both; `r` refreshes now; `q` or `Esc` quits.
- **Staleness.** When a refresh fails, as when `gh` is signed out, the screen keeps the last data, and the header says what failed and when TJ last looked. Unknown is never shown as finished or as fine.

## 3. Opening it

- **With a session.** Each time `tj claude`, `tj codex`, `tj recover` or `tj handoff` opens a session, TJ checks whether a dashboard is running, and opens one if not. It reaches the terminal the same way the launcher opens a handoff's tab ([`terminal.py`](../src/tjentic/terminal.py)). In Kitty it opens as the first tab (`launch --type=tab --location=first`), titled `dashboard`. A closed dashboard stays closed until the next session starts.
- **Only one.** A running dashboard holds a lock in TJ's state folder. TJ checks the lock before opening a tab, so it never opens a second one. `tj dashboard` with a dashboard already running switches to it in Kitty (`focus-tab`, matched by a tab variable TJ sets).
- **Windows Terminal** can't place a new tab first or switch to an existing one from outside. There the dashboard opens as the last tab, and `tj dashboard` with one running says so and opens nothing. The plan records the gap.
- **Not in a terminal TJ knows,** as over SSH, TJ opens nothing, and `tj dashboard` runs in the current tab.

## 4. Going to a tab

[#311](https://github.com/tjentic/tjentic/issues/311) plans a link that switches to a tab in every terminal TJ supports. Its core, switching to a session's tab, is built here as a module of its own, so the dashboard's click and #311's link share it.

- **What it knows.** TJ's store already records each session's terminal, its kind and tab id, when the session opens. The module takes that and switches to the tab: `kitten @ focus-tab` for Kitty, `wt -w <window> focus-tab` for Windows Terminal, and `tmux select-window` for tmux, as #311 lists.
- **What it doesn't.** A session with no recorded terminal, or one in a terminal the module can't drive, can't be switched to. Its box says "can't switch to this tab" when clicked, and nothing else happens. Windows Terminal switches by a tab's position, not an id, so a tab moved since it opened can be missed; the step that adds Windows Terminal records how it handles that.
- **Left to #311.** The `tj-tab://` link, the installers' scheme handlers and the `tj focus` command are #311's, and call the same module.

## 5. Refresh

- The view subscribes to the runtime's session events once #318 provides them, and redraws on each.
- Until then, it re-reads #318's model every 2 seconds for local state (TJ's store). It reads the pull-request fields at the interval #318 sets for its GitHub reads, so the view adds no GitHub traffic of its own.
- Time-since-moved ticks every second from the timestamps already read, with no extra reads.

## 6. Design

| Question | Answer |
| --- | --- |
| Command | `tj dashboard`, a new command of its own, with no flags in v1: it opens the dashboard tab or switches to it, as [Opening it](#3-opening-it) says. The session launchers open the same tab. `tj status` stays as #318 defines it. The Python `tj` hands `dashboard` over to `tj-listener dashboard`, as it does for `review`, until [core step 8](core.md#68-step-8-cutover-to-one-tj). |
| Modules | `cli::dashboard` is the command. It reads #318's model through the function `tj status` uses, draws the screen, and owns the order, the colours, the filters, the keys and the mouse. It is the only code that uses the TUI crate. A new `terminal` module switches to a session's tab, behind one function that takes the recorded terminal and returns whether it switched; `cli::dashboard` and #311's `tj focus` both call it. |
| Domain types | None of its own. The view reads #318's session-status type. It adds a private `Urgency` order on #318's state enum, which lives in the view because the order is about the screen, not about the session. |
| Errors | The terminal's setup and teardown errors go to the binary edge through `anyhow`, like the other commands. A raw-mode terminal is always restored, on error and on Ctrl+C, through ratatui's `init`/`restore`, which installs a panic hook. |
| Concurrency | One thread. A crossterm `poll` with a 250 ms timeout waits on keys, mouse clicks, resizes and the next tick. The view records where it drew each box and strip line, and a click goes to the one under it. Switching tabs runs the terminal's command and waits up to 2 seconds. When #318's events arrive, they come through the runtime client that step 2f already has. |
| Tests | Unit tests draw sample models into ratatui's `TestBackend` and assert: the strip lists every waiting tab across projects, longest wait first, and stays on screen while the boxes scroll; each state has its word and colour; a 40-column terminal gives one box per row; a failed refresh keeps the data and says so; every pull request and item is a full URL; a click on a box, or `Enter` on the highlighted box, asks the terminal module to switch to that box's session; each filter narrows the boxes and leaves the strip whole. The terminal module's tests run each terminal's command against a fake that records it, and a session with no recorded terminal is refused. The `run` check takes a screenshot in Kitty of the installed `tj dashboard` for the pull request. |

### Crate choice

The view needs a terminal library to draw bordered boxes in a grid that reflows on resize, styled text, and raw-mode key input, on Linux and Windows. Compared on crates.io, 4 Dec 2026:

| Crate | Latest | Direct dependents | Fit |
| --- | --- | --- | --- |
| **ratatui** 0.30 | Jun 2026 | 7,311 | Immediate-mode widgets: blocks with borders and titles, layout, styles and a test backend. Uses crossterm by default, which supports Windows Terminal, and re-exports it, so TJ takes no second dependency. **Chosen.** |
| cursive 0.21 | Aug 2024 | 162 | Retained-mode views with their own event loop. No release in over two years, and far fewer dependents. |
| tuirealm | — | — | A component framework built on ratatui. It adds structure a read-only screen doesn't need. |
| crossterm alone | Apr 2025 | 8,899 | The backend ratatui uses. On its own, TJ would hand-write borders, layout, clipping and reflow, which ratatui provides. |

ratatui is taken with its default `crossterm` backend only, and no other features.

## 7. Steps

1. **v1, today:** the view on #318's model, with the polling refresh, the filter bar, and clicking to switch tabs in Kitty. The pull request shows a before-and-after summary and a screenshot.
2. Redraw on #318's events once the runtime sends them.
3. #311's link and `tj focus`, on the same terminal module.
4. Subagents, and other actions from the view, as Tommy decides on [#319](https://github.com/tjentic/tjentic/issues/319).

## 8. Change log

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed |
| 4 Dec 2026 | Moved from `tj status` to its own command, `tj dashboard`, at Tommy's word: `tj status` is #318's interface, and the dashboard is its own thing. |
| 4 Dec 2026 | TJ opens the dashboard as the first tab when a session starts, so Tommy never types a command to reach it, at his word. |
| 4 Dec 2026 | Clicking a box switches to its tab, and a filter bar narrows the screen, at Tommy's word. Switching tabs is a module of its own that #311's link will share. |
| 4 Dec 2026 | Built first, before #318's model, from three sources: Kitty's tabs and their processes, Claude's own `sessions/<pid>.json` status files, and GitHub. TJ's store is not read, because it lists only 8 of the 17 open tabs. A tab needs Tommy when its Claude is waiting at a prompt, or when an open pull request lists points under a "For Tommy" heading. #318's model replaces this data layer ([PR #328](https://github.com/tjentic/tjentic/pull/328)). |
| 4 Dec 2026 | A pull request belongs to an issue only when its branch carries the issue's number, as `design/319-dashboard` does. Counting every pull request that mentions an issue gave #318's decisions to #319. |
| 4 Dec 2026 | Dropped "would `tj recover` reopen it", at Tommy's word: a listed session is stored, so it is always yes. Each box and the footer now say how to go to a tab, because Tommy couldn't tell it was clickable. |
| 4 Dec 2026 | A box that needs Tommy takes its border colour from that need, red for a prompt and amber for points to decide, because with most tabs running every box was green and the five that needed him didn't stand out. Idle moves from amber to cyan, and the colours are muted, at Tommy's word. |
