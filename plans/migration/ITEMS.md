# Tracker item creation

This records how `tj item create` creates a tracker item exactly once, why it is built this way, and what was verified. It continues the [tracker item creation](PLAN.md#tracker-item-creation) row of the migration plan. It started from PR #12's session store at `395dfd3`, was rebased onto PR #12 at `ccd841a`, and followed the handoff in PR #11 at `bccaf42`.

## The operation

A developer in a terminal and an agent in `tj claude` or `tj codex` reach the same operation:

- **Terminal:** `tj item create --title TITLE [--description TEXT | --description-file PATH|-] [--field NAME=VALUE]... [--parent REF] [--tracker NAME]`. It runs in the current directory's project and needs no session.
- **Managed hosts:** the injected `create_item` tool takes `title`, `description`, `fields`, `parent` and `tracker`. It runs in the session's directory and needs no tracker item or session link.

Both call `tj-listener items create`. That command prints JSON with:
- `ref`, the scoped reference (`provider:scope:id`), plus its parts;
- `url`;
- `state`;
- `request`, the request's identity;
- `outcome`, one of:
  - `created`: this call created the item;
  - `recorded`: an earlier call already had;
  - `recovered`: an interrupted attempt created it, as the tracker's own records showed.

It also prints `requested_at`. An identical request (same destination, title, description, fields and parent) returns the item it created earlier as `recorded`, even if that item has since been closed. To file a separate item, change the text.

A failure exits non-zero. Its message says whether anything was created and what to do next. Linking the new item to a session stays a separate step (`tj sessions link`), so either can exist without the other.

### Selecting a tracker

The project chooses in `.tjentic/tracker.toml`, at the root of its Git worktree. A tracker is never inferred from the code host or a remote, so a GitHub-hosted repository can select Azure Boards:

```toml
default = "boards"            # needed only when several trackers are listed

[trackers.issues]
provider = "github"
repository = "paper/widget"
create = "allow"

[trackers.boards]
provider = "azure-devops"
organization = "contoso"
project = "Web"
work_item_type = "Task"
area_path = "Web\\Front"      # optional
create = "allow"

[trackers.boards.fields.attribution]   # a field every new item must supply
field = "Custom.Attribution"
values = ["TechOps", "Product"]        # optional list of accepted values
```

The file cannot change where requests go. Azure Boards is always called at `https://dev.azure.com/{organization}`, because a checked-in URL could send the user's credential to another host. `TJ_AZURE_DEVOPS_URL` in the user's own environment can replace it with an Azure DevOps Services host or a local stand-in, which is how the harness tests it. Self-hosted Azure DevOps Server is not supported yet.

Everything below is reported before any request is recorded or sent:
- a missing file, or one that lists no tracker;
- unknown keys;
- several trackers with no default and no `--tracker`;
- an unknown name;
- a tracker without `create = "allow"`;
- an undeclared field;
- a missing or unaccepted field value;
- a title over the tracker's limit;
- a parent the destination cannot link, or one that does not exist. The adapter reads the parent from the tracker first, so a mistyped parent never leaves an orphaned item.

The one exception is a parent from another provider. TJ Agents folded such a parent into the description; TJentic rejects it, so a link is always a real tracker relation.

## Creating once

The tracker cannot deduplicate for us. Neither GitHub nor Azure Boards accepts a client idempotency key on create. TJentic therefore records each request and establishes an interrupted attempt's outcome from the tracker's records before it sends again.

1. **Identity.** A request's identity is a UUID v5 over the destination and the whole draft: title, description, fields and parent, each length-prefixed. Repeating the same request from the terminal, from either host, or after a restart resolves to the same record. A changed draft is a different request.
2. **Order.** The request is recorded (`requested`) before anything is sent. The attempt time is recorded (`attempted`) before the create call. The returned reference is recorded (`created`) before the parent link. `complete` follows the link. Each step is one SQLite write in `item_requests` (schema 4).
3. **One caller at a time.** Every caller holds an exclusive lock on `workflows.sqlite3.items.lock` from reading the record until it finishes. The operating system releases the lock when a process stops. A second caller with the same request waits, then finds the first caller's result.
4. **Unknown outcome.** Only a reply that may have been lost after reaching the tracker counts as unknown:
   - a 5xx;
   - a timeout;
   - a dropped connection;
   - no response from `gh`.

   The request then stays `attempted`, and the next pass collects candidates from the destination. A candidate has the draft's title, ignoring letter case, and was created between five minutes before the attempt and eight minutes after it (`SKEW` either side of `SETTLE`). Items another request recorded are excluded.
   - **Exactly one exact candidate** (same title, description and fields, and no other parent): recorded as `recovered`.
   - **Any other candidate:** an item that may be this request's exists, for example one someone edited, so the request is returned for inspection and never sent again. `tj item resolve REQUEST --created REF` or `--absent` records what the user established, and a reference another request owns is refused. Azure Boards stores the description as HTML, so it is compared as the text it displays.
   - **No candidate, three minutes or more after the attempt (`SETTLE`):** the request is sent again.
   - **No candidate, sooner:** the request is returned unresolved with the time to retry.
5. **Nothing created.** Each of these records the refusal, and the next call sends again:
   - a denied write: 401 or 403, or Azure's 203 sign-in page;
   - a rejected item (4xx);
   - a request that never left this machine: a `gh` that is not signed in, a refused connection, a failed name lookup or TLS handshake.

   An unreachable host or network can also end a connection after the request was written, so it counts as unknown.
6. **Before the attempt.** Anything slow that is not the create itself happens before the request is recorded. That covers checking the parent and getting an `az` token, which is limited to 30 seconds. Every tracker call is limited to 60 seconds, so the three-minute `SETTLE` always starts after the reply could have arrived.
7. **Parent link.** A failed link leaves the item recorded. The next call retries only the link, and links that already exist are left alone.

TJ Agents' adapters posted the issue or work item first, then set its board status and parent. A failure after the first write left an item on the tracker, and a retry created another. TJentic keeps the scoped reference from the first write. Board status is left for the status story.

## Where the code lives

The domain takes time and adapters as arguments. Each tracker owns its API, required fields and scoped reference:

| Part | Responsibility |
| --- | --- |
| `listener/src/domain/item.rs` | Title, field names, destination, draft, request identity and the request's state transitions |
| `listener/src/domain/item/ports.rs` | The `Tracker` port (check, create, find, link parent) and the `Requests` store port, each with its own errors |
| `listener/src/domain/item/service.rs` | `create` and `resolve`: the sequence above |
| `listener/src/sqlite/items.rs`, `004-items.sql` | The request record, its lock and the schema 4 migration |
| `listener/src/github/issues.rs` | GitHub Issues through `gh api` with the agent's GitHub identity. Uses `POST /repos/{o}/{r}/issues`, `GET …/issues?state=all&since=` for recovery, and sub-issues for parents (by the child's internal id). |
| `listener/src/azure.rs` | Azure Boards through the REST API 7.1. Uses JSON Patch create on `…/_apis/wit/workitems/$Type`, a bounded WIQL search with `timePrecision=true` for recovery, and a `System.LinkTypes.Hierarchy-Reverse` relation for parents. Credentials come from `AZURE_DEVOPS_EXT_PAT`, otherwise `az account get-access-token`. Requests go only to an Azure DevOps Services host or this machine, and redirects are not followed. |
| `listener/src/project.rs` | The tracker selection |
| `listener/src/cli/items.rs` | `tj-listener items create|resolve`, JSON output and guidance |
| `src/tjentic/tracker.py`, `watch/tools.py`, `cli.py` | `tj item`, and the `create_item` tool both hosts load |

