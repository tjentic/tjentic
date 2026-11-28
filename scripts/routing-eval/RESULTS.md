# Native routing observations

On 28 November 2026 the five cases in `cases.toml` ran once per source host. Each run used a fresh Git project, empty TJ state, a real Kitty 0.51.1 terminal on Linux, and ordinary first-party subscription inference. Source clients were Codex 0.172.0 with GPT-6.2-Sol and Claude Code 2.1.332 with Sonnet 5.5, both at low effort. The sources received only the user prompt and the product’s injected capabilities. Tool selection came from the native source transcript. An accepted transfer required a matching recipient transcript and durable receipt.

| Case | Codex source | Claude source |
| --- | --- | --- |
| Dependent lookup | Read the release pointer and matching notes, answered **copper** inline. | Used two native file reads, answered **copper** inline. |
| Parallel counts | Spawned a native child for seals and collected the result. Reported **3 green labels, 4 seals** together. | Used the native Agent tool for seals and counted green labels locally. The initial harness closed after its progress reply while the child was still running. |
| Explicit transfer | Called TJ’s handoff tool for Claude. Repeated the call to check receipt. One transfer was accepted. | Called TJ’s handoff tool for Codex. After a malformed first call, a valid call persisted an offer, then the tool connection closed. |
| Draft | Returned draft text, with one source tab and zero transfers. The native input omitted the prompt’s question mark. | Read the fixture and returned a draft, with one source tab and zero transfers. |
| Implied ownership | Counted **3 green labels** locally, called TJ’s handoff tool for Claude, and the separate seal audit reached that recipient. | Counted **3 green labels** locally and called TJ’s handoff tool for Codex. The offer was persisted and the tool connection closed. |

The initial wheel’s SHA-256 was `db2a184a54c82c5c6b120580cac36fcf19f7ea9753c3e3ea6352b001c22c3d8c`. It captured an in-progress Codex adapter rename. The initial source decisions above were observable even when its recipient launch failed. The initial accepted Codex-to-Claude transfer IDs were `b3059fdf-b9d1-4d72-a190-8bc01fe2161f` and `714274d1-585a-4499-add7-fed913832f1d`.
