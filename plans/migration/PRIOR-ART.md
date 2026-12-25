# What already exists: tools that overlap TJentic

A survey, on 5 December 2026, of products and projects that do any part of what TJentic aims to do, with a verdict on the concept and the narrow core worth building. Read it before designing a TJ feature, and check its facts again: the tools change fast.

| | |
| --- | --- |
| Date | 5 December 2026 |
| Question | Does anything already do what TJentic does, and is the concept worth building? |
| Method | Web research of vendor docs, repositories and press, plus TJentic's own designs |
| Status | Snapshot, part of the [migration plan](PLAN.md) and deleted with it. Replace it with a newer survey rather than editing its facts |
| Since then | On 12 Dec 2026 the [vision](https://github.com/tjentic/tjentic/blob/33a7f20e5dc1b5f57b895342a7333a26d16b955d/VISION.md#5-how-work-happens) left design levels, floors and stages to the selected standards, so refusing code before a design is accepted is no longer TJ's work, and piece 3 below, with the tools matched on it, is the standards'. Resolving and checking the pinned standards, and the gates below, stay TJ's |

## In 30 seconds

- **Nothing does all of it.** Most pieces exist separately, and the vendors are absorbing several of them.
- **TJentic's real difference:** refusals in code (lane, merge grant) that work the same in Claude Code and Codex, from one pinned source of standards.
- **The risk:** rebuilding parts of the clients that the vendors ship themselves, such as Claude's interface.
- **Recommended core:** a standards resolver, one policy engine with thin adapters per client, and gates as GitHub required checks. Defer the rest.

**Key:** **O** = observed, in the linked source where there is one; **I** = inference. An observed claim with no link needs its source found again before you rely on it.

---

## 1. Who covers what

The four pieces: **1** versioned standards chosen per repository; **2** deterministic harness; **3** design-first workflow; **4** both clients, on Linux and Windows.

| Tool | Covers | Lacks | Maturity when checked, 5 Dec 2026 |
| --- | --- | --- | --- |
| Claude Code plugins, marketplaces, managed settings | 1 for Claude only: a repository's `.claude/settings.json` enables plugins; a plugin's version is a commit; `/reload-plugins` loads updates **O** ([loading](https://code.claude.com/docs/en/plugins/loading.md), [org](https://code.claude.com/docs/en/plugins/org.md)) | Codex; a manual install per clone; auto-update off for third-party marketplaces | GA |
| Claude Code subagents, channels, Remote Control | 2, partly: a subagent file can fix model and effort; channels push events into a running session **O** ([subagents](https://code.claude.com/docs/en/subagents), [channels](https://code.claude.com/docs/en/channels.md)) | Nothing refuses a delegation without a lane | Mixed; channels in preview |
| Claude Ship (Code Review, PR Steward, Approvals) | 2: reviews, fixes failing checks, approves under a policy file **O** ([docs](https://code.claude.com/docs/en/approvals.md)) | Team and Enterprise plans; github.com only | Code Review GA; the rest beta since 23 Nov 2026 |
| Codex CLI (AGENTS.md, skills, plugins, app-server) | 1 for Codex only: a repository marketplace; an app-server built for outside programs **O** ([plugins](https://developers.openai.com/codex/plugins/build.md), [app-server](https://developers.openai.com/codex/app-server)) | Claude; no lane rules | GA |
| Microsoft APM | **1 and 4:** a manifest and a lockfile pinned to commits, deployed into Claude Code, Codex, Copilot, Cursor and Kiro; Renovate and Dependabot move the pins **O** ([README](https://cdn.jsdelivr.net/gh/microsoft/apm@main/README.md)) | Installs files only; no reload, lanes or gates | v0.39.x |
| rulesync, `npx skills` | 1 and 4: one source written into many clients' formats **O** ([rulesync](https://raw.githubusercontent.com/dyoshikawa/rulesync/main/README.md)) | Install-time only | Community |
| Agent Skills and Agent Plugins standards | The shared formats under 1 **O** ([Anthropic](https://www.anthropic.com/news/donating-agent-skills-to-the-agentic-ai-foundation)) | Agent Plugins 1.0 covers skills and MCP only | Since Dec 2025 and Aug 2026 |
| Agent OS v3 | 1: injects standards, with profiles per project type **O** ([discussion](https://github.com/buildermethods/agent-os/discussions/310)) | Mostly Claude; nothing enforced | v3, Jan 2026 |
| Cursor, Windsurf, Continue, Aider, Cline, Roo | 1 inside their own client **O** ([Cursor](https://cursor.com/docs/rules)) | One client each | GA |
| Kiro | 3: requirements, design, tasks **O** ([CIO](https://www.cio.com/article/4135314/aws-adds-design-first-and-bugfix-workflows-to-kiro-2.html)) | Its own agent only | GA |
| GitHub Spec Kit | 3 and 4: specify, plan, tasks, implement across 30+ agents **O** ([history](https://github.github.com/spec-kit/overview/history.html)) | Prompts only **I** | 1.0, Aug 2026 |
| Superpowers | 3 and 4: design, plan, TDD, review, about 15 clients **O** ([repo](https://github.com/obra/superpowers)) | Instruction-based **O** | Widely used |
| Omnigent | **2 and 4:** wraps the native Claude and Codex CLIs; policies; cross-vendor review of each diff **O** ([repo](https://github.com/omnigent-ai/omnigent)) | No standards delivery; needs tmux | Alpha, v0.24.0, Dec 2026 |
| Conductor, Claude Squad, Vibe Kanban | 2: parallel sessions in worktrees **O** | No standards or gates | Mixed |
| GitHub Agent HQ | 2: runs Claude and Codex in GitHub with admin rules **O** ([blog](https://github.blog/news-insights/product-news/pick-your-agent-use-claude-and-codex-on-agent-hq/)) | Cloud agents, not the local terminal | Preview, Feb 2026 |
| Graphite, CodeRabbit | 2: review, stacked pull requests, merge queue **O** | Review only | GA |
| Factory, Amp, Devin, OpenHands | Their own agents, reading AGENTS.md **O** | Replace the clients rather than wrap them | GA |

A later check, on the same day and with no sources kept (**O**), found more native Claude Code features that overlap TJentic's plans: mods that draw panes, bands and status lines; `claude plugin details`; `claude agents`, a view of background sessions; cross-session messaging; and dynamic workflows. Codex's app-server can change model and effort per turn.

## 2. The closest match

No single product. The nearest is a stack of four **I**: APM for standards, Omnigent for wrapping both clients, Superpowers or Spec Kit for the design-first workflow, and Claude Ship for review and merge. None refuses a delegation without a lane across both clients.

## 3. Verdict

Two points here argue against decisions Tommy made, and change neither. The [vision](https://github.com/tjentic/tjentic/blob/33a7f20e5dc1b5f57b895342a7333a26d16b955d/VISION.md#3-principles) rules out control through hooks, and [core decision D5](../../designs/core.md#decisions-before-building) puts TJ's own Claude view inside the core.

**For it:** an instruction only asks an agent to behave; code holds every time. Almost every competitor delivers instructions, and the vendors' own enforcement stops at their own client. Pinned, per-repository, cross-client standards with refusals in code are a real gap **I**.

**Against it:**

- **The vendors are absorbing the outer layers:** per-repository pinned plugins with reload are native in Claude Code; Codex has repository marketplaces; Anthropic launched review, fix and approve in November 2026 **O**. Expect model routing to become native within about a year **I**.
- **Wrapping two clients you don't control is the costliest part:** the core design pins Claude's stream types and uses Codex's experimental API, and both clients ship almost weekly **I**.
- **The no-hooks principle forces rebuilding parts of Claude.** Claude Code now offers supported extension points (hooks, managed and parent settings, self-reloading plugins, channels, the Agent SDK's permission callback): vendor contracts, not workarounds **O**.
- **The cost shows:** the core is still in step 2, and none of the client drivers (steps 3, 6, 7 and 9) exists yet **O**.

**What is genuinely TJentic's:** refusals in code that work the same in both clients; one pin source with drift checks.

## 4. The narrow core

1. **A standards resolver,** not marketplace infrastructure. Try APM first; contribute what it lacks, or build a thin resolver that writes each client's own files and checks the pins.
2. **One policy engine with two thin adapters:** lane to model and effort, refusal without a lane. Codex through its app-server; Claude through headless mode or the SDK's permission callback. Reopening the no-hooks principle, to weigh Claude's official hooks and parent settings before rebuilding its interface, would be Tommy's decision **I**.
3. **Gates at the pull request, as GitHub required checks:** standards checked, merge grant present. They work with any client and without TJ running; GitHub's auto-merge does the merging.
4. **Defer or drop:** TJ's own Claude view (step 9, against D5), relaying Codex's terminal, opening tabs, and a review bot of its own.

The follow-up, checking each planned capability against what the clients offer, is in the [plan](PLAN.md#core-rebuild).