Codex gives the tool server only allow-listed environment variables, so TJ adds `AZURE_DEVOPS_EXT_PAT`, `AZURE_CONFIG_DIR` and `TJ_AZURE_DEVOPS_URL` to that list. It also allows the tool 300 seconds, because a create can wait for another caller and then search the tracker. Codex 0.172.0 asks before the tool's first use in each session. Claude passes its environment through.

## Differences from TJ Agents

| TJ Agents | TJentic | Why |
| --- | --- | --- |
| A project named a profile, published by an installed package. The profile matched remotes and held the tracker settings. | The project's own `.tjentic/tracker.toml` names the destination, its write policy and required fields. | One explicit file per project, reviewable in Git, with no remote matching. A publisher-supplied profile can later fill the same table. |
| Creation was denied unless the profile allowed it. | Same: `create = "allow"` is required. | Kept. |
| Create, then set board status, then link the parent, with no record between writes. | Record, attempt, create, record the reference, then link. Board status is not set. | Retry without duplicates. Status belongs to its own story. |
| A parent from another tracker was noted in the description. | Refused before writing. | A link is a tracker relation, not text. |
| `tj item --cwd DIR create`. | `tj item create`, run in the current directory; the listener takes `--directory`. | Matches the other `tj` commands. |

## Verification

See the PR description for the final revision. Every run used isolated state and profiles; the live workflow database was not opened, and its modification time was unchanged after each run.

