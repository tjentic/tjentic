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
- A new bug or task must name what it belongs to, or say it belongs to nothing. Either way TJ shows the open features it most likely belongs to, so nobody files one loose without seeing them.
- Agents in Claude and Codex show, edit and link work items through TJ's tools, the same in both. A link or edit never lifts a refusal the priority requirements make.

---

## 1. The problem

- On 5 Dec 2026 a session filed three work items on their own that belonged to features already open, on a tracker past 240 open issues. Nobody could see what each was part of. Whether they went through TJ or `gh` isn't recorded.
- TJ links a new work item only to a parent. It has no related or depends-on link, and nothing shows an agent the features a new bug or task might belong to.
- Agents read and change work items through `gh` or the Azure CLI, each formatting them their own way, so the same work item reads differently in Claude and Codex.

**Who it's for:** whoever goes through a project's work items, starting with Tommy, and agents in `tj claude` and `tj codex`.

---

## 2. Goals

1. **Links between work items.** A work item can have one parent, any number of related work items, and any number it depends on.
2. **Shown natively.** Each tracker shows a link in its own way, and both work items show it.
3. **Nothing filed loose by mistake.** A new bug or task names a parent or a related work item, or says it has none. Without either, TJ refuses it and names the open features whose titles are closest to its own.
4. **One set of tools.** Agents create, show, edit and link work items through TJ's tools, with the same names and inputs in Claude and Codex. The `tj item` commands follow the same rules.
5. **No way around a priority refusal.** A link or edit an agent makes through TJ never lifts a start the [priority requirements](../priority/requirements.md#2-goals) refused: only a person does, as their goal 5 says.

---

## 3. Non-goals

- The fields, types, priorities and sections of a work item, which the [priority requirements](../priority/requirements.md) decide.
- Removing links, workflow states, boards and sprints.
- Stopping an agent that files a work item with `gh` or `az` from its own shell. See the [constraints](#4-constraints).

---

## 4. Constraints

- TJ's code enforces it on TJ's own path: `tj item` and TJ's tools. Agents keep your `gh` and Azure sign-in, so one could still file a loose work item from its shell. This stops mistakes, not deliberate workarounds, as the priority requirements accepted for their refusal. The [plan](../../plans/migration/PLAN.md) records the gap.
- It works for GitHub Issues and Azure Boards, Services and Server, through the one tracker interface the priority requirements set, on Linux and Windows.
- A link changes both work items, so it needs the right to edit both.
- Where a tracker has no native kind of link, the gap is recorded and TJ still makes the link visible from both work items.
- A create whose reply was lost stays unresolved until a person runs `tj item resolve`, as today, so no second work item is ever made.

---

## 5. Done when

1. A bug related to a feature, and a feature that depends on another, show those links in GitHub Issues and in Azure Boards, on both work items.
2. A new bug or task that names no parent or related work item, and doesn't say it has none, is refused, and nothing reaches the tracker:

   ```text
   tj item create: a Bug must name a parent or related work item, or say --related none.
   Open features with the closest titles: #41 Export reports, #52 Report filters, #60 Report layout.
   ```

3. The same bug or task created with "none" is created, and the output still lists those features. In a tracker with no open features, it says so.
4. Work items TJ files itself, such as review findings, are never refused for having no link.
5. An agent edits a work item it didn't create and links two existing work items, through the tools and through `tj item`, and both trackers show the result.
6. Linking is refused when it would give a work item a second parent, when either can't be found, or when TJ may not edit either.
7. With a start refused because of a broken work item, an agent linking its own work item under the broken one, or changing a broken mark, priority, affects or needs, through TJ, leaves that start refused.
8. Showing a work item lists its parent, children, related work items and the ones it depends on, in one form for both trackers.
9. Claude and Codex list the same work-item tools with the same inputs.
10. A create whose work item is recorded but one of whose links failed, or whose lost reply a person resolved as created, finishes its outstanding links when run again, and makes no second work item.

---

## 6. Links

- [#317](https://github.com/tjentic/tjentic/issues/317), which records the one-paragraph work items of 4 Dec 2026 that the priority requirements now cover.
- The [vision](../../VISION.md#3-principles)'s rule that a mistake TJ could prevent is TJ's to prevent.
- The [priority requirements](../priority/requirements.md), whose fields these links join, and [creating work items today](../../docs/items/README.md).

---

## 7. Blast radius and proposed level

**Full.** It changes what agents may create and lets them change work items they didn't create (control), in every repository that uses TJ (reach). Keeping each create's related and depends-on links for a retry likely changes TJ's database. If it does, the build starts the database again, as the priority requirements' step 1 does: each machine finishes its unfinished work-item requests first, and going back means installing the earlier build and restoring the copy it keeps ([when the store is reset](../../docs/sessions/README.md#when-the-store-is-reset)). Links already made in a tracker stay.

---

## 8. Open questions

- [ ] **Which work items must name a link or say "none"?** (owner: Tommy) *Recommendation:* bugs and tasks, not features, and never work items TJ files itself. A feature can stand alone; a bug or task almost always belongs to one.
- [ ] **Is saying "none" enough, or must a person allow an unlinked bug or task?** (owner: Tommy) *Recommendation:* "none" is enough. The 5 Dec mistake was not looking: TJ showing the closest features fixes that, and a person allowing each one would stop a real bug in an empty tracker.
- [ ] **Does a bug take the feature it affects as its parent or as a related work item?** (owner: Tommy) *Recommendation:* related, and a parent only when fixing it is part of delivering that feature, since Azure Boards treats a bug under a story as two items of one level.
- [ ] **May agents link and edit work items they didn't create, in every repository?** (owner: Tommy) *Recommendation:* yes wherever TJ may create them, as `tj item edit` from #611 allows, with goal 5's limit.

Sources: [#317](https://github.com/tjentic/tjentic/issues/317), the [priority requirements](../priority/requirements.md) and the [plan](../../plans/migration/PLAN.md) on `main`, and [#611](https://github.com/tjentic/tjentic/pull/611) at its head, read 23 Dec 2026.
