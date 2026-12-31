# Create tracker items

TJ creates an issue or work item in the tracker your project selects, from a terminal or from a managed `tj claude` or `tj codex` session. Every work item has the same fields, which TJ writes into GitHub's and Azure Boards' own types, priorities, labels or tags and description, so anyone can search them. The CLI and both hosts use the same request record in TJ's store, in its state folder.

## Select the project's tracker

Add `.tjentic/tracker.toml` at the root of the project's Git worktree and commit it. `tj item create` never picks a tracker from your Git remote, so a repository hosted on GitHub can use Azure Boards. Only `tj review`, when the base branch selects no tracker, files the findings outside a pull request's change in the pull request's own repository. [Review a pull request](../workflows/README.md#review-a-pull-request)

```toml
[trackers.issues]
provider = "github"
repository = "OWNER/REPO"
create = "allow"
```

```toml
[trackers.boards]
provider = "azure-devops"
organization = "ORGANIZATION"
project = "PROJECT"
create = "allow"

[trackers.boards.types]
Bug = "Bug"
Task = "Product Backlog Item"
Feature = "Feature"

[trackers.boards.fields.attribution]
field = "Custom.Attribution"
values = ["TechOps", "Product"]
```

- **`create = "allow"`.** A tracker accepts new items only with it.
- **`project`.** Name an Azure Boards project by its name, not its ID, since a work item names its project by name. With an ID, TJ can't read back or edit the work items it creates.
- **`types`.** An Azure Boards tracker maps each type of work item TJ creates to a work item type of its process, since TJ tells a work item's type by it. The older `work_item_type` is refused.
- **`priority = "labels"`.** GitHub's priority goes in the owner's Priority issue field by default. With this setting it goes in the labels `P1`, `P2` and `P3` instead, or in tags in Azure Boards.
- **`fields`.** Declare here any field your Azure Boards process requires. Each new item must then supply it, and TJ checks the value against `values` when you list them.
- **`default = "NAME"`.** If you list several trackers, set it, or choose one with `--tracker NAME`.

GitHub Issues uses your signed-in `gh`. Azure Boards uses `AZURE_DEVOPS_EXT_PAT` or the signed-in Azure CLI. Before using an Azure DevOps Server collection, approve it once with `tj item allow URL`. [Azure Boards organizations and credentials](azure.md)

## List the repository's parts

Each work item says which parts of the repository it affects and which it needs. List them in `.tjentic/config.toml` and merge it: TJ reads them from the main branch, so a branch can't change them.

```toml
parts = ["review", "ci", "items"]
needs = ["review", "ci"]   # what every change here needs
```

A part's name is lowercase letters, digits and `-`, at most 30 characters, and never `none`. A repository that lists no parts can't create work items, and `tj review` files nothing for it.

## Create an item

