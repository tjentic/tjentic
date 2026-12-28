# Deliver a complete change to Codex

Proposed for [#881](https://github.com/tjentic/tjentic/issues/881) under the [requirements](requirements.md) and [shared review gate](../review-gate/design.md#22-the-reviewer).

## High-level design

TJ still runs a native review followed by an isolated standards pass on the same change. The Codex adapter delivers a long standards prompt as consecutive messages in one fresh thread. Only the last message starts a model turn.

```mermaid
sequenceDiagram
    participant TJ as Shared review
    participant C as Codex adapter
    participant N as Native review
    participant S as Standards thread
    TJ->>C: Frozen change
    C->>N: One review/start
    N-->>C: Native result
    C-->>TJ: Verified result
    TJ->>C: Standards, earlier findings and native result
    opt Standards prompt exceeds one turn
        C->>S: Earlier text in order
        S-->>C: Acknowledgment and exact input events
    end
    C->>S: Remaining text and output schema
    S-->>C: Input event, answer and completed turn
    C-->>TJ: Verified answer or error
```

| Decision | Choice and cost |
| --- | --- |
| Review scope | Keep both complete passes. Independent file reviews lose cross-file context. |
| Large inputs | Keep the largest possible final turn to minimise earlier context. A single oversized turn fails before the model request. Putting everything into history caused compaction on #857. |
| Failure | Stop on missing evidence, compaction or a size refusal. An author may need to split a change. TJ never counts a partial review as a pass. |

## Boundary and key code

The shared adapter owns the brief, schema and verdict. The [Codex adapter](../../src/review/codex.rs) retains the same frozen material for both passes. Its private protocol changes neither account selection nor the tools available to a reviewer. No new command, permission, persistent data or review status is introduced.

```rust
// src/review/codex/input.rs bounds the complete encoded prompt in bytes.
// src/review/codex/server/history.rs splits standards text on Unicode boundaries.
fn split(prompt: &str) -> (Vec<&str>, &str);
// src/review/codex/server.rs starts a single model turn per pass.
let (earlier, last) = history::split(prompt);
if !earlier.is_empty() {
    self.history(&thread, &earlier)?;
}
```

Codex 0.172.0 counts 1,048,576 Unicode characters across all text fields in a standards turn. TJ separately budgets 4 MiB per assembled prompt, enough for a full turn of four-byte characters. This bounds the prompt copied into JSON. The selected model can have a smaller context.

Only the standards pass sends earlier messages through `thread/inject_items`. Require the private thread, the pinned history event shape, exact message order and contents, and acknowledgment before starting the final turn. Confirmation shares the existing 60-second setup limit and cannot extend the remaining pass deadline. A synthetic history ID alone proves nothing. Refuse actual compaction and unknown tools. The ordinary response reader continues to reject unsolicited events. Only a start request can buffer a single turn announcement before its reply. Check the thread and the standards turn ID in either order. Native review announces its own subtask, so the review reply supplies the root ID. Verify the last input against the real turn ID and require the answer on that turn. A retry uses a fresh thread.

## Verification and rollout

1. Check both large [examples](requirements.md#what-breaks) and a small change against a loopback model. Compare all input bytes and check that native review stays one message. No sign-in is needed.
2. Check both sides of the character limit with one-, two- and four-byte characters. Check the byte budget independently.
3. Exercise history before the final turn and ordinary calls with unexpected history. Reject a missing, duplicated, reordered, foreign or altered message, compaction or an early answer.
4. Keep the existing shared failure and changed-head cases. No failed pass may publish success. Confirm refusals give a next step without echoing private input.

Run the unit tests and the pinned Codex delivery case on Linux and Windows as described in [AGENTS.md](../../AGENTS.md). The loopback case proves delivery to a fixture. A live provider may still refuse the context. Reverting the adapter restores the previous size refusal without migrating any data.
