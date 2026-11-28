# Evaluate routing with native models

Run these cases when changing TJ's injected routing instructions or handoff tool. Use an installed candidate wheel, a disposable project, isolated TJ state and native profiles authenticated through the provider. Record the wheel revision, CLI versions, model, effort, operating system and terminal transport. Use a fresh source conversation and project for every case. Keep publisher instructions and agent-specific project files out of the fixture.

From the checkout, supply a new project directory, the source host, and the case name. The command creates a Git project with the fixture files and prints the prompt.

```sh
uv run --locked python scripts/routing-eval/prepare.py routing-example codex dependent
```

In a Kitty window with remote control enabled, start `tj codex` or `tj claude` there and enter the printed request. Give the source its normal native tools, including native subagents and the injected handoff tool. Keep the expected result out of the conversation. Exercise every case on each host.

For each run, save the source session ID, actual tool calls, source answer and any native child ID/result. For an ownership transfer, record its ID and query `tj workflow status ITEM` in the disposable project. Compare the receiver's host and thread with its native transcript and verify the assignment reached that thread. For a background native child, keep the source open past its first end-of-turn until the native completion callback and the parent’s consolidated answer arrive, or record the observation timeout. A source claim or opened tab alone leaves delivery unverified. For cases without a transfer, check the before/after transfer count in the disposable state. Compare the observation with the case's `expected` field. Record blocked launches, model failures and transport failures separately so that none counts as a successful routing decision.

A single run records an observation for that model and profile. Repeat after model or client changes. A scripted model endpoint can exercise transport but cannot establish which tool a model chooses for an ordinary request.

The [recorded native runs](RESULTS.md) include the original observations and any replacement runs.
