# Design: `tj status` in TJ's runtime

| Fact | Value |
| --- | --- |
| Status | Proposed, 5 Dec 2026, with [the `tj status` design](design.md), which it is part of |
| Covers | The runtime's GitHub fetch and its cache, how readers reach the runtime, a replaced runtime, and the event stream |
| Departs from | [Core](../core.md#step-2f-tokio-and-the-runtime) step 2f, in two rules, for Tommy to accept with this design: a reader's want holds the runtime alongside sessions and waits ([1.1](#11-when-it-runs)), and the `ipc.rs` rule raises `PROTOCOL` only for frames a session sends or receives ([2.3](#23-reader-frames-and-their-version)) |
| Follows | The session lifecycle's [rules for watching GitHub](https://github.com/tjentic/tjentic/blob/214c005ba845cb8641ac5a96c8399594a5f9fd92/designs/session-lifecycle/tabs-and-work.md#3-watching-for-it), so its look later joins the same round |

### In 30 seconds

- `tj status` never fetches. The runtime's existing wait poller also asks GitHub about every session's pull requests, at most once a minute per repository, and writes the answers to a cache file that readers read.
- A reader connects without ever starting a runtime, checks the runtime's program wasn't replaced, and only then asks it for status, with one 500-millisecond deadline.
- Later, the runtime streams each change to subscribers.

---

## 1. The GitHub fetch

### 1.1 When it runs

- **In every round of the wait poller**, under its `store-poller.lock`, at the poller's own cadence: every 15 seconds, backing off to 2 minutes while waits remain and nothing changes. Status adds no signal and no cadence of its own.
- **At most once a minute per repository.** Within a round, a repository's status request runs only if its last attempt, successful or not, started over 60 seconds ago, oldest attempt first. However many readers ask and however often GitHub fails, each repository is asked at most once a minute, as [R8](requirements.md#2-requirements) requires.
- **How fresh.** Each answer is 60 to 75 seconds plus the round's length old at most while no wait remains, and up to 2 minutes plus the round's length while the poller backs off. Every answer's age is shown.
- **While the runtime lives.**
  - The runtime lives while a session is connected or a wait remains, as core step 2f says, and also while status is *wanted*: a reader asked in the last 10 minutes, or a subscriber is connected. The want, not the reader's connection, holds the runtime.
  - On `rust-only` at `7655285`, `ensure` drops its connection, so with tabs running and no wait there may be no runtime. The plan already records that gap, which [core step 3](../core.md#63-step-3-codex-driver-and-relay)'s session process, staying connected, ends.

### 1.2 What it asks

- **For each repository:**
  - its open pull requests, through GraphQL's `pullRequests(states: OPEN)`, paged 100 at a time, each page counted against the budget; branch names are matched in TJ, since GitHub can't filter on a branch name's last segment;
  - each recorded pull request, and each cached matched one until 30 days after it closes or merges, by number.
- **Which sessions.** Every stored session that moved in the last 30 days, hidden and ended ones included, so a hidden session's new asks are still seen. A pull request not read for 30 days is dropped with its asks, so no session needs Tommy forever on a stale answer. The plan records the 30-day bound.
- **The repository rule.** The lifecycle's: GitHub's repository ID, renames, and the head repository, never a fork's.
- **The developer's names.** The runtime reads the developer's GitHub login and profile name with `gh` once and caches them, for [the heading count](design.md#42-asks).

### 1.3 Limits

- **Waits as today.** The round observes its pull-request waits first, as it does now, outside the status deadline.
- **A deadline for status.** Status requests then run within one 60-second deadline, so status adds at most that to a round or to the poller lock's hand-over. A repository that misses it keeps its last answer and is tried a minute after its attempt started. On 5 Dec 2026 this repository's request took 1.3 to 11.8 seconds, and twice over 30.
- **The budget.** One budget across all repositories. The fetch stops above a reserve of 1,000 points until GitHub's reset time, as the lifecycle's rules say. While stopped, no status request runs, and the poller keeps its own cadence.

### 1.4 The cache file

- **Where.** In TJ's cache folder, named with the state folder's key as [Rust-only 2.4](../rust-only/design.md#24-plugins-at-their-pins) names Codex copies, so a scratch state folder never shares the live file.
- **How.** Written atomically with `atomic-write-file`.
- **What.** A format version; for each repository its answer, last attempt, last success and last error, signed-out and rate-limited included; for each pull request when its asks were first seen above zero. An answer with GraphQL errors and no data counts as a failure.
- **Another format.** A reader that finds another version reads no pull requests from it and names the version in `Sources`. A runtime that finds one replaces the file with its own.
- **Not a record.** Losing the file loses only merged pull requests it alone remembered and when asks were first seen. Step 3 moves these facts into the lifecycle's records in the store, and the file goes.

---

## 2. Readers

### 2.1 Connecting

- **One path for every reader.** `tj status`, the dashboard and the stream's subscribers all connect through `ipc::link::Reader::connect`, so no caller can skip the check below.
- **It never starts a runtime.** It refuses a peer running as another user, as `Connector` does.
- **Before anything is sent,** it reads the peer's process ID from the socket's credentials and checks it with `processes::Program::of` ([3.2](#32-the-check)).
- **Its answer** is a `Peer`:
  - `Peer::Reader`, the only value that can ask for status;
  - `Peer::Replaced`, for a runtime whose program was replaced: nothing is sent, and the caller names the older runtime in `Sources`;
  - `Peer::Unchecked`, for a runtime the check can't judge, except on Windows, where nothing replaces a running `tj` and the reader proceeds.
- **Why.** A runtime from before step 1 retires on any greeting once its program is replaced, without starting a successor, against core step 2f. Not greeting it keeps its waits polled. An install between the check and the greeting can still do it; that window is milliseconds, happens once, and is accepted.

### 2.2 Asking

- `Reader::want` sends `reader_hello { version }`, then `status_wanted`.
- A runtime built with step 1 counts the want but not a session: the reader doesn't start a round, restart the idle grace or make the runtime retire.
- A runtime from before step 1 can't decode `reader_hello`, so it logs it and closes the connection without welcoming a session, sending `Poll` or restarting its idle grace. The reader names the older runtime and goes on.
- Connecting and asking share one 500-millisecond deadline. A runtime that accepts the connection but never answers can't hold `tj status` past it; the reader names it as not answering and reads the cache.

### 2.3 Reader frames and their version

- `reader_hello`, `status_wanted` and the stream's frames are frames no session sends or receives. Step 1 rewords the rule in `ipc.rs`: such frames don't raise `PROTOCOL`.
- They carry their own `version` in `reader_hello`. The runtime answers `reader_welcome { version }`, or closes with `other_version` when they differ. A change to any reader frame's shape raises that version.
- A reader that can't decode a frame treats it as a dropped connection.

---

## 3. A replaced runtime

### 3.1 What it does

- **It checks on its 1-second tick** whether its program was replaced; today it checks only when a session greets.
- **Once replaced:**
  - it stops counting readers' want;
  - it sends `retiring` to its stream subscribers and closes their connections, so no subscriber keeps a frozen view;
  - it sets a flag the poller thread reads before its status requests, so it writes no more status, and never an old cache format.
- **It still polls waits.** It exits in its idle grace once no session is connected and no wait remains. Kept alive by waits, it polls them until a session greets it, retires it and starts the next, as core step 2f says.

### 3.2 The check

`processes::Program`, in the library, shared by the runtime and readers. Its answer is `processes::Replacement`: `Same`, `Replaced`, or `Unknown` with its cause.

- **The runtime's own check** keeps today's method on every platform: the program's file ID recorded at start, compared with the file at its path now. `Upgrade` moves onto `Program::of_self`. A file ID it couldn't record at start still means not replaced; a program file that is gone now means replaced, as today.
- **A reader's check of another process** is `Program::of(pid)`.
  - On Linux it compares the file ID of `/proc/<pid>/exe` with the file now at the peer's program path, read from that link with " (deleted)" removed.
  - Elsewhere it answers `Unknown`. No TJ path replaces a running `tj` on Windows today, since Rust-only's update refuses there ([2.7](../rust-only/design.md#27-install-and-self-update)), and macOS gives no peer process ID. Windows needs a method once the self-update design's open question on replacing a running program is answered.

---

## 4. The event stream

It comes in step 2, on the runtime of [core step 2f](../core.md#step-2f-tokio-and-the-runtime).

- **Subscribing.** A subscriber connects through `Reader::connect`, sends `reader_hello`, then `subscribe_status { under }`.
- **What it receives.** `status { overview }`, the whole model as `--json` prints it, then:
  - `status_changed { session }` for each session whose fields changed;
  - `status_removed { id }` for one that left the scope;
  - `sources { … }` when a source's health changes.
- **The runtime's side.** It runs `gather` every 2 seconds on tokio's blocking pool, one at a time, skipping a tick while one runs, and narrows the result to each subscriber's scope.
- **When it ends.** An older runtime's close, `other_version`, `retiring`, a dropped connection or a frame the subscriber can't decode are handled alike: it reconnects after 1, 2, 4 and up to 30 seconds, and calls `gather` itself every 2 seconds meanwhile.

---

## 5. Rust design

| Question | Answer |
| --- | --- |
| Modules | `github::fetch`: the poller's status requests and the cache file. `processes::Program`: the replacement check. `ipc::link::Reader`: the reader connection. `ipc::wire` gains the reader frames. |
| Types | `processes::Program` holds a program path and its file ID. `processes::Replacement` is `Same`, `Replaced` or `Unknown { cause }`. `ipc::link::Peer` is `Reader(Reader)`, `Replaced` or `Unchecked`. The cache file's types are serde structs private to `github::fetch`. |
| Threads | The tick and the poller thread share the replaced flag as an `Arc<AtomicBool>`. |
| Errors | `FetchError` is `SignedOut`, `RateLimited { until }`, `Timeout` or `Failed`. `FetchedError` is `Unreadable`, `Corrupt` or `OtherFormat { found }`; a missing file is `Ok(None)`. `ReaderConnectError` is `Refused`, `TimedOut` or `OtherUser`. `WantError` is `Closed`, `OtherProtocol`, `OtherVersion`, `Retiring` or `TimedOut`. A replaced or unchecked runtime is a `Peer` answer, not an error. |
| Wiring | The runtime builds the fetch's GitHub client and passes it to the poller. `cli::status` and the dashboard build the reader. |

---

## 6. Tests

| Acceptance line | Test | Tier |
| --- | --- | --- |
| Once a minute | Ten readers in a minute cause one status request per repository. A failing repository is asked at most once a minute. | Integration, fake `gh` |
| No delay from GitHub | A round that takes 20 seconds delays no reader past 2 seconds. A repository that always misses the deadline doesn't stop the others refreshing. | Integration, fake `gh` |
| Budget | At the reserve no status request runs, and the poller keeps its cadence | Unit, `github::fetch` |
| Failure | A rate-limited answer names the source and when it last succeeded, and the last pull requests stay | Integration, fake `gh` |
| Cache | A scratch state folder gets its own file. Another format version gives no pull requests and is named; the runtime replaces it. | Unit, `github::fetch` |
| Want | The want holds the runtime after the reader disconnects, and lapses 10 minutes after the last reader | Integration |
| Never starts | With no runtime, a reader starts none, runs no `gh` and leaves no process behind | Integration, real processes |
| Deadline | A runtime that accepts the connection and never answers leaves `tj status` answering from the cache within 2 seconds | Integration |
| Older runtime | A runtime from before step 1 closes on `reader_hello` without polling | Integration |
| Replaced runtime | A reader doesn't greet it and names it. It stops counting want, closes its subscribers with `retiring`, writes no status, and exits once no session or wait holds it. | Integration, Linux only, as core step 2f's replacement tests are |
| The check | On Linux, `Program::of` gives `Same` for this process and `Unknown` for an exited process ID; `Program::of_self` sees a copy renamed into place | Unit, Linux only, since Windows can't rename over a running program |
| Stream, step 2 | A subscriber gets `status`, then `status_changed` within 2 seconds of a change, and `status_removed` when a session leaves its scope ([R7](requirements.md#2-requirements)) | Integration, real runtime |
| Stream fallback, step 2 | A subscriber whose runtime closes, answers `other_version` or sends an undecodable frame falls back to `gather` every 2 seconds and reconnects | Integration |

---

## 7. What could go wrong

| Failure | What happens |
| --- | --- |
| GitHub is slow, signed out, rate-limited or offline | Readers answer from the cache at once; the source names the failure and its last success. The fetch stops above the reserve. |
| No runtime runs for a while | Changes meanwhile are seen at the next round. A pull request that opened and merged unseen, found only by branch name, is missed until the lifecycle's records. |
| The cache is lost or changes format | Every pull request is read again; merged ones only the cache remembered, and when asks were first seen, restart. Accepted, since the lifecycle's records replace the cache. |
| A runtime is replaced | It stops writing status and closes its subscribers, and keeps polling its waits until a session replaces it |
| A reader frame changes shape | Its version rises, and an older reader falls back instead of misreading |
