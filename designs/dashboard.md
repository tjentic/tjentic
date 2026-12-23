# `tj dashboard`: one live screen of every tab

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026, in [#322](https://github.com/tjentic/tjentic/pull/322). The changes of 23 Dec 2026 listed there wait for his yes. |
| Level | Brief, set by Tommy on 4 Dec 2026 to ship a first version quickly. It adds a command and one crate, writes nothing and reverts cleanly. |
| Item | [#319](https://github.com/tjentic/tjentic/issues/319) |
| Data | The model of [`tj status`](https://github.com/tjentic/tjentic/pull/328) ([#318](https://github.com/tjentic/tjentic/issues/318)). The dashboard reads nothing else and asks GitHub nothing. |
| Code read | `main` at `68a6d2fb`, 23 Dec 2026 |

### In 30 seconds

- The dashboard is a Kitty tab that's always there: when a TJ session starts and none is open, TJ opens it as the first tab.
- It shows one box per TJ session, grouped by project, coloured by state. A red "Needs you" strip at the top lists every tab waiting for Tommy, longest first.
- Clicking a box switches to that tab. A filter bar narrows the screen to one project or state.
- It draws `tj status`'s model and redraws itself as that model changes, so it shows exactly what `tj status` shows.

---

## 1. Requirements

**The problem.** With about 10 tabs open, Tommy had to click into each one or ask an agent to find out what it was doing. One tab sat at a permission prompt for 14 hours unseen.

**Goals**, from [#319](https://github.com/tjentic/tjentic/issues/319) with the form Tommy chose on 4 Dec 2026:

1. A full-screen view in a tab of its own, already open whenever sessions run, so he never types a command to reach it. There is only ever one.
2. Every TJ session in every project, one box each, grouped by project. Opened by hand from a folder, only the sessions under it.
3. Each box shows the tab's title, its item, its state as a colour and a word, what it needs from Tommy, its pull requests and how long since it last moved. Every pull request and item is a full URL.
4. Whatever needs Tommy sorts first, across all projects.
5. It updates without a reload, and stays readable with 20 tabs and on a narrow terminal.
6. Clicking a box switches to its tab. A filter by project or state works by click or key.

**Non-goals:** other actions from the screen, such as approving; subagents; the data itself, which is `tj status`'s.

**Constraints:** it reads only `tj status`'s model. It works on Linux and Windows; where TJ can't open or switch tabs, it runs in the current tab.

**Done when:**

1. Starting a TJ session in Kitty with no dashboard open opens one as the first tab, and a second session opens none.
2. A Claude tab at a permission prompt appears in the "Needs you" strip within 2 seconds, with how long it has waited.
3. Clicking its box switches Kitty to that tab.
4. With 20 sessions, every waiting tab stays on screen while the boxes scroll, at 60 columns as at 180.
5. With `gh` signed out, the screen keeps its last data and says what failed and when TJ last read it.

---

## 2. The screen

A Kitty tab 121 columns wide, with made-up sample data:

```text
 tj dashboard · 3 tabs · 2 need you                                                                  GitHub read 40s ago
┌ Needs you ────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ 2h 28m  status-design    tjentic/tjentic   permission prompt                                                          │
│    35m  release-notes    example/app       decide 2 points on https://github.com/example/app/pull/12                  │
└───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
 tjentic/tjentic
┏ ● status-design · waiting ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓ ┌ ● dashboard · running ───────────────────────────────────┐
┃ https://github.com/tjentic/tjentic/issues/318            ┃ │ https://github.com/tjentic/tjentic/issues/319            │
┃ https://github.com/tjentic/tjentic/pull/328              ┃ │ moved 12s ago                                            │
┃ ready · CI passed · review passed                        ┃ └──────────────────────────────────────────────────────────┘
┃ permission prompt · since 2h 28m                         ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
 example/app
┏ ● release-notes · idle ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ https://github.com/example/app/issues/11                 ┃
┃ https://github.com/example/app/pull/12                   ┃
┃ draft · CI passed · review blocked (1)                   ┃
┃ decide 2 points · moved 35m ago                          ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
 All 3 · tjentic/tjentic 2 · example/app 1 │ waiting 1 · running 1 · idle 1
```

| State | Border | Mark |
| --- | --- | --- |
| Waiting at a prompt | Red, thick | `●` |
| Has points to decide | Amber, thick | `●` |
| Running | Green | `●` |
| Idle | Cyan | `◌` |
| Stopped or unknown | Grey | `■` |

- **Needs you.** Always on screen above the boxes, longest wait first. Filters never hide it.
- **Order.** A box's urgency is its row in the table, then its wait. A project sorts by its most urgent box, then by name.
- **Size.** Boxes are 60 columns wide, enough for a full URL, in as many columns as fit. Lines are clipped, never wrapped, so the grid stays aligned. Below 60 columns each box takes the whole width. The boxes scroll under the strip.
- **Colour.** Muted tones, so only what needs Tommy stands out. With `NO_COLOR` set, the words and marks still carry every state.
- **Keys.** Arrows or `h`/`j`/`k`/`l` move between boxes and `Enter` switches to one; `p` and `s` cycle the project and state filters, `a` clears them; `r` refreshes; `q` or `Esc` quits.
- **When a source fails,** the screen keeps the last data and the header names what failed and when it last succeeded. Unknown never shows as fine.

---

## 3. Opening it and switching tabs

- **With each session.** When `tj claude`, `tj codex`, `tj recover` or `tj handoff` opens a session in Kitty, TJ opens the dashboard as the first tab, titled `dashboard`, unless one is running. A running dashboard holds a lock in TJ's state folder, so there is only ever one. A closed dashboard stays closed until the next session starts.
- **By hand.** `tj dashboard` switches to the open one, or runs in the current tab.
- **Switching.** A click switches Kitty to the session's tab, using the Kitty socket and window `tj status`'s launch record holds. It is a function of TJ's `terminal` module, so [#311](https://github.com/tjentic/tjentic/issues/311)'s tab links can share it. A session with no recorded tab says "can't switch to this tab".
- **Elsewhere.** TJ opens and switches Kitty tabs only, as `tj handoff` does today. In another terminal, or over SSH, `tj dashboard` runs in the current tab, and the plan records the gap.

---

## 4. Refresh

- Once `tj status`'s stream exists, the screen subscribes to it and redraws on each change.
- Until then it reads the model every 2 seconds. That reads only local files, so it adds no GitHub traffic.
- "Moved 12s ago" ticks each second from times already read.

---

## 5. Design

| Question | Answer |
| --- | --- |
| Modules | `cli::dashboard`: the command, the drawing, order, colours, filters, keys and mouse; the only user of the screen crate. `terminal` gains the function that switches to a recorded Kitty tab. |
| Domain types | None of its own. It reads `tj status`'s model, and keeps its screen order as a private type in `cli::dashboard`. |
| Errors | Through `anyhow` at the command's edge. The terminal is always restored, on error, panic or Ctrl+C, by ratatui's `init` and `restore`. |
| Concurrency | One thread: crossterm's `poll` with a 250 ms timeout waits for keys, clicks, resizes and the next tick. |
| Crate | `ratatui`, with its default crossterm backend only. Compared on crates.io on 4 Dec 2026 with `cursive` (no release in over two years), `tuirealm` (a framework a read-only screen doesn't need) and `crossterm` alone (borders, layout and clipping by hand). |
| Tests | Draw sample models into ratatui's `TestBackend`: the strip lists every waiting tab, longest first, and stays while the boxes scroll; each state has its word and colour; a 40-column terminal gives one box per row; a failed source keeps the data and says so; every URL is full; a click or `Enter` asks the terminal module to switch to that session; each filter narrows the boxes and leaves the strip whole. The switch runs Kitty's command against a fake that records it. A screenshot of the installed `tj dashboard` goes in the pull request. |

---

## 6. Steps

1. The screen on `tj status`'s model, read every 2 seconds, with the filter bar and clicking to switch Kitty tabs. Needs `tj status`'s step 1.
2. Redraw on `tj status`'s stream.
3. Subagents and other actions, as Tommy decides on [#319](https://github.com/tjentic/tjentic/issues/319).

Not verified: Windows, and the screen at widths other than 60 and 180 columns.
