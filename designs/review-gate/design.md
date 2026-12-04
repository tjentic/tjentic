# No pull request merges without a TJ review of its exact head

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 2 Dec 2026, with the four questions in [section 9](#9-decided-by-tommy) decided; amendments accepted 3 Dec 2026. The changes made after that during the build, in the change log, are listed in [#189](https://github.com/tjentic/tjentic/pull/189) for Tommy to accept with it, as the design standards' rule of 3 Dec 2026 has it. Requirement 4's change of 3 Dec 2026 was Tommy's own; the decisions that build it, D16 to D19, and the change log's rows from it on, are listed in [#256](https://github.com/tjentic/tjentic/pull/256) for Tommy to accept, except the two newest, which [#270](https://github.com/tjentic/tjentic/pull/270) and [#281](https://github.com/tjentic/tjentic/pull/281) list. |
| Level | Full: it changes what every agent may merge in every tjentic repository (B5) |
| Requirements | [The requirements](requirements.md), which mirror [#187](https://github.com/tjentic/tjentic/issues/187), accepted by Tommy on 2 Dec 2026. This page links them and doesn't repeat them. |
| Item | [#187](https://github.com/tjentic/tjentic/issues/187) |
| Replaced by | Core step 3's [reviewed before ready](../core.md#63-step-3-codex-driver-and-relay) case, whose open points are in [#40](https://github.com/tjentic/tjentic/issues/40) |
| Scope | The Rust core in `tj/`, as `tj-listener review`; a pass-through `tj review` in the Python launcher, which runs every command until [core step 8](../core.md#68-step-8-cutover-to-one-tj); `scripts/verify_rulesets.py`; each public tjentic repository's `main` ruleset; the Renovate preset |
| Code read | `main` at `8a191a1`, 2 Dec 2026 |

### In 30 seconds

- `tj review <PR>` fetches only the pull request's head and its base branch's head from GitHub into a new, empty repository, checks the head out there, detached, and removes it afterwards. A review pass can see that and nothing else on this machine: Claude reads only that repository and has no shell. Codex can't be confined that way yet, so `tj review` refuses Codex.
- It runs two headless passes of Claude, on lane L4. The client's built-in reviewer goes first. Then a second pass applies the repository's selected conventions, and any review procedure its `.tjentic/config.toml` names, such as `review = "dev:review"`. It returns the findings as JSON in a fixed schema.
- TJ posts one comment naming the head and the range, then sets the `review` commit status on that head. The status is `success` only when no finding is serious: one rated `CRITICAL` or `HIGH`, or one that could expose a secret, credential or private file. A crash, a timeout or unreadable output sets `error`, which blocks the merge just like `failure`.
- Every public tjentic repository's `main` ruleset requires `review`. The Renovate app (ID 2740) bypasses it for pull requests, and Renovate then automerges only its pin group. The rulesets change only once `tj review` is released.
- The limit until TJ has its own GitHub App: the gate stops mistakes, not forgery. TJ sets `review` with your `gh` login, which an agent's shell also holds. The App is the [next step](#7-delivery).

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| `tj review`: the range, the checkout, the selection and conventions at the head, both reviewer passes, the verdict, the comment and the status, and filing the findings outside the change, best effort | Marking pull requests ready, TJ's merge tool and `tj approve`, which belong to [core step 3](../core.md#63-step-3-codex-driver-and-relay) | `gh` as you: the pull request, its comments and commit statuses, and the issues it files |
| The required `review` status and the Renovate bypass in each public repository's `main` ruleset, and the "Rulesets hold" check that keeps them there | `tjshell` and `voice`, which are private and can't have rulesets on the free plan (403, 2 Dec 2026) | `git`, to fetch from the repository's canonical URL |
| Renovate automerging only its pin group | Changing what `dev:review` and `dev:review-findings` say, a dev-standards pull request after this one is built ([decision 3](#9-decided-by-tommy)) | `claude -p` |
| | Reviewing with Codex, until it can be confined to the review's repository ([2.2](#22-the-reviewer)) | Azure Boards' REST API, with your Azure CLI token or `AZURE_DEVOPS_EXT_PAT`, when the base's `.tjentic/tracker.toml` selects it |
| | Reviewing again only what changed since the last review: [requirement 1](https://github.com/tjentic/tjentic/issues/187) rules that out | The plugin copies `tj plugins update` installs, checked against the marketplace's pins |

---

## 2. The plan

```mermaid
sequenceDiagram
    participant A as Agent or you
    participant T as tj review
    participant G as GitHub (your gh)
    participant C as Client, headless
    participant K as Tracker the base selects
    A->>T: tj review 190
    T->>G: read PR: base, head, repository
    T->>T: fetch base and head into a new repository, merge base, diff
    T->>T: selection and conventions at head, checked against pins
    T->>G: status review = pending on head
    T->>C: pass 1, built-in reviewer on base..head
    T->>C: pass 2, conventions and rating, JSON schema
    T->>K: file each finding outside the change, or link its open item, best effort
    T->>G: one comment: head, range, findings
    T->>G: status review = success, failure or error on head
    T->>T: remove the repository
```

### 2.1 The range and the checkout

- `tj review` takes a pull request as `N`, `#N`, `owner/repo#N` or a URL. `N` and `#N` name a pull request of the clone's own repository. Through your own `gh`, GitHub's REST API returns the pull request's repository, its head and its base branch, whose tip TJ then reads from the branch itself ([D12](#3-decisions)), and the clone's own repository, after any rename. It runs from any folder of a clone of that repository, because the launcher checks the plugin installs there. In another folder it refuses, naming the repository.
- TJ makes a new, empty repository under `tjentic/reviews/<id>/` in your cache folder, with no template. It reads `refs/pull/N/head` with `git ls-remote` and refuses the run when it isn't the head GitHub reported. It then fetches exactly that head and the base branch's head by commit ID from `https://github.com/<owner>/<repo>.git`, never from a remote's name, because a clone's `origin` can be stale, as this one's is. The fetch writes no tags and no `FETCH_HEAD`, so the repository has no refs at all. It works out the merge base with `git merge-base`. The range is `<merge base>..<head>`, as full commit IDs.
- TJ checks the head out, detached, and writes the range's diff to `.git/tj-review.diff`, where the reviewer reads it. The diff reads attributes from the merge base (`git --attr-source`, Git 2.41 or newer) and never from your own or the system's attributes file, and includes every submodule (`--ignore-submodules=none`), so neither a `.gitattributes` or `.gitmodules` the pull request adds nor your settings can mark its change binary or hide a submodule bump. A file Git still shows as binary, such as a text file with a NUL byte, has no content in the diff, and Claude's Read refuses many binary files outright. So TJ writes each one the head holds out as text under `.git/tj-binary/`, invalid UTF-8 as U+FFFD and each control byte other than a line break or tab as an escape, so a NUL shows as `\u{0}`, a run of more than eight of one as its escape and count, such as `\u{0}×4096`, and each line over 2,000 characters broken where `⏎` ends it, so the reviewer's Read can take it in parts. The brief names each file's rendering for the reviewer to read and review as what it is. TJ reads each file by its object in `git diff --raw`, so a name that isn't UTF-8 is rendered too. One over 256 KiB isn't rendered and counts as unread, which ends the review in `error`; that includes a large file the base's attributes mark binary, such as a lockfile marked `-diff`. One whose content the merge base already holds, as a moved or copied file's, needs no rendering: the brief names the base's file it matches, and TJ never counts it as unread, since the diff's line for it is its whole change. The reviewer may Read an image directly. A pull request whose base branch already holds its head changes nothing, so TJ refuses it before `pending` instead of passing an empty review. The whole folder is removed when the review ends, whatever its result. After each pass TJ checks that the checkout is still at the head and that its `git status`, ignored files included, is what it was straight after checkout. If not, the review is `error`. That catches a reviewer that wrote to the tree, as the dev plugin's `codex_review.py` already checks.
- Every git command that touches the checkout (the checkout, the changed paths, the diff, the binary files' renderings and the status) sets `core.hooksPath` to an empty folder and `core.fsmonitor` off, and skips your global, system and environment git settings, so no hook, file monitor or filter of yours, such as Git LFS's, runs with the pull request's files. Every git command there, and each pass, also drops the variables that point git at another repository, index, object store or history (`GIT_INDEX_FILE`, `GIT_ALTERNATE_OBJECT_DIRECTORIES` and the rest of `git rev-parse --local-env-vars`), which a hook can export: with them, the checkout would write your index or see your objects (found by the final `dev:review` of #189). The fetch keeps your settings for your credentials and address rewrites. Reading the base's `.tjentic/config.toml` reads objects only (`ls-tree`, `cat-file`), which run no hook or filter. The changed paths come from `git --attr-source <merge base> diff --numstat`, run isolated as the diff is, so both show the same files as binary.
- TJ checks the range itself, because the reviewers don't. Given a base of forty zeros, Claude's `/code-review` still reported `success` and reviewed something (2 Dec 2026).

### 2.2 The reviewer

A review pass can see the pull request's base and head and nothing else on this machine. That is the boundary, and each client either meets it or isn't used.

| | Claude Code (2.1.334) |
| --- | --- |
| Pass 1, built in | `claude -p '/code-review <effort> <base>..<head>' --output-format json --no-session-persistence --strict-mcp-config --setting-sources '' --settings '{"disableAllHooks":true,"autoMemoryEnabled":false}' --tools Read,Grep,Glob --model <m> --effort <e> --permission-mode dontAsk`. The prompt adds that there is no shell and that the diff is in `.git/tj-review.diff`. TJ takes the result as the built-in review only when it reports `"local_command": "code_review"`, so a Claude that answered the prompt as ordinary text fails the pass. |
| What came back on a test repository | `"local_command": "code_review"` and a JSON array of `file`, `line`, `summary`, `failure_scenario` and `severity` (`important` or `nit`). It took 12 to 15 s. Without a shell it read the diff file and the changed files instead, and found the same defect. |
| Pass 2, conventions and rating | `claude -p <prompt> --json-schema <schema> --output-format json`, with the same isolation flags and tools. Its `structured_output` held the findings. It took 19 s. |

- **No shell, and only this repository.** `--tools` lists the only tools Claude has: Read, Grep and Glob. Nothing runs a command or reaches the network, and a tool a later Claude adds, such as its PowerShell tool on Windows, isn't available. Both passes worked with only those tools (tested 2 Dec 2026). In `dontAsk` mode it reads inside its working folder, the review's repository, without a rule, and is refused outside it, a symbolic link's target included (tested 2 Dec 2026). TJ puts the diff and the changed paths in front of it, so the built-in reviewer needs no git. An earlier build allowed read-only git commands and refused their dangerous options one by one; the reviews of [#189](https://github.com/tjentic/tjentic/pull/189) kept finding another option that reads or writes any file (`--output`, `--no-index`, `-O`, `-X`, a path outside the checkout). A list of refusals can't be shown complete, so the shell went.
- **Nothing of your clone.** The repository holds the two fetched commits and their history and nothing else: none of your branches, stashes, work in progress or remotes.
- **No file mentions.** Claude attaches the file that `@path` names in its prompt, wherever it is and outside its tools' confinement (tested 3 Dec 2026). The brief carries the pull request's paths and the built-in reviewer's output, which the pull request can steer, and conventions whose text has mentions such as `--author @me`, which would attach a file the pull request names `me`. TJ shows each `@` in all of them as a full-width `＠`, which attaches nothing, and the checkout holds no symbolic links: `core.symlinks` is off, so one the pull request commits is a plain file holding its target.
- **No program of the pull request's.** A pass runs in the checkout, so a relative entry in your `PATH`, such as `node_modules/.bin`, would find a `claude` the pull request commits. TJ drops relative entries from a pass's `PATH`.
- **Nothing of your profile, as far as Claude allows.** Claude puts the checkout's Git identity and its auto-memory instructions, which name a folder in your Claude profile, into a pass's context (tested 3 Dec 2026). The checkout sets an empty `user.name` and `user.email`, and `autoMemoryEnabled` is off, so neither reaches it. Claude also puts the signed-in account's email there, and offers no way to turn that off; the [plan](../../plans/migration/PLAN.md) records the gap.
- **Codex is refused.** `codex -s read-only` reads any file your account can, even with no sandbox permissions granted (tested with codex-cli 0.172, 2 Dec 2026), and it needs its own sign-in file. So `tj review --host codex` refuses before it sets any status, and the [plan](../../plans/migration/PLAN.md) records the gap. It ends when Codex can run with reads confined to one folder, or when TJ runs the reviewer in its own sandbox.
- **Which client.** Inside a session, `tj review` uses that session's client, which `Host.current` already identifies. From a shell, it needs `--host claude`, as `tj plugins` does. Guessing would review with a client you didn't choose.
- **Model and effort.** A review is ordinary review: lane L4, fixed, with no flag to change it. TJ maps L4 with the Rust core's lane ladder, as `tj-listener lanes` prints it: Claude Sonnet at `high`, unless the `[lanes]` table of your `tjentic/config.toml` changes it. An effort `/code-review` doesn't take as its level (`low`, `medium`, `high`, `xhigh` or `max`) is refused before `pending`: `ultra` is a review in the cloud, and another word would be read as the range. A pass runs without the variables that can override `--model` and `--effort`, such as `ANTHROPIC_MODEL`, each model family's default such as `ANTHROPIC_DEFAULT_FABLE_MODEL`, and `CLAUDE_CODE_EFFORT_LEVEL`, so the comment names what ran. The agent never picks a model.
- **Neither your profile nor the pull request's settings.** Claude loads no settings at all (`--setting-sources ''`) and starts no MCP server, not even yours (`--strict-mcp-config`): the head's `.claude/settings.json` is the pull request's, and it can allow tools or turn on MCP servers. Claude then doesn't load the head's `CLAUDE.md` either; it reads the head's instruction files as part of the change. The build first loaded the project's settings, as this section proposed; the review of [#189](https://github.com/tjentic/tjentic/pull/189) found that the pull request controls them.
- **No real TJ state, and no GitHub or Azure DevOps token.** TJ starts each pass with the parent session's identity variables and `GH_TOKEN`, `GITHUB_TOKEN`, their Enterprise forms and `AZURE_DEVOPS_EXT_PAT`, which TJ files with, removed, as `Host.child_environment` does for the session's. `XDG_STATE_HOME` (`LOCALAPPDATA` on Windows) points at the review's own folder, so a `tj` the reviewer runs finds no database. The client keeps no transcript.
- **The command block.** A Claude session that `tj claude` launches refuses `gh api` calls on commit statuses, through `--disallowedTools 'Bash(gh api *statuses*)'`. In a test on 2 Dec 2026 that rule refused the call and still allowed other `gh api` calls. Codex can refuse a command by its argument prefix through its execpolicy rules, but TJ loads no such rule into Codex sessions yet, and the [plan](../../plans/migration/PLAN.md) records that gap.
- **Standard input.** Pass 1 gets its prompt as an argument, with standard input closed. Pass 2 gets its brief on standard input, which is then closed.
- **Stopping.** Ctrl-C, `SIGTERM` and `SIGHUP` set a flag that the fetch, the `gh` reads before `pending` and each pass check every 100 ms; the child is killed and the review ends. The status calls themselves are bounded by one minute and not interrupted, so a stopped review still replaces `pending` with `error`. A stop once both passes have finished only stops the filing, and the review reports its findings ([D19](#3-decisions)).
- **Deadline.** Each pass gets 30 minutes. At the deadline TJ kills the pass's process group, and the review is `error`.
- **A pass that ends.** On Linux TJ kills what the client left in its process group before it reaps the client, so the group's ID can't yet belong to another process. A pass that exits 0 while something keeps its output open past 10 seconds is lost, not read as empty. A failed pass's reason, which only your terminal prints, is the client's own result, a JSON object on standard output as Claude prints its error, before a warning on standard error; the comment and the status say only how the client ended.

### 2.3 Selection, conventions and the procedure

Which plugins apply, and where their files are, comes from the Python launcher until step 2h; the Rust core reads the files:

| Option | Chosen | Why |
| --- | --- | --- |
| The launcher's `session_selection`, `Catalog.resolved`, `published_tree` and `PackageTree.verify`, passed to Rust as each plugin's checked install | Yes, until [step 2h](../core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions) | They are TJ's own rule for what a session loads: the default branch's selection plus what the checked-out branch adds, so a pull request can't drop a plugin to escape its rules. The launcher checks the clone you run `tj review` in, not the head, so a plugin the pull request adds applies only when you run it from that branch; step 2h, which reads the selection in the Rust core, can read it at the head. They also check that each installed copy matches the marketplace's pin, as `tj claude` does at launch. The Rust core has no install check, and step 2h replaces installs with the trees it downloads. |
| Rust step 2c, `revisions::Folder::conventions` | Its reader, on the installed copies | It reads a tree that is already on disk, and nothing puts one at `<plugin>/<commit>/` until step 2h. Reading a copy where the launcher found it uses the same reader and rule. |
| The dev plugin's `scripts/conventions.py` | No | It is a publisher's script, run from whatever version is installed. It doesn't check pins and reads only the checkout's own settings. [Requirement 7](https://github.com/tjentic/tjentic/issues/187) puts this step in TJ. |

From each selected plugin's checked copy, the Rust core reads every `skills/conventions/*/SKILL.md` with step 2c's reader, which drops the frontmatter and tags each as `<convention name="<plugin>:<name>">`. A copy that's missing, behind its pin or unreadable makes TJ refuse before it sets any status, and the message names `tj plugins update --host <client>`.

The procedure is the task skill that pass 2 follows, such as `dev:review`. TJ reads its `SKILL.md` from the same checked copy and puts it in pass 2's prompt. It says that TJ has already run the native reviewer and resolved the conventions, so the reviewer must not run them again. The repository chooses it in `.tjentic/config.toml`, which TJ reads at the base branch's head, so a pull request can't loosen its own review:

```toml
review = "dev:review"
review-documents = "documentation:review"
```

- `review` names the procedure for every pull request. `review-documents` names the one for a documentation-only change, where every changed path ends in `.md`, and falls back to `review`.
- Each value is `<plugin>:<skill>`. The plugin must be selected, and its copy must hold exactly one `skills/*/<skill>/SKILL.md`. Otherwise TJ refuses before it sets any status.
- With neither line, pass 2 applies the selected conventions with TJ's own instructions and no procedure.

Pass 2 always runs. In a repository with no selection, it only rates and structures pass 1's findings, so every repository gets the same schema and the same verdict rule.

Pass 2's brief ends with TJ's settled decisions, D10 to D14 in [section 3](#3-decisions), each with its reason, so the reviewer doesn't report how TJ's review works as a finding in the change. The list is `SETTLED`, beside `Brief` in `headless::claude`, and changes in the same pull request as the decision it states.

### 2.4 The verdict

Pass 2 returns this shape. It is TJ's, whatever the client, and every property is listed in `required`, as Codex's `--output-schema` needs:

| Field | Values |
| --- | --- |
| `findings[]` | `file`, never blank (a finding about the whole change names the changed path it most concerns), `line` (or null), `kind`, `severity`, `convention` (one the review applies, by its tag's name, or null), `summary`, never blank, `consequence`, `native` (the pass 1 finding it keeps, or null), `scope` and `exposes`. Numbers are at least 0 and fit TJ's `u32`, so the client refuses what TJ couldn't read; Claude kept to that when asked for a blank file and line -1 (3 Dec 2026). |
| `kind` | `defect`, `standards` or `preference`. A `standards` finding that names no convention breaks no rule the review applies, so TJ counts it as a `preference`. |
| `severity` | `CRITICAL`, `HIGH`, `MEDIUM` or `LOW`, as `dev:review` defines them. A pass 1 finding rated important that pass 2 keeps is at least `HIGH`. |
| `scope` | `change` when the pull request's own change brings the problem or makes it worse, `outside` when it was there before and the change doesn't worsen it, as `dev:review` says |
| `exposes` | Whether the finding could expose a secret, credential or private file |
| `dismissed[]` | A pass 1 finding pass 2 dropped, with the reason |
| `gaps[]` | What the reviewer couldn't check, such as tests it couldn't run |
| `unread[]` | The diff file and each changed file the reviewer couldn't read in full, for any reason; empty only when it read them all |

- **Blocking.** A serious finding blocks: any finding rated `CRITICAL` or `HIGH`, whatever its kind, or any finding that `exposes` something. That is [requirement 4](requirements.md)'s rule as Tommy changed it on 3 Dec 2026 ([D16](#3-decisions)).
- **The rest.** A finding that doesn't block is either the author's to fix in this pull request (`scope: change`) or TJ's to file (`outside`). The comment marks each "fix in this PR" or "filed as" its issue. The author fixes the first kind before merging, and the next review at the new head confirms the fix: TJ can't, since a status belongs to one head and the reviewer judges afresh at each.
- **Filing.** Before posting the comment, TJ files the `outside` findings that don't block, one item for each file and rule, through the item service `tj item create` uses ([D17](#3-decisions)). A blocking finding is never filed: it blocks until it is fixed, and one that exposes something mustn't go into a public issue. Each item's description ends with a marker word made from the pull request, the finding's file and its convention, if it names one. Findings of one review on one file and rule are filed together, as one item that describes each. Before filing, TJ looks for an open item holding that marker, and links that item instead of filing another ([D18](#3-decisions)). An item TJ recorded for the same text that the search no longer finds open gets a successor, which links it. TJ asks the tracker nothing until a review has something to file: whether a repository has Issues on and whether the tracker takes TJ's items are checked then, after `pending`. A stop during a request keeps the item it filed: the request that creates an item always finishes. Each other `gh` request, and a wait for another review's turn to file or for another item request, stops at a Ctrl-C; an Azure Boards request and the Azure CLI's token run to their own limits. The comment names every item filed in one line before its tables, so a comment cut for length still names them. An item's title is one line, with the folders the comment hides hidden, control characters dropped and `@` replaced. Its description describes every finding within GitHub's limit of 65,536 characters, each summary and consequence on one line of at most 2,000 characters, as in the comment: the longest are cut further only as far as that limit needs, after the folders are hidden and before the text is shown as code, and only a group too large for even each finding's place leaves out whole findings, saying how many.
- **When filing stops.** Filing is best effort and never decides the review's result ([D19](#3-decisions)). A finding that can't be filed stops the filing, and so do nowhere to file and a Ctrl-C, which keeps any item its request filed. The comment says why before its tables, so a cut comment keeps it, in TJ's own words: the error behind it, which can name your account or your machine's settings, goes to your terminal only. It names the items already filed, and marks each finding left "outside this change, not filed: <reason>". Once the cause is gone, the next review files it. A stop after the last item is filed leaves nothing unfiled and says nothing. A review that didn't read the whole change files nothing, and marks its outside findings the same way.
- **Fail closed.** The review is `error` when either pass exits non-zero or times out, when Claude's result isn't `subtype: success` or has `is_error`, when pass 1 prints nothing, when pass 2's output doesn't parse into the shape above, when `unread` names anything, or when the checkout moved or its `git status`, ignored files included, differs from the status straight after checkout (line endings or a filter can show files changed before any pass runs). TJ parses the shape into its wire types and refuses any field that is missing, unknown or of the wrong type, and any kind, severity or convention the schema doesn't list. Clients have changed their review output before, so TJ never trusts that one did what it was asked.
- **Unread is no review.** A review that didn't read the whole change, the diff and every changed file, is no whole-PR review at the exact head ([requirement 1](https://github.com/tjentic/tjentic/issues/187)), so any path in `unread` sets `error`, whatever the findings. TJ can't see which files a pass read, so the reviewer reports it in a required field rather than in free text.
- `gaps` and `dismissed` never block on their own, but the comment shows both, with pass 1's raw output in a collapsed block, so a reader can see what pass 2 dropped.

### 2.5 The comment and the status

- **Comment, then status.** TJ posts the comment, then sets the status with `gh api repos/O/R/statuses/<head> -f context=review`. Its `target_url` is the comment's `html_url`, so the merge box links to the findings. A verdict is never set without its comment: if either call fails, TJ tries once more to set `error`, and if GitHub refuses that too, `pending` stays, which blocks the merge as well. An earlier build set the status first; when GitHub was down, the comment and the `error` that followed it both failed and left the verdict with no comment (found by the dogfood review of #189). The description stays within GitHub's 140 characters:

| State | When | Description |
| --- | --- | --- |
| `pending` | After the selection is checked, before pass 1 | `TJ is reviewing a1b2c3d..e4f5a6b with claude` |
| `success` | No blocking finding | `No blocking findings in a1b2c3d..e4f5a6b: 2 to fix in this PR, 1 filed` |
| `failure` | One or more blocking findings | `3 blocking findings in a1b2c3d..e4f5a6b: 2 defects, 1 standards finding` |
| `error` | Section 2.4's fail-closed cases, an `unread` path among them, or the comment couldn't be posted | `Review did not finish: <reason>`, cut to fit. The reason says only what failed, such as `could not check the checkout`: the errors behind it can hold a client's or Git's output and local paths, so only your terminal prints them. |

- **Comment.** TJ posts one comment per run with `gh api repos/O/R/issues/N/comments`. It names the head and the range in full, the client, the model and effort, the procedure, each plugin with its pinned commit, and any selected plugin of another marketplace, which TJ doesn't read yet, whether or not the review finished. Then it lists the blocking findings, the rest, the dismissed ones, any path not read in full, the gaps and pass 1's raw output. An earlier comment is never edited: each one records the head it reviewed.
- **No local path.** The comment and the status are public, and the reviewer or an error can name a local path, which shows your user name and folders. TJ posts `<checkout>`, `<review folder>` and `~` in place of the checkout, the review's folder and your home folder, in each piece of text before it's cut to fit, so a cut can't leave part of a path (found by the final `dev:review` of #189).
- **Reviewer text is inert.** The pull request can steer what the reviewer writes, and the comment is posted as you. Each finding, reason and gap is one line in a code span, fenced with more backticks than it holds, so nothing in it mentions, links, embeds, renders HTML or autolinks an issue (`#12`, `GH-12`) or a commit. Pass 1's output is in a code block whose fence is longer than any backtick run inside.

- A status belongs to one commit, so a new push leaves the new head with no `review` status, and the ruleset blocks the merge ([requirement 4](https://github.com/tjentic/tjentic/issues/187)). A `pending` left by a killed `tj` blocks too.
- `tj review` exits 0 for `success`, 1 for `failure` and 2 for `error`, and prints the verdict and the comment's URL. A refusal before any status also exits 2, with the message, so 1 always means a finding blocks the merge. `SIGTERM` and `SIGHUP` stop a review as Ctrl-C does (`ctrlc`'s `termination` feature).

### 2.6 The rulesets and Renovate

- **Which repositories.** On 2 Dec 2026, `gh repo list tjentic` showed 17 public repositories, each with one active `main` ruleset and no bypass actors in any of them. The private `tjshell` and `voice` can't have rulesets on the free plan.
- **The change, per repository.** Add `{"context": "review"}` to `required_status_checks`. Add the bypass actor `{"actor_id": 2740, "actor_type": "Integration", "bypass_mode": "pull_request"}`. `gh api /apps/renovate` gives ID 2740 for Mend's Renovate app, which authors and merges the pin pull requests (`marketplace` #20 and #21). `pull_request` limits the bypass to merging pull requests, so Renovate still can't push to `main`. The [rulesets API](https://docs.github.com/en/rest/repos/rules?apiVersion=2022-11-28) lists `Integration` as a bypass actor type.
- **Pin-only.** A bypass applies to an actor, not to a pull request's content, and today's preset automerges every Renovate update (`"automerge": true` in `renovate-config/default.json`). So the preset changes first: automerge stays on only for the "tjentic publisher pins" group. Renovate's other pull requests then need `tj review` like any other. `marketplace` sets `"platformAutomerge": true`, so GitHub's own auto-merge would wait for a `review` that never comes. It moves to Renovate's API merge, `false`, like the preset.
- **The check that keeps it.** `scripts/verify_rulesets.py` ("Rulesets hold") also requires `review` and exactly that bypass in every public repository. It leaves `review` out of its rule that a required check must have run on the latest merged pull request, because a Renovate merge has no `review` status. GitHub shows a ruleset's bypass actors only to a token that can administer the repository, so CI's `GITHUB_TOKEN` checks the rest and prints a notice, and an administrator's run checks the bypass too. **The gap:** CI can't see a bypass someone adds, until a token that can read it is available to the job.

---

## 3. Decisions

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| D1 | Where the reviewer runs | A new repository holding only the fetched base and head, checked out at the head, removed afterwards. The plugin installs are still checked in your clone. | A linked worktree of your clone, the first build: the reviewer could read your branches, stashes and work in progress through the shared objects, and git ran your clone's hooks. The caller's folder: that is how [#184](https://github.com/tjentic/tjentic/pull/184)'s review went wrong. |
| D2 | The built-in reviewer | `claude -p '/code-review …'` with no shell, given the diff | Claude's `--safe-mode`: its help says it drops `CLAUDE.md`, and it dropped a `--plugin-dir` plugin when tried. Read-only git with a list of refused options: each review found another option that reaches outside the checkout. `codex exec review`: its read-only sandbox reads any file (2.2). |
| D3 | How findings become structured | A second pass of the same client, with TJ's JSON schema | Parsing Codex's `[P1]` text: undocumented, and it changes with Codex. Using Claude's array alone: it covers one client, has no rating and no conventions. |
| D4 | Conventions | The launcher's selection and pin checks, read by the Rust 2c reader (2.3) | `conventions.py`, as 2.3 says |
| D9 | Where the code lives | The Rust core, as `tj-listener review`, with `tj review` a pass-through ([section 8](#8-where-the-code-lives)) | The Python launcher, where the first build put it: Tommy's rule puts new code in the Rust core (2 Dec 2026, [#195](https://github.com/tjentic/tjentic/pull/195)) |
| D5 | The client from a shell | `--host` required | A default would review with a client nobody chose |
| D6 | Lane | L4, fixed | A flag would let the agent being reviewed pick its reviewer's model |
| D7 | A crashed or unreadable review | `error` status, which blocks | No status also blocks, but it says nothing in the merge box |
| D8 | Renovate's exemption | A `pull_request` bypass for app 2740, with automerge limited to the pin group | An exemption by branch name: a ruleset matches only the base branch, never the head |
| D10 | Whether TJ checks pass 2 against pass 1's findings | No: pass 2 is the reviewer, and the comment shows pass 1's output in full beside its result | Counting pass 1's findings against those pass 2 keeps or dismisses: pass 1's output is free text in no fixed shape, so TJ can't count it |
| D11 | The procedure for a Markdown-only change | `review-documents`, as the repository's committed `.tjentic/config.toml` at the base chooses | A rule in TJ about which changes need a full review: the repository decides, and a pull request can't change the base's choice |
| D12 | Which base | The base branch's tip, read from the branch through GitHub's API when the review starts, with its name percent-encoded in the path | The pull request's own `base.sha`: on #189 it stayed on an old commit of `main` after later pushes to the head, so a head that merged `main` since would be reviewed with `main`'s commits. Rereading the tip after the passes: a base that moves during a review changes the merge base, not the head, and the status names the head. |
| D13 | Where the commits come from | `https://github.com/<owner>/<repo>.git`, with your git credential for HTTPS | The clone's remotes, which can be stale or point elsewhere. A clone that only has SSH access needs an HTTPS credential; [the workflow guide](../../docs/workflows/README.md) says so. |
| D14 | Which plugins apply | Those of the `tjentic` marketplace a session in your clone loads, checked by the launcher; the comment names the others as not reviewed against, and a review procedure from one is refused. This holds until [step 2h](../core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions) reads the selection in the Rust core | Reading the selection at the head now: it needs step 2h's trees (2.3) |
| D16 | What blocks | A serious finding: one rated `CRITICAL` or `HIGH`, whatever its kind, a built-in finding rated important among them, since pass 2 rates one it keeps at least `HIGH`, or any finding that could expose a secret, credential or private file. A serious finding blocks whatever its scope. Tommy's rule, 3 Dec 2026, which names the rating alone | A `preference` rated `HIGH` passing, the first build: requirement 4 blocks any finding rated important or `HIGH`. Every defect and standards finding, the first rule: each round of #189 blocked on LOW findings, so a pull request couldn't converge. Letting a serious finding outside the change pass and be filed: the merge would go ahead with it, and an exposure would be published in the issue. |
| D17 | Where a finding outside the change goes | An item in the tracker that `.tjentic/tracker.toml` at the base branch's head selects, the one `tj item create` would use, created through TJ's item service so a retry never creates it twice. A base that selects none files in the pull request's own repository. Where there is nowhere TJ can file, the review files nothing ([D19](#3-decisions)). | The comment alone: nobody tracks it after the merge. The working tree's or the head's `tracker.toml`: the pull request would choose where its findings go, and could send findings quoting a private codebase to a repository it names. |
| D18 | A later review's finding already filed | One item per pull request, file and rule: the marker in the item's description finds the open item you created, which the comment links. The file is as the reviewer named it, with the checkout's folder taken off, and the rule is the convention's full name, `<plugin>:<name>`, or none. The schema lets a finding name only a convention the review applies, and TJ refuses one it doesn't, so a later review names it the same way. TJ lists your open issues and reads their descriptions on GitHub, and asks Azure Boards for the word with a WIQL `CONTAINS WORDS` query that leaves out the work item type's states in the `Completed` and `Removed` categories, whatever a process names them. Only your own items, and reviewer text in an item has each `tjreview` spelled `tj-review`, so neither someone else nor a pull request's steering of the reviewer can plant a marker and have a finding go unfiled. Coordinator's instruction, 3 Dec 2026 | Matching the finding's text: a reviewer words a finding differently each run. GitHub's issue search: it indexes a new issue late, so a review just after another would miss it. Leaving it, the first plan: each review filed again. A closed item isn't matched, so a finding found again after its item was closed gets a new one. |
| D19 | Where filing fails | Filing never changes the status: a finding that doesn't block never blocks the merge. Where TJ can't file, whether the base's selection is unusable (several trackers and no default, creation not allowed, text that isn't valid UTF-8 TOML or a file Git holds as a link), the tracker refuses TJ's items (fields it requires, no credential, a server you haven't approved, Issues turned off) or a request fails, the review files no more, and the comment says why and marks each finding left "not filed". The next review files it, and links any it filed already. A stop while filing stops the filing the same way. Coordinator's decision, 3 Dec 2026 (2.4) | Refusing the review before `pending` when the selection is unusable: every review fails until it is fixed, including the pull request that fixes it, which the base still governs. Setting `error` when filing fails: a finding that doesn't block would block the merge, against requirement 4, on every rerun while the tracker's setup is wrong. Telling a failure on your machine from the base's: each attempt left a case on the wrong side. |
| D15 | Whether a gap blocks | No: a gap in what was checked, such as tests the reviewer couldn't run, shows in the comment and never blocks, as 2.4 says. A gap in what was read is not a gap: an `unread` path sets `error` | Blocking on a gap: every review lists one, such as tests it couldn't run without a shell, so every pull request would block. Letting an unread diff or file pass as a gap: the review would end `success` without having read the change |

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| An agent sets `review` itself with `gh api`, since it acts as you | Accepted until TJ's GitHub App ([decision 2](#9-decided-by-tommy)). The gate stops an agent that never reviewed, or reviewed the wrong folder, as happened on #184. It doesn't stop one that forges the status on purpose. Claude sessions that TJ launches refuse `gh api` calls on statuses; Codex can refuse a command by its argument prefix, but TJ loads no such rule into Codex sessions yet. |
| The rulesets change before `tj review` is installed, and nothing can merge | [Running it](#6-running-it) changes them last, after the installed `tj review` has passed and failed a pull request with Claude, the one client it runs until Codex can be confined |
| Pin pull requests stop moving | The bypass, the preset change and the "Rulesets hold" check (2.6). The first pin pull request after the change is watched until it merges. |
| GitHub's auto-merge doesn't honour the bypass | `marketplace` moves to Renovate's API merge first. Rollout step 5 checks that the first pin pull request merges unattended. |
| The pull request's own settings run code in the review | Claude loads no settings, its hooks are off and it has no shell. Git in the review's repository looks for hooks in an empty folder and runs no file monitor, so a `post-checkout` hook you set for every repository doesn't run the pull request's code (the first build's `git worktree add` ran the clone's hook; found by the built-in review of #189). |
| The pull request's text steers the reviewer to read a secret, which the comment then publishes | The reviewer can read only the review's repository, which holds the pull request's commits and nothing of yours, and it has no shell and no network tool. Codex can't be confined that way, so it is refused (2.2). |
| The clone's own default branch is behind GitHub's | The selection is the launcher's: the clone's default branch plus what its checked-out branch adds. The procedure is read at the base head GitHub reports. When they disagree, the review refuses before any status, saying the procedure's plugin isn't selected; fetching the default branch fixes it. |
| Two findings with one file and rule are different problems | In one review they are filed as one item that describes each. A later review's different finding on that file and rule is linked to the open item: accepted, since the comment shows it beside the item, which names the pull request ([D18](#3-decisions)). |
| An Azure Boards item filed seconds before is missing from the marker search, which reads a search index | Accepted: a rerun at the same head that words the finding the same then takes that item for a closed one and files another, which someone closes. A review takes minutes, so it is rare. |
| Two reviews of one pull request file at once and both file an item | On one machine they take turns to search and file, through a lock file in TJ's state. Reviews on two machines can still each file one: accepted, since someone closes the duplicate. |
| Only the person who filed an item finds it again | Accepted: a colleague's review of the same pull request files its own item, since TJ links only items you created, so nobody can plant a marker ([D18](#3-decisions)). |
| The reviewer rates a serious defect `MEDIUM`, or the pull request steers it to | Accepted: the rating decides what blocks ([D16](#3-decisions)). The comment shows every finding with its severity, marked to fix in the pull request when the change brought it, and the built-in output beside it. |
| Reviewer text in the comment mentions someone or loads an image that carries data away | Reviewer text is a one-line code span, and the built-in output a code block (2.5) |
| A head that someone retargets to another base keeps its status | Accepted until core step 3's merge tool. The comment names the range, so a reader can see it. |
| A large pull request runs past 30 minutes | `error`, saying it timed out. Split the pull request. |
| A review killed outright, by `SIGKILL` or a power cut, leaves its folder under `tjentic/reviews/` in your cache folder | Accepted: Ctrl-C, `SIGTERM` and `SIGHUP` remove it, and nothing else holds it. No later review reads it, so it only takes disk space until you delete it. |
| Model cost | Each review is two L4 passes. Test runs cost $0.04 to $0.13 for each Claude pass. |

---

## 5. The tests

Integration tests in `tj/tests/it/review.rs` use a fake `gh` and `claude` on `PATH` (Rust programs in `tj/tests/it/fixtures/`, compiled by the test as the existing `gh` fake is) and a local bare repository standing in for GitHub. Unit tests sit beside the code they test. Native tests use the installed `tj` and the real clients on a disposable repository.

| Acceptance case ([#187](https://github.com/tjentic/tjentic/issues/187)) | Passes when | Tier |
| --- | --- | --- |
| A review from a different worktree still reviews the PR's own files | Run from a worktree on another branch, with different files, the fake client records a working folder that is a new repository at the head. It sees the head's files and the diff, the range is the merge base to the head, and the folder is gone afterwards, also after a failed pass. | Unit, and native |
| A pass sees the base and head and nothing else | The pass's arguments list only Read, Grep and Glob, and no rule names Bash or git. The review's repository has no refs, and a commit and a stash made only in your clone are absent from it. A hook or filter in your global git configuration doesn't run. `--host codex` refuses before any status. Claude, run live with the same arguments, is refused a file outside the folder and a symbolic link out of it. | Unit, and native |
| A push after a passing review blocks the merge until `tj review` passes again | The status names the exact head. On a disposable repository with the ruleset, `gh pr merge` is refused after a new push and succeeds after a new `tj review`. | Unit for the status, native for the ruleset |
| A repository selecting no standards gets a native review and a status | With no selection, pass 2's prompt holds no `<convention` tag, and the status is set | Unit |
| A PR in a repository selecting `dev` and `python` is checked against both | Pass 2's prompt holds every convention of both fixture plugins, once, and the `dev:review` procedure. Run on a real tjentic pull request, the comment lists both plugins with their pins. | Unit, and native |
| A Renovate pin PR merges without a review | `verify_rulesets.py`, given each repository's rules, refuses a missing `review` and any other bypass. After the rollout, the next pin pull request merges with no `review` status. | Unit for the script, then watched in rollout step 7 |

Fail-closed cases, unit tests:

- A pass that exits 1 or is killed at a shortened deadline sets `error`, and so does a comment GitHub refuses.
- Claude reporting `is_error` sets `error`.
- Output that is missing a field, or has an unknown one, sets `error`.
- A reviewer that writes a file into the checkout sets `error`.
- A head that differs from GitHub's refuses the run before any status is set.
- A plugin copy that is behind its pin refuses the run before any status is set.
- A `HIGH` or `CRITICAL` finding blocks, whatever its kind, and so does any finding that exposes something. A `MEDIUM` or `LOW` finding passes: one in the change is marked to fix in this PR, and one outside it is filed and named in the comment.
- A finding the tracker refuses is marked not filed, the status follows the findings, and the comment says why and names what was filed.
- A stop while filing leaves the status to the findings and keeps the item its request filed.
- A comment cut for length keeps why TJ filed no more.
- A second review whose finding has the same file and rule links the first review's item and files none.
- A `tracker.toml` in the working tree doesn't change where findings go: the base's does.
- A base selection TJ can't use, an Azure Boards tracker that declares fields, and a repository with Issues off and no selection each file nothing, and the review passes on findings that don't block.
- A later review that names the file by its path in the checkout links the earlier item.
- A marker quoted in another finding's text doesn't make its item found for the first finding.
- Azure Boards leaves out a work item in a state of the `Completed` category, such as a custom `Shipped`.
- An Azure DevOps Server you haven't approved files nothing, and the review goes on.
- A comment cut for length still names the items filed.

---

## 6. Running it

1. Build `tj review` (step 1 below) and merge it once `tj review` has passed its own pull request. On this repository the status isn't required yet.
2. Release: the merge reaches every installed `tj` through its [self-update](../self-update.md). Run the installed `tj review` on a disposable pull request, and watch both a `success` and a `failure` reach GitHub.
3. `renovate-config`: automerge only the pin group. `marketplace`: remove `platformAutomerge`. Each tjentic repository that selects `dev` adds `review = "dev:review"` to its `.tjentic/config.toml`. All are ordinary pull requests.
4. Change the rulesets. `scripts/require_review.py` writes each repository's current ruleset to `~/.cache/tjentic/rulesets/<repo>.json`, then updates it with `gh api -X PUT` as Tommy, a repository admin.
5. Merge the `verify_rulesets.py` change. Its check now passes, because step 4 is done.
6. Check on a disposable pull request in this repository that `gh pr merge` is refused without `review`.
7. Watch the next Renovate pin pull request merge with no review.

Rollback: `scripts/require_review.py --restore` writes back the saved rulesets, and the preset change is reverted. Nothing else is shared state.

---

## 7. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| This design | [#189](https://github.com/tjentic/tjentic/pull/189), `Refs #187` | Accepted 2 Dec 2026 |
| 1. `tj-listener review` and its pass-through `tj review`, the command block on statuses for Claude, the tests and `docs/workflows/README.md` | [#189](https://github.com/tjentic/tjentic/pull/189) | Merged |
| 2. `dev:review` keeps only judgment, and a re-review covers the whole pull request | dev-standards, not opened | After step 1 is released |
| 3. Renovate preset and `marketplace` | [renovate-config#10](https://github.com/tjentic/renovate-config/pull/10), [marketplace#24](https://github.com/tjentic/marketplace/pull/24) | Merged, 3 Dec 2026 |
| 4. `require_review.py`, `verify_rulesets.py` and the ruleset change | [#263](https://github.com/tjentic/tjentic/pull/263) | Merged, and every public repository's ruleset requires `review`, 3 Dec 2026 |
| 5. TJ's own GitHub App sets `review` as a check run, and each ruleset pins it by `integration_id` | Not designed | Next, after step 4 |

---

## 8. Where the code lives

Tommy's rule, 2 Dec 2026 ([#195](https://github.com/tjentic/tjentic/pull/195)): new code goes in the Rust core, and the Python launcher gets only a pass-through that calls it, until core step 8 removes the launcher. The first build of this design was in Python; it moved to Rust in the same pull request.

- **`tj review`, in Python,** parses nothing of its own. It finds the client (`--host` or the session's), runs the launcher's existing plugin check for that client in the clone, and runs `tj-listener review` with the arguments, the client and each checked plugin as `--plugin <identity>=<commit>=<folder>`, the identity being `<plugin>@<marketplace>`. The listener applies the `tjentic` marketplace's plugins and names the others in the comment. That last part is marked as replaced by step 2h, when the Rust core reads its own trees. Python ignores Ctrl-C while the listener runs and hands it a `SIGTERM` or `SIGHUP` it gets, so the listener can stop the reviewer and set `error`; a listener killed outright exits 2.
- **The status block** for Claude stays in the launcher's `tj claude` arguments, as a fix to how it starts sessions.
- **Everything else is `tj-listener review`**, which exits 0, 1 or 2 as [2.5](#25-the-comment-and-the-status) says.

The answers to the [Rust design checklist](https://github.com/tjentic/rust-standards/blob/2b8887b1dc029606cd8202e7a38ba68f13ca46e7/plugins/rust/skills/conventions/design-checklist/SKILL.md):

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package |
| Modules | `domain::review` holds the model: `Candidate`, `Location`, `Finding`, `Scope`, `Filed`, `Dismissal`, `Findings`, `Kind`, `Severity`, `Status`, `Skill`, `Change`, `Procedures`, `Procedure`, `Standards`, `Reviewer` (the client, lane, model and effort), and `Report` with its `Outcome`. `domain::review::ports` holds `Passes`, `Forge`, `Backlog` and `Checkout`; `domain::review::service` holds `review`, the use case from `pending` to the result. `github::pull` adapts `gh` for one pull request: reading it, commenting and setting the status, with the comment's Markdown in `github::pull::comment` and the filing of findings outside the change in `github::pull::filing`; the REST exchange it shares with `github::issues` moves to `github::api`. `headless` adapts the clients' headless modes, one pass under a deadline, with `headless::claude`, which writes pass 2's instructions, `headless::claude::brief::Brief`, and names where the checkout holds the diff. `worktree` gains the changed paths and `worktree::Detached`, the review's repository, which it fetches. `child` gains a wait that stops when asked. `project::review` reads the `review` lines of `.tjentic/config.toml` at a commit, and `project::Destination::select_at` the tracker selection. The item port `Tracker` gains `open_marked`, the open items holding a marker. `revisions` gains `Tree`, one revision's files wherever they are, with its conventions and task skills. `cli::review` is the command. No shared bucket. |
| Visibility | `tj-listener` is a binary with a library, so the library's items the command uses are `pub`, the rest `pub(crate)` or private, as the crate already does |
| Wiring | `cli::review` reads the arguments, the environment and the user's lane ladder, installs the Ctrl-C handler, builds `github::pull::Pull`, the `headless` passes and the `Detached` repository in a scratch folder, and passes them to `service::review`. `main` returns the exit code of the `Status` it set. |
| Values | `Candidate` (merge base and head, each a `forge::Oid`, so a full ID by construction). `Skill` (`<plugin>:<skill>`, `SkillError`). `Finding` and its `Location` refuse a blank summary or file (`Blank`), and the `headless` wire types refuse a rating the schema doesn't list when serde reads them. |
| Entities, aggregates, events | None: a review keeps no record of its own, only the item service's record of each item it files, and nobody reacts to one except GitHub and the tracker |
| State | `Status`: `Pending`, `Success`, `Failure`, `Error`, the commit status states. `service::review` moves `Pending` to one of the other three, and any failure of a pass, the checkout or the reading after `Pending` sets `Error`. Filing never does ([D19](#3-decisions)). |
| Behaviour | `Findings::blocking`, `Findings::file` and `Findings::status`, `Finding::blocks` and `Finding::subject`, `Status::exit_code`, `Candidate::range`, `Change::is_documentation`, `Procedures::for_change`, `Report`'s verdict line, `Finding`'s `Display`, `Brief`'s `Display`, with the newtypes `Quote`, `Spelling` and `Listing` for the pull request's text and paths, the comment's `Details::lines` and `Body::within`, `Pull::title`, an item's title, `Detached::fetch` and `Detached::render`, `Worktree::change`, `ChildExt::output_until`, `Tree::parse` and `Tree::task`. Free functions: `service::review`, which has no single receiver; `project::review::procedures`, which reads one file of a repository at one commit; the command's `scratch`, which makes a folder, and `issues`, which builds a target from a repository and two arguments; and `headless`'s `present`, a serde field reader, and `unreadable`, which maps any error into `PassError`. |
| Ports | `Passes` (Claude now, and Codex once it can be confined, each naming its `Reviewer`), `Forge` (GitHub, an external boundary), `Backlog` (where findings outside the change are filed: `github::pull::filing::Filing`, through the item service and the tracker the base selects) and `Checkout` (the repository on disk, checked after each pass). None exists only to be mocked. The deadline and the interrupt flag are passed in. |
| Wire types | `headless` owns pass 2's JSON (`Returned`, with `deny_unknown_fields` and every field required) and Claude's result (`Outcome`); `github::pull` owns GitHub's pull request, repository and comment replies; `project::review` owns the TOML table. Each converts with `TryFrom` at the edge. No domain type derives serde. The JSON schema handed to the clients, `headless::Schema`, is built for each review beside the wire type, its `convention` limited to the conventions the review applies, and a unit test checks that they agree. |
| Storage | The item service's request records in TJ's state, for each filed finding, so a retry never files it twice |
| Error enums | `SkillError`, `ProceduresError`, `PassError` (would not start, failed, timed out, interrupted, lost, unreadable output), `CheckoutError` (changed, or unreadable), `Unfinished` (a pass or the checkout, either of which ends the review with `error`), `FileError` (interrupted, the tracker refused, or nowhere to file; each stops the filing, and none changes the status), `Blank` (a finding with no file or summary), `ForgeError` (`gh` failed or replied badly), `github::pull::NamedError` and `ReadError`, `FetchError`, `RenderError` (Git couldn't read a file, or a rendering couldn't be written), `revisions::TreeError` (a `--plugin` that isn't `IDENTITY=COMMIT=FOLDER`, names no plugin TJ reads, or has no pin), `headless::UnknownConvention`, `TaskError` (step 2c's `ReadError`, or a procedure that is missing or not unique) and `service::ReviewError` (`Forge` before or after the passes). A pass's error becomes `Error` with a comment; a `Forge` error after `Pending` makes one more attempt at `Error` and is returned. |
| Panics | None beyond `expect` on states the code makes impossible, each with its reason |
| Crates compared | **Stopping a pass and everything it started:** `process-wrap` 11.0 (Nov 2026, 149 dependents; process groups on Unix and job objects on Windows), chosen; `command-group` 5.0 (Nov 2023, 86), which its authors replaced with `process-wrap`; std's `process_group` alone, which can't kill a group or a Windows tree. **Waiting for a pass without reaping it:** `nix` 0.32's `waitid` with `WNOWAIT`, already built for `process-wrap`, chosen; `process-wrap`'s own `try_wait`, which reaps the client before TJ can kill its group; `libc`, whose call is `unsafe`, which the crate forbids. **Ctrl-C:** `ctrlc` 3.5 (Nov 2026, 2,526 dependents, Unix and Windows), chosen; `signal-hook` 0.4 (Oct 2026, 1,492), Unix only. **The cache folder:** `dirs` 7.0 (Sep 2026, 11,543 dependents), chosen; `directories` 6.0 (Jan 2025, 3,299) and `etcetera` 0.11 (Oct 2025, 264). **The scratch folder, removed when dropped:** `tempfile`, already a test dependency. **JSON, TOML, CLI, errors:** the crate's `serde_json`, `toml`, `clap` and `thiserror`. **GitHub:** `gh`, as `github::issues` does. |
| Tests | [Section 5](#5-the-tests): integration tests in `tj/tests/it/review.rs`; unit tests for `Findings`, `Kind`, `Skill`, `Procedures`, `Brief`, `Tree::parse`, the renderings, the comment's escaping, the wire conversion and the stoppable wait beside their code. |
| Toolchain | Three new dependencies, `process-wrap`, `ctrlc` and `dirs`, and `tempfile` moves from the test dependencies. `nix` 0.32, already in the lock through `process-wrap`, becomes a Linux dependency, with only its `process` feature. No change to the edition, the pin, the features or the gate. No `unsafe`. |

The Python part is a pass-through, so most of the [Python design checklist](https://github.com/tjentic/python-standards/blob/583c211b24356017b4750e9fc858f5113a5d4951/plugins/python/skills/conventions/design-checklist/SKILL.md) doesn't apply:

| Decision | Answer |
| --- | --- |
| Distribution and entry point | Unchanged: the `tjentic` distribution and its `tj` script. `tj review` is one more subcommand. |
| Modules and public API | `tjentic.review` holds `add_command` and `run`, which `tjentic.cli` calls with TJ's state and configuration folders, for filing. `standards.verified` now returns each checked plugin's install, so `run` can pass it on. |
| Types, protocols and dependencies | No new type, protocol or dependency. `run` takes the plugin check as a callable, so tests pass a stand-in. |
| Exceptions | `TjenticError` for a missing client; `cli.main` turns it, an `OSError` or Ctrl-C into exit 2 for `review`, keeping 1 for a blocking finding |
| I/O | It starts `tj-listener review`, hands it a `SIGTERM` or `SIGHUP`, including one that comes as it starts, and maps any exit other than 0 or 1 to 2 |
| Tests | `tests/test_review.py`: the arguments passed on, the session's client, the stop forwarding with its start window, and exit 2 for a refusal |

---

## 9. Decided by Tommy

All four were decided on 2 Dec 2026.

- [x] **1. How `tj review` chooses its procedure.** An explicit line in `.tjentic/config.toml`, such as `review = "dev:review"`. With no line, TJ's default applies: the built-in reviewer plus the selected conventions ([2.3](#23-selection-conventions-and-the-procedure)). Detection from the selected plugins was rejected because it can surprise: selecting `dev` for its conventions would change how every pull request is reviewed, and so would a publisher adding a review task.
- [x] **2. What stops an agent from setting `review` itself.** The vision's blanket "TJ never uses a bot identity" is lifted, in a separate pull request. TJ may have its own GitHub App, used only by TJ's code, for checks it has verified, such as `review`, and for approvals Tommy gives with `tj approve`. Agents never hold its key. The gate is built now as designed, with the command block for Claude. The App is the next step ([delivery](#7-delivery)): it posts `review` as a check run, which only an app can create, and each ruleset pins it with `integration_id`, so only the App's result counts. Until then the gate stops mistakes, not forgery. A refusal of `gh api …/statuses` is only a guardrail, since the shell holds your token. A record only TJ's runtime writes can't be forged from a sandbox, but GitHub can't see it, so it can't stop a merge made outside TJ.
- [x] **3. dev-standards.** `dev:review` keeps only judgment, and a re-review always covers the whole pull request. That is a separate dev-standards pull request, after this code is built.
- [x] **4. Renovate's other updates.** Only pin moves bypass the gate. Dependency and lock-file updates wait for `tj review` like any other pull request.

---

## 10. Status and change log

Status: Accepted by Tommy, 2 Dec 2026; amendments accepted 3 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 3 Dec 2026 | From the audit of #189 and #256, the issues filed from their reviews: the brief, its `SETTLED` list and the diff's path move from `domain::review` to `headless::claude`, and the brief's paths are shown as they are, but for `＠` and the characters Rust doesn't print, escaped as `char::escape_debug` does, at most 300 to a list the diff names, with an unread path matched back by its spelling unless it is itself a changed path. A review that didn't finish prints why even when posting its result fails. Pass 1 must report `/code-review` ran. A standards finding with no convention is a preference. A file named only `.md` is documentation. A rendering collapses runs of a control byte and breaks long lines. A pass is killed as a group before it is reaped on Linux, a pass whose output stays open is lost, and a failed pass's reason is the client's result. The comment names the procedure and plugins on every run, and a review that didn't finish posts only what failed. A plugin of another marketplace is named, not refused (2.1, 2.2, 2.3, 2.5, 8) |
| 3 Dec 2026 | #256's severity calibration is withdrawn: Tommy hadn't accepted it, and requirement 4 blocks a finding rated important, `CRITICAL` or `HIGH` (D16). A finding's convention is one the review applies, and the marker uses its full name, or none, so findings of different kinds on one file share an item; items filed before this change aren't matched. A wait for another item request stops at a Ctrl-C, and an item's description keeps within GitHub's limit. From #259 and the audit of #256, decided by Tommy ("Serious only", 3 Dec 2026) (2.4, D16, D18) |
| 3 Dec 2026 | Severity is calibrated: pass 2 names the material impact of each `CRITICAL` or `HIGH` finding in a required `impact` field, one of lost or corrupted data, a security or credential exposure, a wrong merge decision or a broken command for real users, and TJ rates one with none `MEDIUM`. The comment shows the impact. Coordinator's decision for Tommy, 3 Dec 2026, after the dogfood review at b31a012 rated a duplicate issue `HIGH` (2.3, D16). Withdrawn in the row above |
| 3 Dec 2026 | The marker reads U+FF20 in a file's name as `@`, since the brief shows each `@` that way. A stop ends a wait for another review's turn, never a request that creates a GitHub issue, so a stop keeps the issue. The review passes the clock it records requests with. Found by the dogfood review of #256 at b31a012 (2.4) |
| 3 Dec 2026 | Reviews on one machine take turns, through a lock file in TJ's state, to search for an item and file it, so two reviews of one pull request don't both file one. When the comment can't be posted, the terminal names each item filed or linked. Found by the dogfood review of #256 at 423aee4 (2.4) |
| 3 Dec 2026 | The passes no longer get `AZURE_DEVOPS_EXT_PAT`, which filing reads (2.2). A stop before the tracker check asks the tracker nothing, a failed request's error reaches the terminal even when a stop came during it, and an item filed again links the earlier one and says only that the search no longer finds it open. Found by the dogfood review of #256 at 1e40cbe |
| 3 Dec 2026 | Requirement 4 now files one issue for each file and rule rather than each finding, as D18 does. Findings are grouped by the same normalised file and rule as the marker, so one file named two ways is one item. Why filing stopped reaches the terminal even when posting fails, and a filed item says when to close it. Found by the dogfood review of #256 at 9bf0f5c (2.4) |
| 3 Dec 2026 | Findings of one review on one file and rule are filed as one item that describes each, and an item TJ recorded that isn't open is filed again, naming it (2.4, D18). TJ asks the tracker nothing before `pending`, and only when a review has something to file, so there is no tracker request to stop before the review starts; each `gh` request now stops at a Ctrl-C. A stop after the last item leaves nothing unfiled. A finding that blocks by exposing says so first, so a cut keeps it. Found by the dogfood review of #256 at d2338d7 (2.4, 2.5) |
| 3 Dec 2026 | Completing D19: TJ's state that can't record a request, a stop while the tracker is checked, and a stop between the search and the creation no longer reach the result or create an item. The comment gives why filing stopped in TJ's own words; the error behind it, which can name your machine's settings or account, goes to your terminal only. A finding that blocks by exposing says so. Found by the dogfood review of #256 at 69fb7f3 (2.4, 2.5) |
| 3 Dec 2026 | Filing is best effort and never decides the review's result, which comes from the findings' severity and exposure alone: no refusal before `pending` for the tracker settings, and no `error` for a failed or stopped filing. Each unfiled finding is marked "not filed" with its reason, which the comment states before its tables. Decided by the coordinator, after every round of #256 found another case of a filing failure refusing or erroring the review (D19, 2.4, 2.5) |
| 3 Dec 2026 | Filing never changes the status; only a stop sets `error` (D19). A finding rated `HIGH` blocks whatever its kind, as requirement 4 says (D16). The filed count counts items, and why filing stopped is said before the tables. Found by the dogfood review of #256 at 251f4a6 |
| 3 Dec 2026 | A failure on your machine, such as an unapproved server, refuses the review again, and a selected GitHub repository with Issues off is nowhere to file (D19). Reviewer text can't carry a marker, and Azure Boards leaves out finished work items by state category (D18). A stop keeps the item its request filed, and the comment names the filed items before its tables (2.4). Found by the dogfood review of #256 at 8822795 |
| 3 Dec 2026 | Nowhere to file no longer refuses the review: it files nothing (D19). The marker takes the checkout's folder off the file and the plugin off the convention, and matches only your own items (D18). An Azure CLI token is asked for again after four minutes, since the passes can outlast it. Found by the dogfood review of #256 at 01fa19a |
| 3 Dec 2026 | A finding already filed for the pull request on the same file and rule links its open item instead of filing again (D18). The tracker comes from the base's `tracker.toml`, and one that needs fields is refused before `pending` (D17). Filing that stops keeps the findings in the comment, and Ctrl-C stops it. Found by the dogfood review of #256 at 5b6a1c6, and the coordinator |
| 3 Dec 2026 | Requirement 4 changed by Tommy: only a serious finding blocks, one rated `CRITICAL` or `HIGH` or that could expose a secret, credential or private file ([D16](#3-decisions)). Pass 2 also returns each finding's `scope` and `exposes`. A finding in the change is marked to fix in the pull request, and one outside it is filed in the tracker ([D17](#3-decisions)) (2.4, 2.5) |
| 3 Dec 2026 | From the `dev:review` of #189 at 5bfc3fe: the conventions and the procedure show `@` as `＠` too, and the checkout's symbolic links are plain files (2.2) |
| 3 Dec 2026 | From the `dev:review` of #189 at f0f0495: the brief shows each `@` in the pull request's paths and the built-in output as `＠`, since Claude attaches any file an `@` mention names (2.2); a file Git shows as binary is named for the reviewer to read directly, and your own attributes file is off in the checkout (2.1); a pass's `PATH` keeps only absolute entries (2.2); Git 2.41 or newer |
| 3 Dec 2026 | From the dogfood and `dev:review` of #189 at 061945b: the diff takes attributes from the merge base and includes submodules, so a pull request's `.gitattributes` or `.gitmodules` can't hide its change (2.1); a pull request whose base branch already holds its head is refused before `pending`; a deleted file, a rename's old path, a binary file and a submodule are read through the diff, not listed as unread (2.4); the checkout's Git identity is empty and Claude's auto-memory is off, so neither reaches a pass (2.2). Claude still puts the signed-in account's email in a pass's context, which TJ can't turn off |
| 3 Dec 2026 | Each binary file the head holds is rendered as escaped text under `.git/tj-binary/` for the reviewer to read, and one over 256 KiB counts as unread (2.1). Decided by the coordinator after Read refused binary files in the reviews of #189 |
| 3 Dec 2026 | The comment and the status show no local path (2.5), and the changed paths are listed with the diff's isolation (2.1), found by the final `dev:review` of #189 |
| 3 Dec 2026 | A binary file whose content the base holds is named in the brief with the base's file it matches and never counts as unread (2.1), and local folders are hidden before text is cut (2.5). Found by the final `dev:review` of #189 |
| 3 Dec 2026 | A binary file whose content the base holds needs no rendering, and binary files are read by object, so one whose name isn't UTF-8 is rendered too (2.1). A pass runs without the variables that override Claude's model and effort (2.2). Found by the final `dev:review` of #189 |
| 3 Dec 2026 | D15 narrowed: a gap in what was checked never blocks, but the reviewer lists in a required `unread` field anything of the change it couldn't read in full, and any such path sets `error` (2.4). Decided by the coordinator, overriding a dismissal in the dogfood review of #189 |
| 3 Dec 2026 | An effort `/code-review` doesn't take is refused before `pending` (2.2, model and effort), found by the final `dev:review` of #189 |
| 3 Dec 2026 | Amendments accepted by Tommy: the comment before the status (2.5), the base from the base branch's current tip (D12), a gap never blocking (D15) and Codex refused until it can be confined |
| 3 Dec 2026 | The base is the base branch's tip, not the pull request's lagging `base.sha` (D12), found by the final `dev:review` of #189 |
| 2 Dec 2026 | From the final reviews of #189: the comment is posted before the status, reversing an interim order that could leave a verdict with no comment (2.5); both passes read the whole diff in parts; every review git command and pass drops git's repository variables (2.1); Claude gets only Read, Grep and Glob as an allow-list (2.2); a gap never blocks (D15). |
| 2 Dec 2026 | The boundary: a pass sees the pull request's base and head and nothing else. The review runs in a new repository with only those commits, Claude has no shell and gets the diff, Codex is refused until it can be confined, reviewer text is shown as code, and D10 to D14 record the choices the reviews of #189 kept raising. |
| 2 Dec 2026 | Moved to the Rust core before merging, by Tommy's rule ([#195](https://github.com/tjentic/tjentic/pull/195)): [section 8](#8-where-the-code-lives) and D9. The behaviour the Python build settled is kept. |
| 2 Dec 2026 | Built in #189. Claude loads no settings, since the pull request controls the checkout's; any failure after `pending` sets `error`; renames count both paths for the documents-only choice |
| 2 Dec 2026 | Accepted by Tommy, with the four open questions decided as [section 9](#9-decided-by-tommy) records: the `review` lines in `.tjentic/config.toml`, the interim limit and TJ's GitHub App as the next step, the dev-standards change, and pin-only bypass |
| 2 Dec 2026 | Proposed |

</details>

Not verified:

- A ruleset accepting app 2740 as a bypass actor; no ruleset was changed.
- GitHub's auto-merge ignoring a bypass.
- Whether the free plan allows pinning a check's source.
- `tj review` on Windows.
- How either client's built-in reviewer handles a large pull request.

The client commands in [2.2](#22-the-reviewer) were run on 2 Dec 2026 against a two-commit test repository, with Claude Code 2.1.334 and Codex 0.172.0, and Claude without a shell again on the final build. The rulesets, the repositories and the Renovate app were read with `gh api` the same day.

Sources, read 2 Dec 2026: [#187](https://github.com/tjentic/tjentic/issues/187), [#40](https://github.com/tjentic/tjentic/issues/40), [`VISION.md`](../../VISION.md), [`AGENTS.md`](../../AGENTS.md), the [core design](../core.md)'s step 3 and open questions, the [self-update design](../self-update.md), `src/tjentic/` (`cli.py`, `standards.py`, `plugins/`, `hosts/`, `workflows/lanes.py`, `sessions/codex.py`, `tracker.py`), `scripts/verify_rulesets.py`, `tj/src/revisions.rs`, `tj/src/cli/selection.rs`, the dev plugin's `dev:review`, `dev:review-findings`, `scripts/conventions.py` and `codex_review.py`, `renovate-config`'s `default.json`, `marketplace`'s `renovate.json`, GitHub's [rulesets API](https://docs.github.com/en/rest/repos/rules?apiVersion=2022-11-28) and [available rules](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets), and the design plugin's `design:levels`, `design:approach` and `design:write`.