Run the command from any directory in the project. Every field but the design and the details is required, and so is the [owner](#say-who-owns-an-item).

```sh
tj item create --title "Fix the login" --type Bug --priority P1 \
  --affects items --broken --needs none \
  --problem "Signing in fails after the token expires." \
  --done-when "Signing in works after the token expires." \
  --details "Seen on Windows." --owner none
tj item create --title "Tag the release" --type Task --priority P3 --affects ci --needs ci \
  --problem "The release has no tag." --done-when "The release is tagged." \
  --field attribution=TechOps --parent 1234 --owner none
```

| Option | What it holds |
| --- | --- |
| `--type` | `Bug`, `Task` or `Feature` |
| `--priority` | `P1`, do it now, it stops other work or harms its users; `P2`, do it next; `P3`, when nothing above it is waiting |
| `--affects PART` | A part the work item breaks or changes. Repeat for each. Add `--broken` when they are broken now |
| `--needs PART` | A part its work depends on. Repeat for each, or give `--needs none` |
| `--problem` | What is wrong |
| `--done-when` | A result that finishes it, on one line. Repeat for each |
| `--design PATH` | Its accepted design, a file on the main branch such as `designs/NAME/design.md` |
| `--details` | Anything else |
| `--owner` | The session that does its work: `self`, a session such as `claude:UUID`, or `none` |
| `--differs ITEM=WHY` | How it differs from an item it is like, once TJ names that item. Repeat for each. [File an item once](#file-an-item-once) |

`--description` is refused: a work item's description is its problem, when it is done and its details. A bare parent number refers to the selected tracker’s scope. GitHub also accepts a scoped parent in another repository under the same owner. TJ prints JSON with the item’s scoped `ref`, its `url` when available, and the request UUID.

In a `tj claude` or `tj codex` session, ask the agent to create the item. It uses TJ's `create_item` tool with the same fields and rules, and the tool lists the repository's parts.

## File an item once

Before it files an item, TJ compares its title with those of the tracker's open items and of those closed in the last 14 days. A repository chooses what happens when one is like it. Set it in `.tjentic/config.toml` and merge it: TJ reads it from the main branch, so a branch can't change it.

```toml
[gates.items.duplicates]
mode = "refuse"
```

| Value | What TJ does |
| --- | --- |
| `refuse` | Files nothing, names each item it is like, and says how to go on |
| `warn`, the default | Files it, and names each item it is like under `warning` |
| `off` | Files it without looking |

- **If it is the same work,** add what is new to the item TJ names, and reopen that one if it is closed. Where TJ only warned, also close the item it just filed.
- **If it is other work and TJ refused it,** send the request again and say how it differs from each item named. With `--request-id`, give another UUID. TJ writes the reason under the new item's details. The tool's field is `differs`, such as `{"#505": "It adds Ghostty alone"}`.
- **If it is other work and TJ only warned,** leave it. Sending it again with a reason files a second one.

```sh
tj item create ... --differs '#505=It adds Ghostty alone'
```

When two titles are alike:

- They have the same words in the same order, or share at least six and at least half of all the words in either. Common words such as "the" don't count, and "opens" is the same word as "open".
- Two titles that each name something the other doesn't, such as a version, number, address or file, are never alike.
- Nor are two that say the opposite, such as "on" and "off", or where only one says "not".
- Titles are read as English. In another language fewer of them match.

What it doesn't catch:

- **The same work in other words.** It asks for a close match, so that it seldom refuses new work.
- **Items filed another way,** such as with `gh issue create`, and those `tj review` files, which looks for its own earlier item instead.
- **Two like items filed at the same moment.**

A repeat of a request that was already sent isn't compared again. When the tracker can't be searched, `refuse` files nothing and `warn` files the item and says so. On Azure Boards, a closed item counts for 14 days after its last change.

## Say who owns an item

TJ files an item only once you say which session does its work. In a terminal, an agent that would own the item [judges its lane first](../lanes/README.md#1-the-agent-asks-then-answers), and the item is filed once it answers. Without `--owner` (tool field `owner`) it creates nothing and lists the sessions that are open, or may be, in the repository, so you can pick one. The session that asks comes first, as `self`. TJ can't name a new Codex session until it closes, so its row says to use `none` and tell the user.

| Owner | What TJ does |
| --- | --- |
| `self` | Records the conversation that files the item as its owner, also after `/clear`, or the new tab's session when its agent answers `tab`. A plain shell has no session, so it can't use this |
| `claude:UUID` or `codex:UUID` | Records that session as the owner and tells it about the item, with a judgement of its lane to make unless an app shows it |
| `none` | Files the item with no owner, and `tj item list --unowned` shows it |

When another session is told depends on its client:

- **A running Claude session** gets the message in its conversation, through `tj watch`. When no watch runs for it, the result of filing says to tell the user.
- **A running Codex session** can't be reached yet. It is told when you next open it with `tj recover`, and the result of filing says so.
- **A closed session** is told when you next open it with `tj recover`.

You can repeat a request from any session or a shell:

- **The owner is told once.** Until it has the message, the result repeats how it will hear of the item.
- **An owned item stays with its owner,** whichever session the repeat names.
- **An item that lost its owner** goes to the session the repeat names.

Two more rules hold for any request:

- **A session that loses an item before it was told of it** isn't told.
- **An item that was created but couldn't be finished,** such as one whose parent couldn't be linked, still goes to its owner.

## List open items and their owners

```sh
tj item list             # every open item
tj item list --unowned   # only those no session owns
```

The list is read from the tracker, so it includes items filed outside TJ, such as with `gh issue create`. On Azure Boards it holds the work item types your tracker's `types` names. Each row shows the item, its title, its owner's name, the owner's state, and the owner's session. The state is one of:

| State | Meaning |
| --- | --- |
| `running` | Its `tj` runs, it is the session that asks, or its T3 Code thread is open, even if idle |
| `outside TJ` | Claude or Codex has it open without `tj` |
| `closed` | Nothing has it open |
| `unknown` | TJ cannot read its process or confirm its T3 Code thread, including a deleted thread. Without a definite answer, a Codex process that might show this conversation also counts as unknown |

Codex doesn't say which session it shows when you pick one inside it, so a closed session you reopen that way still shows as `closed`. So does one that `tj` opened before, when you reopen it with a plain `codex resume` and no ID.

Owners are recorded on this machine only. An item has at most one owner. A session becomes it when the item is filed for it, when it takes a handoff of the item, when it waits for the item's pull request with `watch_pull_request`, or through `tj sessions link`. The last two take the item from a session that had it, as far as [the repository lets them](#keep-an-item-with-its-owner), and that session stays linked as `former-owner`. When the pull request it waits for merges, TJ records that the item has no owner any more. An item `tj review` files shows no owner until one of those happens.

## Keep an item with its owner

The `[gates.items.ownership]` table controls what happens when a session takes an item from another that has it open. Set it in `.tjentic/config.toml` and merge it: TJ reads it from the main branch, so a branch can't change it.

```toml
[gates.items.ownership]
mode = "refuse"
```

| Value | What TJ does |
| --- | --- |
| `refuse` | Stops it, changes nothing, and names the session that owns the item |
| `warn`, the default | Lets it, and names the session it was taken from |
| `off` | Lets it, and says nothing |

- **What it covers:** `tj sessions link`, a role other than `owner` for the session that owns the item, `watch_pull_request`, and `tj register` when an agent runs it. `tj handoff` and `tj item create` always refuse an item another session owns.
- **Which owners count as open:** all but `closed` ones. An `unknown` owner may be open, so its item is held too.
- **What it lets through:** an item its owner gives away, one that passes from a conversation to the one `/clear`, or `/new` in Codex, opened in its place, and any change you make in your own terminal, outside a session.
- **Which repository decides:** the one the owner works in. An owner outside any repository gets the default. When TJ can't tell which repository that is, such as after its worktree was removed, or can't read its `[gates]`, a session is refused whatever the value.
- **What it can't stop:** it catches mistakes. An agent that hides its session from `tj` counts as your own terminal, and a Claude session opened without `tj` in another `CLAUDE_CONFIG_DIR` counts as `closed`.

Several sessions can link to the same item. For example, a second session can review #42 while the first still owns it.

```sh
tj sessions link --session claude:REVIEWER_UUID --item '#42' --role reviewer
```

A fork has its own identity. A terminal opened by a handoff starts without the sender's T3 Code thread ID.

- **Linking a session.** A session can supply its own missing thread ID. Linking another session never assigns it the caller's thread.
- **Resuming in T3 Code.** When a conversation resumes and identifies itself, TJ keeps its links and checks the new thread. A different conversation still needs a transfer unless TJ can verify a continuation.
- **Checking activity.** A running TJ wrapper or a client showing this conversation keeps the item. Otherwise TJ checks the thread through T3 Code's CLI. Outside the app it looks under `~/.t3/bin/`.
- **Releasing an item.** A settled or archived thread with no active run counts as closed if local checks find no live owner. An unrelated Codex screen without a session ID cannot override that answer.

To move an item between open sessions, run this in your own terminal, or have its owner run it:

```sh
tj sessions link --session claude:SESSION_UUID --item '#42'
```

## Where the fields are kept

| Field | GitHub Issues | Azure Boards |
| --- | --- | --- |
| Type | The issue type of that name: `Bug`, `Task` and `Feature` are GitHub's defaults, which organizations and personal accounts both have | The work item type `types` maps it to |
| Priority | The owner's Priority issue field, whose options must be `P1`, `P2` and `P3` | The Priority field: P1 is 1, P2 is 2, P3 is 3 |
| Priority, with `priority = "labels"` | Label `P1`, `P2` or `P3` | Tag `P1`, `P2` or `P3` |
| Affects, needs, broken | Labels `affects:PART`, `needs:PART` and `broken`, for the parts `.tjentic/config.toml` lists | Tags of the same names |
| Problem, done when, design, details | Markdown sections of the description | Markdown sections of the description |

Before recording anything on GitHub, TJ checks three things, and refuses when one fails:

- You can push to the repository, since GitHub silently drops the type, labels and field values otherwise.
- The type is one of the repository's issue types.
- The owner's Priority field has the options `P1`, `P2` and `P3`. The refusal says to rename the options in the owner's issue field settings or to set `priority = "labels"`. A personal account's issue fields need `gh auth refresh -s read:user`.

TJ then creates any label the repository lacks, creates the issue, reads the work item back and adds any field the tracker dropped.

How TJ reads labels and tags:

- They match in any case, as the trackers' own names do, so `Affects:Review` is `affects:review`.
- A label or tag that only looks like TJ's, such as `needs:triage` where no part is called `triage`, is your team's own: TJ neither reads nor removes it.
- A work item with more than one priority label or tag has no priority until you give `--priority`.

Find work items with the tracker's own search: `gh issue list --label broken`, `--label affects:review`, `gh search issues -- 'type:Bug field.priority:P1'`, or in Azure Boards `[System.Tags] CONTAINS 'broken'`.

## Show and edit an item

```sh
tj item show '#42'
tj item edit '#42' --priority P2 --design designs/login/design.md
```

`tj item show` prints a work item's fields as JSON. For one without all of TJ's fields, it prints each field it could read and, under `missing`, what it lacks, such as a priority that isn't `P1`, `P2` or `P3`.

`tj item edit` changes only the fields you give. `--affects` and `--needs` replace the whole list, so give every part the item should keep. `--design none` removes a design, and `--broken=false` the broken mark.

- **What it refuses before changing anything.** An owner's Priority field without `P1` to `P3`, a GitHub title over 256 characters, a description over 65,536, or a priority value GitHub refuses.
- **When it stops halfway.** GitHub sets the priority first. If GitHub then fails to save the other fields, run the same edit again. When the refusal comes from the edit itself, fix its cause first, since the same edit fails the same way.
- **A work item without all the fields.** It keeps the fields it has and each section of its description that reads, and the edit must give the rest. Text outside TJ's sections, and the text of a section that doesn't read, is kept under Details. Text above the first section is part of the details, so `--details` replaces it.
- **Its design section.** A design section that doesn't read needs `--design PATH` or `--design none`, so an edit never drops the design unasked. The section's text is kept under Details. An edit checks that a design is on the main branch only when it gives one.
- **On Azure Boards.** An edit is refused when someone changed the work item since TJ read it, or when the ID is of a work item in another project. A work item whose type `types` doesn't map has none of TJ's types until you give `--type`, so an edit never converts it unasked.

To associate an item with a session, use `tj sessions link`. [Link a session to a tracker item](../sessions/README.md#link-a-session-to-a-tracker-item)

By default the destination and draft identify the request. Repeating it in the same TJ store returns the recorded item. To create two separate items with identical content, supply a different UUID for each with `--request-id` (tool field `request_id`), and where [the repository refuses likely duplicates](#file-an-item-once), say how the second differs. Reuse each UUID with its original draft and destination for retries. A Git clone carries the tracker selection. A different machine with a separate TJ database has its own request records.

## When creation does not finish

Use the outcome TJ reports to decide whether to retry.

- **Nothing was created**, for example when the tracker denied the write, `gh` is not signed in, or the parent does not exist. Fix the cause and run the same command again. A different parent is a new request.
- **Reading it back or linking the parent failed.** The item exists. Run the same command again to retry only reading it back and the link.
  - A repeat leaves the item's fields as they are, since a field it lacks may be one someone removed in the meantime.
  - Its output lists under `missing` what the item lacks, naming each label or tag it sent that is gone, such as `needs:ci` or `broken`. A part someone put in place of the one TJ sent isn't missing.
  - To add them, run `tj item show` on the item, which lists the parts it still has, then `tj item edit` with each missing field, giving every part it should keep. Add `--tracker NAME` when the project selects several trackers.
- **Unresolved.** The tracker may have created the item before the reply was lost. Repeating the request can list candidates for inspection. It stays pending until you check the tracker and resolve it, even if there is one match or time has passed.

If you found the item, record its scoped reference or a bare ID in the original tracker scope. Run it in the project that sent the request, adding `--tracker NAME` when the project selects several: TJ reads the item there first and refuses one it can't find, since a recorded item can't be changed. These commands are equivalent for a request in `OWNER/REPO`.

```sh
tj item resolve REQUEST_ID --created github:github.com/OWNER/REPO:42
tj item resolve REQUEST_ID --created 42
```

Only after confirming the tracker created nothing, run `tj item resolve REQUEST_ID --absent`. Repeat the original create command to send it again. After `--created`, a repeat returns the recorded item, reads it back and finishes any outstanding parent link.

Requests stay when [an update changes TJ's store](../sessions/README.md#when-an-update-changes-the-store), except those an older build made before 23 December 2026, which lack the fields an item now needs. Make an unfinished one of those again; items already created are unaffected.
