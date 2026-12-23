# Requirements: personal details and heated wording never reach a guarded repository

| Fact | Value |
| --- | --- |
| Status | Proposed, 16 Dec 2026 |
| Level | Full, proposed ([blast radius](#6-blast-radius-and-level)) |
| Item | [#443](https://github.com/tjentic/tjentic/issues/443) |
| Design | [The publication guard](design.md) |

### In 30 seconds

- Agents copied the developer's heated wording, word for word, into public issues and a pull request. Asking them to paraphrase didn't hold, and a personal detail could leak the same way.
- TJ refuses, in code, text holding a listed personal detail or heated wording before it is sent to a guarded repository.
- A repository is guarded unless it is private and owned by an account you name as yours.
- Your list is private: never published, printed or logged.

---

## 1. The problem

| Evidence | What it shows |
| --- | --- |
| By 5 Dec 2026 agents had quoted the developer's frustrated messages, word for word, in public issues of two repositories and a pull request description ([#443](https://github.com/tjentic/tjentic/issues/443)) | An agent copies what it was told into what it publishes, whatever a convention asks |
| An edit history and a commit on a publisher's `main` still hold the wording; only an administrator or GitHub Support can remove them ([#444](https://github.com/tjentic/tjentic/issues/444)) | Editing doesn't take text back, so a check after publishing is too late |
| Sessions read private files that hold personal details, and the same agents write public text | The same mistake can publish a personal detail |

**Who it's for:** the developer, and anyone else who uses TJ, each with their own list; agents, who get a refusal they can act on; and an employer's and the public's readers, who never see either kind of text.

---

## 2. Goals

1. **Refused before sending.** Listed text is refused before it reaches a guarded repository: commit messages, the lines a commit adds and the names on it, branch and tag names, issue and pull request titles and descriptions, comments and reviews.
2. **A refusal you can act on.** It names the kind of text, where it is and what to do: reword it, paraphrasing calmly. Neither it nor any log, report or stored record repeats the matched words.
3. **The list stays private.** It lives only in a private place you choose, and TJ refuses a public one.
4. **Only your own private repositories are exempt.** An employer's repositories and trackers are guarded, and so is one TJ can't classify.
5. **Code, not a model.** Once a list is set up, TJ refuses to publish when it can't read it.
6. **Heated wording with no setup,** from a built-in list ([Q1](#7-open-questions)). Personal details need your list.
7. **You can see what is guarded.** One command shows which ways of publishing are guarded on this machine.

---

## 3. Non-goals

- Removing what is already published ([#444](https://github.com/tjentic/tjentic/issues/444)).
- Judging tone: heated text with no listed word passes, and the paraphrasing convention stays.
- Stopping an agent that sets out to get round the guard.
- Text sent anywhere but a repository's host; secrets; files that aren't text.

---

## 4. Constraints

- **Before sending,** never after.
- **The [vision](../../VISION.md#6-what-tj-never-does) holds:** TJ's own interfaces, no hook into a client, no wrapper round `gh` or `git`, no bot identity. An exception is your dated decision.
- **Any repository,** with or without a `.tjentic/` folder. Nothing a repository commits can switch the guard off or hold the list.
- **Both clients, Linux and Windows,** and no paid GitHub plan.

---

## 5. Done when

| # | Check | Goal |
| --- | --- | --- |
| 1 | Creating an item with a listed word, in a public repository's tracker, is refused with the instruction to reword. Nothing is sent, and the refusal doesn't hold the word. Reworded, it is created. | 1, 2 |
| 2 | A push to a public repository is refused when a new commit's message, an added line or the branch name holds a listed word. Reworded, it succeeds. | 1 |
| 3 | That push succeeds to a private repository of an account named as yours, and is refused to a private repository of another owner. | 4 |
| 4 | In a TJ session of each client, an agent's `gh pr create` and `gh issue comment` with a listed word are refused before anything is sent. | 1 |
| 5 | With the list unreachable and no copy on the machine, publishing is refused, saying so. A list in a public repository is refused. | 3, 5 |
| 6 | After those refusals, TJ's output, log, reports and store hold no listed word. | 2, 3 |
| 7 | A built-in heated word in a commit message is refused with no list set up. | 6 |
| 8 | One command lists each way of publishing as guarded or not, with the list's age and size and none of its content. | 7 |

---

## 6. Blast radius and level

**What it is:** a new refusal on every way an agent publishes text.

| Reversible | Dependents | Shared data | Reach | Control |
| --- | --- | --- | --- | --- |
| Yes for the code. One line stays in your git settings until it is removed. | Every TJ session and push; a new setting and list format | None | Every session at the next update | Yes: what agents may send with your sign-in |

**Level: full.** Control decides it: the guard refuses what agents send with your sign-in.

**Serves** the vision's [principle](../../VISION.md#3-principles) that a mistake TJ could prevent is a TJ gap. Prior art is compared in [what already exists](https://github.com/tjentic/tjentic/pull/453) and the design's [decisions](design.md#4-decisions).

---

## 7. Open questions

- [ ] **Q1. Is the built-in heated list on for everyone, with no setup?** (owner: Tommy) *Recommendation:* yes, on prose only, and your list can let a word through.
- [ ] **Q2. Are your own private repositories exempt from both kinds?** (owner: Tommy) *Recommendation:* yes.

Sources: [#443](https://github.com/tjentic/tjentic/issues/443) and [#444](https://github.com/tjentic/tjentic/issues/444), read 6 Dec 2026.
