# Requirements: work items link to what they belong to

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026 |
| Level | Full, as the [blast radius](#7-blast-radius-and-proposed-level) shows |
| Work item | [#317](https://github.com/tjentic/tjentic/issues/317) |
| Builds on | The [priority requirements](../priority/requirements.md), accepted by Tommy on 19 and 20 Dec 2026, and their step 1, the fields, built in [#611](https://github.com/tjentic/tjentic/pull/611) |
| Design | None yet. It is written when this is built, after #611 merges, as the priority requirements' later steps are. |

### In 30 seconds

- The priority requirements already give every work item a type, a priority, the parts it affects and needs, and the same sections. This page adds what they leave out: links between work items.
- A work item can name its parent, the work items it relates to and the ones it depends on, and both trackers show those links in their own way.
- TJ refuses a new bug or task that links to nothing, and names the open features it most likely belongs to, so work stops piling up as loose, unlinked work items.
- Agents in Claude and Codex show, edit and link work items through TJ's tools, the same in both, instead of through `gh` or the Azure CLI.

---

## 1. The problem

- On 5 Dec 2026 a session filed three work items on their own that belonged to features already open, on a tracker past 240 open issues. Nobody could see what each was part of.
- TJ links a new work item only to a parent. It has no related or depends-on link, and nothing stops a work item that should belong somewhere from being filed alone.
- Agents read and change work items through `gh` or the Azure CLI, each formatting them their own way, so the same work item reads differently in Claude and Codex.

**Who it's for:** whoever goes through a project's work items, starting with Tommy, and agents in `tj claude` and `tj codex`.

---

## 2. Goals

1. **Links between work items.** A work item can have one parent, any number of related work items, and any number it depends on.
2. **Shown natively.** Each tracker shows a link in its own way, and both work items show it.
3. **Nothing filed loose.** A new bug or task links to a parent or a related work item, or TJ refuses it, naming the open features whose titles are closest to its own.
4. **One set of tools.** Agents create, show, edit and link work items through TJ's tools, with the same names and inputs in Claude and Codex, and the `tj item` commands follow the same rules.

---

## 3. Non-goals

- The fields, types, priorities and sections of a work item, which the [priority requirements](../priority/requirements.md) decide.
- Removing links, workflow states, boards and sprints.
- A shape that differs per project: every work item TJ creates has the same fields ([priority goal 7](../priority/requirements.md#2-goals)).

---

## 4. Constraints

- TJ's code enforces it, as the priority requirements' constraints say. No standard has to be followed.
- It works for GitHub Issues and Azure Boards, Services and Server, through the one tracker interface the priority requirements set, on Linux and Windows.
- A link changes both work items, so it follows the same rules as editing either of them.
- Where a tracker has no native kind of link, the gap is recorded and TJ still makes the link visible from both work items.
- A create still happens once: a retry after a lost reply finishes its links without making a second work item.

---

## 5. Done when

1. A bug related to a feature, and a feature that depends on another, show those links in GitHub Issues and in Azure Boards, on both work items.
2. A new bug or task with neither a parent nor a related work item is refused, naming up to three open features with the closest titles, and nothing reaches the tracker.
3. Work items TJ files itself, such as review findings, are not refused for having no link.
4. Linking two existing work items is refused when it would give one a second parent, when either can't be found, or when TJ isn't allowed to edit either.
5. Showing a work item lists its parent, children, related work items and the ones it depends on, in one form for both trackers.
6. Claude and Codex list the same work-item tools with the same inputs.
7. A create whose reply was lost, retried, finishes its outstanding links and makes no second work item.

---

## 6. Links

- [#317](https://github.com/tjentic/tjentic/issues/317), and the work items filed alone on 4 and 5 Dec 2026 that it records.
- The [vision](../../VISION.md#3-principles)'s rule that a mistake TJ could prevent is TJ's to prevent.
- The [priority requirements](../priority/requirements.md), whose fields these links join, and [creating work items today](../../docs/items/README.md).

---

## 7. Blast radius and proposed level

**Full.** It changes what agents may create, refusing unlinked bugs and tasks (control), in every repository that uses TJ (reach), and lets agents change work items they didn't create (control). Code and docs revert with `git revert`; links already made in a tracker stay.

---

## 8. Open questions

- [ ] **Which work items must link to something?** (owner: Tommy) *Recommendation:* bugs and tasks, not features, and not work items TJ files itself. A feature can stand alone; a bug or task almost always belongs to one.
- [ ] **Does a bug take the feature it affects as its parent or as a related work item?** (owner: Tommy) *Recommendation:* related, and a parent only when fixing it is part of delivering that feature, since Azure Boards treats a bug under a story as two items of one level.
- [ ] **May agents link and edit work items they didn't create, in every repository?** (owner: Tommy) *Recommendation:* yes wherever TJ may create them, as `tj item edit` from #611 already allows, since a link is only an addition and both work items keep their text.

Sources: [#317](https://github.com/tjentic/tjentic/issues/317), the [priority requirements](../priority/requirements.md) on `main`, and [#611](https://github.com/tjentic/tjentic/pull/611) at its head, read 23 Dec 2026.
