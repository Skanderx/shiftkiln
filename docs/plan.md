# Implementation plan

The goal is one small local tool for a developer who wants to queue coding work, bound model usage, and return to inspectable changes. A single Rust library owns policy. The Mac desktop app and command line are clients of that library. One worker runs tasks in order, skipping those waiting for a prerequisite.

## What shaped the design

A retrospective of long coding runs surfaced repeated repairs, long inactive periods, repeated expensive verification and ambiguity over what had actually finished. Historical logs stay private. The articles below shaped the design. They offer engineering ideas. Only [provider documentation](provider.md#provider-policy-decisions) informs the supported authentication path.

| Reading | Applied decision |
| --- | --- |
| [So, you want to build a software factory](https://x.com/i/status/2115862731610107965) | Keep one queue, one work policy and a local record of what passed. Every task names a concrete result. |
| [Addressing the code review bottleneck](https://x.com/i/status/2118411592627052937) | Ask a fresh reviewer about the checked diff. Require actionable findings and stop after one repair. |
| [Optimizing Repositories for Coding Agents](https://x.com/i/status/2130963806859796921) | Use explicit task phases, a policy evaluated at a supplied time and a common check command for developers and CI. |
| [How to stop your autoresearch loop from cheating](https://x.com/i/status/2033971089853059414) | Keep checks, retry limits and the expected Git tree in the worker. A model's summary cannot mark work done. |
| [gpt-5.6-sol without hitting limits](https://x.com/i/status/2076078865060151465) | Treat overshoot as a risk. Use actual CLI measurements and avoid assuming every account has the same windows. |
| [Using LLM-as-a-judge to score and improve your software factory](https://x.com/i/status/2130381209163170159) | Record step durations, holds and outcomes first. Measure where time goes without adding a model call to score every turn. |

[GPUI](https://github.com/zed-industries/gpui) supplies the native window and renderer. [GPUI Base](https://github.com/longbridge/gpui-kit) supplies accessible input and button primitives. The renderer also lets us verify real interactions offline.

## Build sequence and acceptance checks

1. **Define the local queue.** [Model](../src/model.rs) and [storage](../src/store.rs) keep the schedule, usage, active phase, tasks and recent events together. A separate worker lease allows concurrent status, pause and enqueue operations. Test concurrent submissions with the same idempotency key and conflicting settings edits.
2. **Bound dispatch.** The [worker](../src/worker.rs) checks pause, schedule and quota before a model step, then checks eligibility again after the provider probe. Sleep while blocked. Exercise overnight windows, daylight saving changes, delayed readings, shutdown during a probe and automatic wake after reset.
3. **Make progress verifiable.** Pin an independent task's base at submission. Start dependent work only from an approved commit. [Git operations](../src/worktree.rs) compare the working tree and index to the checked tree. [Local checks](../src/check.rs) have deadlines and bounded logs. Verify drift, empty revisions, unexpected branches, timeouts and interrupted commits.
4. **Keep the provider boundary narrow.** The [Codex adapter](../src/codex.rs) reads account metadata and runs fresh implementation and review sessions through the installed executable. Reject unexpected identities, missing meters and invalid verdicts. Test with an [offline provider](../tests/codex_fixture.py) in real temporary Git repositories.
5. **Make both clients usable.** The [CLI](../src/main.rs) supports JSON, stdin and idempotent task submissions. The [desktop app](../src/desktop/mod.rs) exposes the next action, schedule, measured limits, waiting reasons, review results and task files. [Native checks](../examples/verify_ui.rs) exercise clicks, keyboard shortcuts, focus, empty states and compact windows.
6. **Ship from the same checks.** [CI](../.github/workflows/check.yml) runs [scripts/check](../scripts/check) on Linux and macOS. The native Metal exercise is separate so hosted runners can build and test without a GPU. The [package script](../scripts/package-macos) builds a locally signed app with the same CLI.

## Boundaries

There is no hosted service, account pool, automatic merge, unattended push, model-based scheduler or MCP listener. A daily schedule works while the app or worker is running. One threshold applies to every standard Codex usage window. A single worker makes each dispatch decision easy to explain.

Before adding concurrency or another provider, measure time per approved task, repeated failures on identical bases, calls made while blocked and time spent in checks. Keep prerequisite completion separate from completion of the requested outcome. A faster queue is only useful if the verified work is correct.
