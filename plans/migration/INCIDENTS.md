# Incidents and what prevents them

| Fact | Value |
| --- | --- |
| Kind | Part of the [migration plan](PLAN.md): a working page, deleted with it |
| Owner | Tommy. Agents add rows; only Tommy decides a prevention. |
| Scope | Every failure hit while developing TJentic with agents, found by 5 Dec 2026, the few met since while updating this page, and those of 23 Dec 2026. Other later ones weren't collected |
| Updated | 25 Dec 2026 |
| Statuses | **No plan yet**: an issue at most, no step or design owns it. **Planned**: a core step, or a design or requirements page, even one still to be written or accepted, owns it. **Partly prevented**: something holds today, the rest is planned. **Prevented now**: holds today. |

### In 30 seconds

- TJentic exists so these failures can't recur: each is a mistake that TJ's code, not an agent's memory, must prevent ([`tjentic:overview`](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/overview/SKILL.md)).
- 51 incidents. 21 have [no planned prevention](#1-gaps-no-planned-prevention), 25 are [planned or partly prevented](#2-planned), 5 are [prevented now](#3-prevented-now).
- What started this page: the publishers' hooks went before their replacement existed (G2), so from 30 Nov to 8 Dec sessions loaded no standards unless the agent opened a skill (P1).
- Most of what is planned waits for core steps 3 to 9, or for Tommy to accept a design.
- A new failure gets a row here and an acceptance case in the step that prevents it.

---

## 1. Gaps: no planned prevention

| # | Date | What happened | Cause | Nearest prevention | Status |
| --- | --- | --- | --- | --- | --- |
| G1 | 29 Nov | Tommy said TJ must control the clients without reaching into hooks. An agent wrote that publishers' SessionStart hooks "go" ([cb7d04c], [PR #26]), dropping the old plan's order of removing them last, and [55705af] tagged the bullet "(Tommy, 29 November 2026)". | Agent error; harness gap | Nothing records Tommy's decisions outside text agents write. [#406] records asks and answers; [#497] has him confirm a change's level himself. | No plan yet |
| G2 | 30 Nov | Another agent deleted the hooks across the publishers ([tommystandards/python#12], [tommystandards/rust 57c10c8]) before TJ's replacement existed. | Agent error; harness gap | Nothing refuses removing a capability before its replacement ships. This replacement shipped on 8 Dec with [#356]. | No plan yet |
| G4 | 1 Dec | A session rated a check L4, then sent it with `SendMessage` to a running L1 subagent, so the lane's model was never used. | Agent error | Case in the [delegation list](PLAN.md#core-rebuild); no step owns it | No plan yet |
| G5 | 1 Dec | A subagent started its own reviewer with `claude -p` from its shell: a delegation with no lane. | Agent error | Case: a client started from an agent's shell is refused ([core rebuild](PLAN.md#core-rebuild)); no step owns it | No plan yet |
| G6 | 1, 4, 5 and 23 Dec | Sessions edited a repository whose plugins they hadn't loaded. A subagent's `dev:review` reviewed the parent's checkout. The handoff for tommystandards/dev#38 ran in tjentic. On 5 Dec the handoff for tommystandards/documentation#31 ran in tjentic's `core-step-2a`. On 23 Dec a session started in the home folder did all its work in tjentic with none of its standards. | Harness gap | [#341], [#634]. [#265] would refuse writes outside the item's worktree, not the wrong selection. | No plan yet |
| G7 | 1 Dec | A session left its own pull requests as drafts and started new work. | Agent error | [#345]: list and refuse, to be designed after the switch | No plan yet |
| G8 | 3 Dec | Three finished subagents left CI-watch loops running for up to 24 hours, so they looked busy and kept notifying. | Agent error; harness gap | [#258] | No plan yet |
| G9 | 2 and 4 Dec | A handoff opened in the sender's worktree and switched its branch under another session. A worktree made by hand started from a stale `FETCH_HEAD`. | Harness gap | [#375], [#179] | No plan yet |
| G10 | 4 Dec | An agent planned to put a delegation rule in Tommy's `~/AGENTS.md`. | Agent error | [#373]: refuse edits to global instruction files | No plan yet |
| G11 | 4 Dec | Tommy changed `tj recover`'s form in one tab; another tab's design kept the old command until he noticed. | Harness gap | [#316] | No plan yet |
| G12 | 4 Dec | A session resumed with Claude's printed `claude --resume` lost TJ's tools, with no notice. | Harness gap | [#312]. `tj recover <id>` is TJ's resume route, but nothing flags a session running without TJ. | No plan yet |
| G13 | 4 and 5 Dec | Stalled work went unnoticed: a tab waited overnight on one finding, a coordinator idled an hour with stages unblocked, and a CI job hung 2 h 50 min while the agent said it takes 10 to 15 minutes. | Harness gap | [#309], [#394], [#399] | No plan yet |
| G14 | 4 Dec | Tabs ran builds, tests and reviews at once: load 16 to 20 on 12 cores, swap full, 47 leftover test processes. | Harness gap | [#291] | No plan yet |
| G15 | 5 Dec | Up to ten Opus agents ran on one goal, against the design's limit of four. A usage-limit stop then halted every agent from 06:05 to 11:31. | Agent error; harness gap | [#433] caps them; [#434] tracks usage | No plan yet |
| G16 | 4 and 5 Dec | Design pages grew with every review round: review-gate from 5,056 to 13,373 words, rust-only from 4,192 to 8,165. | Harness gap | [#390]: a length check | No plan yet |
| G17 | 5 Dec | A process killed mid-write left plugin-cache markers that blocked every `tj review` until removed by hand. | Harness gap | [#419] | No plan yet |
| G18 | 5 Dec | A session changed three documentation skills and loaded `template:update-skill`, then skipped its last step: the package checker and loading each changed skill in Claude Code and Codex. Tommy caught it; the check then passed. Checking a plugin, the agent then loaded it profile-wide instead of through a repository's selection. | Agent error; harness gap | [#442]: sessions get only the repository's selection, and a command checks a plugin change per repository | No plan yet |
| G19 | By 15 Dec | 28 pull requests were open in this repository, and nothing picked up one whose session had ended or told Tommy. | Harness gap | [#542] | No plan yet |
| G20 | 23 Dec | An agent filed #629 although #505 already asked for the same work, without searching the tracker. | Agent error; harness gap | [#631]: search before an item is filed | No plan yet |
| G21 | 23 Dec | `create_item` refused a session started in the home folder and working in tjentic, so it filed with `gh issue create` and skipped TJ's checks. | Harness gap | [#633] | No plan yet |
| G22 | 23 Dec | An agent started two features without looking for open pull requests or planned work changing the same code. | Agent error; harness gap | [#632]: list overlaps before a branch is opened | No plan yet |

---

## 2. Planned

| # | Date | What happened | Cause | Prevented by | Status |
| --- | --- | --- | --- | --- | --- |
| P1 | 30 Nov to 8 Dec | After G2, conventions reached a session only if the agent opened a skill. Of Claude sessions from 30 Nov to 5 Dec, 4 of 22 writing Python loaded a Python skill, and 21 of 28 writing Rust loaded a Rust skill, 8 of them `rust:domain-design`. On 5 Dec a session wrote a Python package without `python:domain-design`. | Harness gap | A start puts the selected plugins' always-on skills in the instructions, and offers the rest as skills ([#356], [#357], [PR #504]). Nothing yet makes an agent open one. Audit of the code written meanwhile: [#436]. | Partly prevented |
| P2 | 29 Nov to 4 Dec | Sessions ran stale plugin copies: an old `rust` copy, so step 2a was written and reviewed against old rules; the 30 Nov copies from 1 to 4 Dec ([#331]); a `dev:design` that still said `docs/`; an old `agent` plugin under its replaced name. | Harness gap | A start loads only the revision the marketplace pins, from TJ's own checked copy ([#355]). A running session keeps its copy until core [step 4a](../../designs/core.md#step-4a-live-updates). | Partly prevented |
| P3 | 29 Nov | Lane rules merged in tommystandards/agent reached no session: nothing moved the pin ([PR #28]), and a running conversation kept the old skill. | Harness gap | Renovate moves pins about every four hours. Core steps [4a](../../designs/core.md#step-4a-live-updates) and [4b](../../designs/core.md#step-4b-opening-and-merging-pin-pull-requests) move pins and reload sessions; step 9 for Claude's main conversation | Partly prevented |
| P4 | 29 Nov | The main conversation read files across repositories itself and filled its context. | Agent error | [#105]: when TJ delegates (D6), a design still to be written that gates [core step 5](../../designs/core.md#65-step-5-delegation-on-codex-and-tj-open) | Planned |
| P5 | 1 Dec | `tj handoff` rated core step 2c L4 (Sonnet). Step 2a's Sonnet commits followed the design's "no new crate" over the Rust standards ([PR #39]). | Harness gap; prompt wording | `tj handoff` and `tj workflow run` require `--lane` and `--reason` ([PR #157]); native subagents aren't held to it yet. [#346] adds the floor for structural core work in step 5 | Partly prevented |
| P6 | 3 Dec | `agent:lanes` became client-neutral ([tommystandards/agent#25]), so nothing told agents where the lane table is. | Skill defect | TJ's `delegate` takes the model and effort from the lane: core [steps 5](../../designs/core.md#65-step-5-delegation-on-codex-and-tj-open) and [7](../../designs/core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view) | Planned |
| P7 | 30 Nov and 16 Dec | The rule never to stop processes with `pkill -f`, which kills the agent's own shell, was filed as a skill ([tommystandards/agent#11]), although `AGENTS.md`'s principle that TJ prevents such mistakes was loaded. Nothing guards it now: on 16 Dec an agent's script ran one again, with no sign it stopped anything. | Agent error; harness gap | TJ's process tool and refused pattern kills: core [steps 3](../../designs/core.md#63-step-3-codex-driver-and-relay), 6 and 7. plugin-template's kind gate fails a skill outside conventions and tasks. | Planned |
| P8 | 30 Nov to 2 Dec | Pull requests were called ready after half of `dev:review`. [PR #184] merged after its review ran in the wrong worktree ([PR #185] fixed the regression). Fixes reviewed only on their own range let a bug into [PR #196]. | Agent error; harness gap | The required `review` check of the exact head ([#187], [PR #189]). Core step 3's "Reviewed before ready". TJ's App so agents can't set `review`, not designed yet ([review gate delivery, step 5](../../designs/review-gate/design.md#7-delivery)). | Partly prevented |
| P9 | 3 and 4 Dec | [PR #238] and [PR #280] merged before Tommy accepted their design changes. The review gate's design changed after he accepted it ([#222]). | Agent error; harness gap | [PR #512] (draft requirements): under `merge = "agents"`, a pull request that waits on Tommy's decision is held until he approves it | Planned |
| P10 | 3 and 4 Dec | Findings marked "fix in this PR" were filed as issues instead: [PR #189], [PR #256], [PR #281] ([#297]), [PR #284] ([#288]). | Agent error; harness gap | [PR #512]: ready only once the head's review left nothing to fix, and only TJ merges | Planned |
| P11 | 3 Dec | An agent ran both `tj review` and `dev:review` on one head; another ran only `dev:review`, leaving no status. | Agent error | `.tjentic/config.toml` names the procedure, and merging needs only the `tj review` status ([PR #512]) | Partly prevented |
| P12 | 3 to 5 Dec | `tj review` rounds didn't settle: 12 on [PR #332], 11 on [PR #367], mostly on code later stages rebuild, 5 on [PR #266] about later steps. | Harness gap | [PR #374], accepted by Tommy 19 Dec 2026: review only what changed, cap and hand over ([#308], [#368]). [#292] and [#398] are open and not part of it. | Partly prevented |
| P13 | 1 Dec | Two core steps were designed, built and merged with no work item. | Agent error; harness gap | `require-item.yml` checks for a linked issue; core step 3's merge tool refuses; [#62] files items when a design is accepted | Partly prevented |
| P14 | 2 and 3 Dec | The session owning [#150] handed its own item to a new tab and carried on with other work. The session owning [#187] filed five items in 24 hours and handed off none ([#260]). | Agent error; harness gap | `tj handoff` refuses an owned item ([PR #168], [#173]); [#265] and its requirements, [PR #266] | Partly prevented |
| P15 | 1 Dec | Step 2c added code no caller needs. TJentic didn't select `personal`, whose proportionate-implementation rule it broke ([#145]; removed by [#147]). | Harness gap | `personal` is selected here. Nothing checks that a repository selects what its work needs. | Partly prevented |
| P16 | 2 Dec | Launches refused on stale plugins: a handoff exited until `tj plugins update` was run by hand ([#160]), and a branch behind `main`'s selection exited and lost the terminal ([#181]) or couldn't be resumed ([#42]). | Harness gap | A start takes the pins and the default branch's selection itself ([#355]). A worktree far behind `main` still works from old project instructions ([#534]). | Partly prevented |
| P17 | 1 to 4 Dec | Finished work wasn't closed out: step 2c's session and worktrees stayed ([#150]); an item whose PR was in another repository couldn't close ([#180]); a session merged without registering its watch and ended its turn as if done ([#347]). | Harness gap | [PR #151], the design of `tj finish`, waiting for Tommy; [#347] names core steps 3, 6 and 9 | Planned |
| P18 | 29 Nov | An agent drafted a Claude Code feedback report for a TJ gap. | Agent error | `SendFeedback` disallowed in Claude sessions ([#43]), hand check pending; TJ's `report` tool in core steps 3, 6 and 7. Codex's feedback command is open. | Partly prevented |
| P19 | Before 29 Nov | A merge failed on a short SHA, then deleting the base branch closed an open pull request. | Agent error | Core step 3's merge tool: full head, base first, stops on failure, deletes a branch only once merged (D1) | Planned |
| P20 | Before 29 Nov | A bare "#14" in agent output reached the user as plain text. | Harness gap | TJ's own output uses full URLs ([step 2e](../../designs/core.md#step-2e-messages)); agent text gets links in core steps 3 and 7, and Claude's main conversation in step 9 | Partly prevented |
| P21 | 1 Dec | Step 2c's reviews, run in a worktree made by path, applied no conventions: Claude records installs per worktree. | Harness gap | [tommystandards/dev#19] fixed the resolver; core step 3 delivers conventions itself ([step 2c gaps](PLAN.md#step-2c-conventions)) | Partly prevented |
| P22 | 1 Dec | `tj handoff` printed "Claude lane assessment failed." with no reason, then worked on retry ([#77]). | Harness gap | Since [PR #157] the lane is stated and no model call assesses it; [#77] is still open | Partly prevented |
| P23 | 29 Nov | An agent wrote `request_id(&text)`, a free function, against the Rust standard. | Agent error | The required `tj review` applies every selected convention; `check-rust-standards` runs in CI. Both catch it after the work is done. [Roadmap item 2](PLAN.md#managed-workflow-roadmap) runs the checks before review. | Partly prevented |
| P24 | Before 3 Dec | Standards rules copied from TJ Agents told agents to preserve old code and re-review only a delta. | Skill defect | Both rules are gone ([tommystandards/personal#18], [tommystandards/dev#28]). [#255] audits the other 273 rules that cite only TJ Agents. | Partly prevented |
| P25 | 29 Nov | A session worked without reading the vision, and treated plugin selection as global against it. The same day's other failures are N1, P4 and P18. | Harness gap | Its rules moved into the `tjentic` skills, and TJ puts the always-on one that says what TJentic is in each session's instructions ([#511]). Nothing yet stops a plugin enabled for a whole profile ([#442]). | Partly prevented |

---

## 3. Prevented now

| # | Date | What happened | Cause | Prevented by |
| --- | --- | --- | --- | --- |
| N1 | 29 Nov | A stale agent note made an agent propose TJ Agents' `.agents/repository.json`; a TJ Agents `tj approve` instruction failed against TJentic's `tj`. | Prompt wording | TJ Agents remnants deleted (29 Nov, 2 Dec); [`tjentic:legacy`](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/legacy/SKILL.md) forbids its configuration |
| N2 | 1 and 2 Dec | Designs kept landing in `docs/`, where they read as fact. | Skill defect; agent error | `check-docs` in CI fails a design under `docs/`; designs live in `designs/` |
| N3 | 4 Dec | `AGENTS.md` told every agent to run the full local checks; with about 10 tabs, load reached 8 to 13 on 12 cores. | Prompt wording | Removed in [PR #325] |
| N4 | 4 Dec | Sessions in tjentic edited skills without `template`'s rules and put a source line in `design:levels` ([tommystandards/design#17]). | Harness gap | tjentic selects `template` ([PR #343]) |
| N5 | 5 Dec | `tj review` failed repeatedly under load: "Claude plugin list timed out" ([#405]). | Harness gap | `tj review` reads its own plugin copies, so it no longer calls that list ([#355]) |

Sources, read 5 Dec 2026, with each linked issue's state, and what shipped since, checked on 16 Dec 2026: [migration plan](PLAN.md), [vision](https://github.com/tjentic/tjentic/blob/63bbf2ff4e7e750fa0e45b3bfb02424d484cfec0/VISION.md), [contributor instructions](../../AGENTS.md), [core design §6](../../designs/core.md#6-build-order), [Rust-only design](../../designs/rust-only/design.md), this repository's issues, and Claude transcripts since 30 Nov for P1.

[cb7d04c]: https://github.com/tjentic/tjentic/commit/cb7d04c
[55705af]: https://github.com/tjentic/tjentic/commit/55705af
[tommystandards/python#12]: https://github.com/tommystandards/python/pull/12
[tommystandards/rust 57c10c8]: https://github.com/tommystandards/rust/commit/57c10c827352d2ecc7ee37545872aa2c87c5e6f4
[tommystandards/agent#11]: https://github.com/tommystandards/agent/pull/11
[tommystandards/agent#25]: https://github.com/tommystandards/agent/pull/25
[tommystandards/dev#19]: https://github.com/tommystandards/dev/pull/19
[tommystandards/dev#28]: https://github.com/tommystandards/dev/pull/28
[tommystandards/personal#18]: https://github.com/tommystandards/personal/pull/18
[tommystandards/design#17]: https://github.com/tommystandards/design/pull/17
[PR #26]: https://github.com/tjentic/tjentic/pull/26
[PR #28]: https://github.com/tjentic/tjentic/pull/28
[PR #39]: https://github.com/tjentic/tjentic/pull/39
[PR #151]: https://github.com/tjentic/tjentic/pull/151
[PR #157]: https://github.com/tjentic/tjentic/pull/157
[PR #168]: https://github.com/tjentic/tjentic/pull/168
[PR #184]: https://github.com/tjentic/tjentic/pull/184
[PR #185]: https://github.com/tjentic/tjentic/pull/185
[PR #189]: https://github.com/tjentic/tjentic/pull/189
[PR #196]: https://github.com/tjentic/tjentic/pull/196
[PR #238]: https://github.com/tjentic/tjentic/pull/238
[PR #256]: https://github.com/tjentic/tjentic/pull/256
[PR #266]: https://github.com/tjentic/tjentic/pull/266
[PR #280]: https://github.com/tjentic/tjentic/pull/280
[PR #281]: https://github.com/tjentic/tjentic/pull/281
[PR #284]: https://github.com/tjentic/tjentic/pull/284
[PR #325]: https://github.com/tjentic/tjentic/pull/325
[PR #332]: https://github.com/tjentic/tjentic/pull/332
[PR #343]: https://github.com/tjentic/tjentic/pull/343
[PR #367]: https://github.com/tjentic/tjentic/pull/367
[PR #374]: https://github.com/tjentic/tjentic/pull/374
[PR #504]: https://github.com/tjentic/tjentic/pull/504
[PR #512]: https://github.com/tjentic/tjentic/pull/512
[#42]: https://github.com/tjentic/tjentic/issues/42
[#43]: https://github.com/tjentic/tjentic/issues/43
[#62]: https://github.com/tjentic/tjentic/issues/62
[#77]: https://github.com/tjentic/tjentic/issues/77
[#105]: https://github.com/tjentic/tjentic/issues/105
[#145]: https://github.com/tjentic/tjentic/issues/145
[#147]: https://github.com/tjentic/tjentic/issues/147
[#150]: https://github.com/tjentic/tjentic/issues/150
[#160]: https://github.com/tjentic/tjentic/issues/160
[#173]: https://github.com/tjentic/tjentic/issues/173
[#179]: https://github.com/tjentic/tjentic/issues/179
[#180]: https://github.com/tjentic/tjentic/issues/180
[#181]: https://github.com/tjentic/tjentic/issues/181
[#187]: https://github.com/tjentic/tjentic/issues/187
[#222]: https://github.com/tjentic/tjentic/issues/222
[#255]: https://github.com/tjentic/tjentic/issues/255
[#258]: https://github.com/tjentic/tjentic/issues/258
[#260]: https://github.com/tjentic/tjentic/issues/260
[#265]: https://github.com/tjentic/tjentic/issues/265
[#288]: https://github.com/tjentic/tjentic/issues/288
[#291]: https://github.com/tjentic/tjentic/issues/291
[#292]: https://github.com/tjentic/tjentic/issues/292
[#297]: https://github.com/tjentic/tjentic/issues/297
[#308]: https://github.com/tjentic/tjentic/issues/308
[#309]: https://github.com/tjentic/tjentic/issues/309
[#312]: https://github.com/tjentic/tjentic/issues/312
[#316]: https://github.com/tjentic/tjentic/issues/316
[#331]: https://github.com/tjentic/tjentic/issues/331
[#341]: https://github.com/tjentic/tjentic/issues/341
[#345]: https://github.com/tjentic/tjentic/issues/345
[#346]: https://github.com/tjentic/tjentic/issues/346
[#347]: https://github.com/tjentic/tjentic/issues/347
[#355]: https://github.com/tjentic/tjentic/issues/355
[#356]: https://github.com/tjentic/tjentic/issues/356
[#357]: https://github.com/tjentic/tjentic/issues/357
[#368]: https://github.com/tjentic/tjentic/issues/368
[#373]: https://github.com/tjentic/tjentic/issues/373
[#375]: https://github.com/tjentic/tjentic/issues/375
[#390]: https://github.com/tjentic/tjentic/issues/390
[#394]: https://github.com/tjentic/tjentic/issues/394
[#398]: https://github.com/tjentic/tjentic/issues/398
[#399]: https://github.com/tjentic/tjentic/issues/399
[#405]: https://github.com/tjentic/tjentic/issues/405
[#406]: https://github.com/tjentic/tjentic/issues/406
[#419]: https://github.com/tjentic/tjentic/issues/419
[#433]: https://github.com/tjentic/tjentic/issues/433
[#434]: https://github.com/tjentic/tjentic/issues/434
[#436]: https://github.com/tjentic/tjentic/issues/436
[#442]: https://github.com/tjentic/tjentic/issues/442
[#497]: https://github.com/tjentic/tjentic/issues/497
[#511]: https://github.com/tjentic/tjentic/issues/511
[#534]: https://github.com/tjentic/tjentic/issues/534
[#542]: https://github.com/tjentic/tjentic/issues/542
[#631]: https://github.com/tjentic/tjentic/issues/631
[#632]: https://github.com/tjentic/tjentic/issues/632
[#633]: https://github.com/tjentic/tjentic/issues/633
[#634]: https://github.com/tjentic/tjentic/issues/634