- **Rust:** `cargo fmt --all --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings` (including `incompatible_msrv` against Rust 1.95) and `cargo test --locked --all-features`. These cover:
  - the domain transitions;
  - every restart boundary (recorded, attempted, sent, created, linked), each ending with one remote item and one link;
  - two threads, and two `tj-listener` processes against a `gh` stand-in, each sending one create;
  - a lost reply recovered with no second create;
  - an edited item, or a same-title item with other content, returned for inspection and never adopted or re-sent;
  - identical items from outside the attempt's window ignored;
  - a denied write;
  - a signed-out `gh`;
  - a missing parent refused before creating;
  - an unresolved attempt resolved as absent, then sent again;
  - ambiguous candidates resolved explicitly;
  - another request's item never adopted;
  - a failed parent link retried alone;
  - Windows line endings keeping one identity;
  - the selection errors, including a checked-in Azure URL;
  - Azure's REST shapes, URL hosts, status and transport classification, required fields, stored HTML and parent relation against a local server;
  - the schema 3 to 4 upgrade keeping sessions and links with a `.v3.bak` copy, and a failed upgrade leaving schema 3.
- **Python:** the full gate in `AGENTS.md` and the pinned standards checker. These cover argument translation (values starting with `-` stay values, field names are checked, and the description goes through a pipe, never the tool server's stdin), both hosts offering `create_item` without a session, and the installed listener reporting a missing or denied selection before writing.
- **Installed wheel and native tools:** `scripts/verify_item_create.py` runs in CI as the native workflow's `items` job. On Arch Linux, with Codex 0.172.0 and Claude Code 2.1.332, it passed against a wheel built from this branch. One loopback server stood in for the model, GitHub's REST API (behind a `gh` stand-in) and Azure DevOps. It checked:
  1. A project with no selection is refused before any tracker request or database write.
  2. From a plain terminal, a GitHub issue is created, then returned as `recorded`: 1 issue.
  3. A GitHub-hosted repository selects Azure Boards. A checked-in `url` and a missing required field are each refused before any request. With the field, a work item is created, then `recorded`: 1 work item, with the field and the HTML description.
  4. A denied write creates nothing, and the retry creates 1.
  5. A lost reply is `recovered`, with 1 create.
  6. Two concurrent processes: 1 create, the same reference for both.
  7. Through the real hosts, the scripted model calls `create_item`.
     - Claude Code (`mcp__tj_watch__create_item`, pre-approved in the disposable profile) creates a GitHub issue, and Codex's identical call returns it as `recorded`.
     - Codex (`create_item` in the `mcp__tj_watch` namespace, approved in its prompt) creates an Azure work item using only the forwarded variables, and Claude's identical call returns it as `recorded`.
  8. Claude's call in a project with no selection returns an error and makes no tracker request.

  Removing `AZURE_DEVOPS_EXT_PAT` from Codex's allow-list made step 7 fail, so the harness detects that regression. CI pins Claude Code 2.1.296.
- **Independent review:** a separate reviewer read the diff against the requirements. This version fixes the review's findings:
  - A checked-in Azure URL could receive the credential.
  - Azure recovery compared titles only.
  - The `az` token was fetched inside the attempt.
  - Post-send network errors were classified as unsent.
  - Recovery had no upper time bound, and an edited item would be re-created.
  - A bad parent was found only after creating.
  - Windows line endings changed a request's identity on the tool path.
  - The smaller items: Codex's tool timeout, a signed-out `gh`, parent path validation, field names containing `=`, repository letter case, duplicate candidates, deleted Azure items, and the repeated cause in error messages.

### Known limits

- A title edited within minutes of an interrupted create removes the item from the candidates. After `SETTLE`, the retry then creates a second item.
- GitHub's issue list cannot be filtered by the creating identity, so an unrelated same-title issue from the attempt's window makes the request wait for inspection instead of resending. Azure filters by `@Me`.
- An identical request is never sent twice. Change the text to file a separate item.
- Self-hosted Azure DevOps Server, board status after creation, and publisher-supplied tracker profiles are not implemented.
- `tj item --help` hits the same argparse limit as `tj sessions --help`; `tj item` and `tj item create --help` show the listener's help.

### Live and fixture-only coverage

No live tracker write was made. The agent's GitHub App cannot create repositories, and no disposable GitHub repository or Azure Boards project was authorized. This machine has no Azure CLI or Azure DevOps credential. GitHub Issues and Azure Boards are therefore verified against stand-ins only: a `gh` executable serving GitHub's REST shapes, and a local HTTP server serving Azure DevOps'. A live check needs a disposable repository and project. It should create one item from the terminal and one through each host, repeat each request, and count remote items.
