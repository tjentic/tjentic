# Tracker item creation

This records how `tj item create` creates a tracker item exactly once, why it is built this way, and what was verified. It continues the [tracker item creation](PLAN.md#tracker-item-creation) row of the migration plan. It builds on PR #12's session store at `395dfd3`, and it followed the handoff in PR #11 at `bccaf42`.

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

Everything below is reported before any request is recorded or sent:
- a missing file, or one that lists no tracker;
- unknown keys;
- several trackers with no default and no `--tracker`;
- an unknown name;
- a tracker without `create = "allow"`;
- an undeclared field;
- a missing or unaccepted field value;
- a title over the tracker's limit;
- a parent the destination cannot link.

The one exception is a parent from another provider. TJ Agents folded such a parent into the description; TJentic rejects it, so a link is always a real tracker relation.

## Creating once

The tracker cannot deduplicate for us. Neither GitHub nor Azure Boards accepts a client idempotency key on create. TJentic therefore records each request and establishes an interrupted attempt's outcome from the tracker's records before it sends again.

1. **Identity.** A request's identity is a UUID v5 over the destination and the whole draft: title, description, fields and parent, each length-prefixed. Repeating the same request from the terminal, from either host, or after a restart resolves to the same record. A changed draft is a different request.
2. **Order.** The request is recorded (`requested`) before anything is sent. The attempt time is recorded (`attempted`) before the create call. The returned reference is recorded (`created`) before the parent link. `complete` follows the link. Each step is one SQLite write in `item_requests` (schema 4).
3. **One caller at a time.** Every caller holds an exclusive lock on `workflows.sqlite3.items.lock` from reading the record until it finishes. The operating system releases the lock when a process stops. A second caller with the same request waits, then finds the first caller's result.
4. **Unknown outcome.** Only a reply that may have been lost after reaching the tracker counts as unknown: a 5xx, a timeout, a dropped connection, or no response from `gh`. In that case the request stays `attempted`. The next pass searches the destination for items with the same title and description, created from five minutes before the attempt (`SKEW`, for a tracker clock behind ours), and excludes items another request recorded.
   - **One match:** recorded as `recovered`.
   - **No match, three minutes or more after the attempt (`SETTLE`):** the request is sent again.
   - **No match, sooner:** the request is returned unresolved with the time to retry.
   - **Several matches:** they are returned for inspection. `tj item resolve REQUEST --created REF` or `--absent` records what the user established. A reference another request owns is refused.
5. **Nothing created.** A denied write (401 or 403, or Azure's 203 sign-in page), a rejected item (4xx), or a request that never left this machine records the refusal. The next call sends again.
6. **Parent link.** A failed link leaves the item recorded. The next call retries only the link, and links that already exist are left alone.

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
| `listener/src/azure.rs` | Azure Boards through the REST API 7.1. Uses JSON Patch create on `…/_apis/wit/workitems/$Type`, a WIQL search with `timePrecision=true` for recovery, and a `System.LinkTypes.Hierarchy-Reverse` relation for parents. Credentials come from `AZURE_DEVOPS_EXT_PAT`, otherwise `az account get-access-token`. Redirects are not followed, so a credential cannot leave the organization. |
| `listener/src/project.rs` | The tracker selection |
| `listener/src/cli/items.rs` | `tj-listener items create|resolve`, JSON output and guidance |
| `src/tjentic/tracker.py`, `watch/tools.py`, `cli.py` | `tj item`, and the `create_item` tool both hosts load |

Codex gives the tool server only allow-listed environment variables, so TJ adds `AZURE_DEVOPS_EXT_PAT` and `AZURE_CONFIG_DIR` to that list. Claude passes its environment through.

## Differences from TJ Agents

| TJ Agents | TJentic | Why |
| --- | --- | --- |
| A project named a profile, published by an installed package. The profile matched remotes and held the tracker settings. | The project's own `.tjentic/tracker.toml` names the destination, its write policy and required fields. | One explicit file per project, reviewable in Git, with no remote matching. A publisher-supplied profile can later fill the same table. |
| Creation was denied unless the profile allowed it. | Same: `create = "allow"` is required. | Kept. |
| Create, then set board status, then link the parent, with no record between writes. | Record, attempt, create, record the reference, then link. Board status is not set. | Retry without duplicates. Status belongs to its own story. |
| A parent from another tracker was noted in the description. | Refused before writing. | A link is a tracker relation, not text. |
| `tj item --cwd DIR create`. | `tj item create`, run in the current directory; the listener takes `--directory`. | Matches the other `tj` commands. |

## Verification

See the PR description for the final revision. Every run used isolated state and profiles; the live workflow database was not opened.

- **Rust:** `cargo fmt --all --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings` and `cargo test --locked --all-features`. These cover:
  - the domain transitions;
  - every restart boundary (recorded, attempted, sent, created, linked), each ending with one remote item and one link;
  - two threads, and two `tj-listener` processes against a `gh` stand-in, each sending one create;
  - a lost reply recovered with no second create;
  - a denied write;
  - an unresolved attempt resolved as absent, then sent again;
  - ambiguous candidates resolved explicitly;
  - another request's item never adopted;
  - a failed parent link retried alone;
  - the selection errors;
  - Azure's REST shapes, status classification, required fields and parent relation against a local server;
  - the schema 3 to 4 upgrade keeping sessions and links with a `.v3.bak` copy, and a failed upgrade leaving schema 3.
- **Python:** the full gate in `AGENTS.md` and the pinned standards checker. These cover argument translation (values starting with `-` stay values, and the description goes through a pipe, never the tool server's stdin), both hosts offering `create_item` without a session, and the installed listener reporting a missing or denied selection before writing.
- **Installed wheel and native tools:** `scripts/verify_item_create.py`, run in CI by the native workflow. Results are recorded below.

### Live and fixture-only coverage

No live tracker write was made. The agent's GitHub App cannot create repositories, and no disposable GitHub repository or Azure Boards project was authorized. This machine has no Azure CLI or Azure DevOps credential. GitHub Issues and Azure Boards are therefore verified against stand-ins only: a `gh` executable serving GitHub's REST shapes, and a local HTTP server serving Azure DevOps'. A live check needs a disposable repository and project. It should create one item from the terminal and one through each host, repeat each request, and count remote items.
