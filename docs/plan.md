# Implementation plan

The goal is one small local tool for a developer who wants to queue coding work, bound model usage, and return to inspectable changes. A single Rust library owns policy. The Mac desktop app and command line are clients of that library. One worker takes the oldest runnable task, skipping work that needs an unfinished prerequisite or an unavailable provider.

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
| [What every Agent Harness is missing](https://glass.ramp.com/news/what-every-agent-harness-is-missing) | Keep provider dispatch and role-specific context in the [headless harness](../src/harness.rs). Keep admission, Git verification and storage independent of prompts and the native window. |
| [Unhobbling agent harnesses](https://claude.dev/blog/unhobbling-agent-harnesses/) | State the goal, success criteria, real deadline and tooling boundaries. Ask for missing decisions, skip duplicate checks, and measure outcomes and token coverage from actual attempts. |

[GPUI](https://github.com/zed-industries/gpui) supplies the native window and renderer. [GPUI Base](https://github.com/longbridge/gpui-kit) supplies accessible input and button primitives. The renderer also lets us verify real interactions offline.

## Build sequence and acceptance checks

1. **Define the local queue.** [Model](../src/model.rs) and [storage](../src/store.rs) keep the schedule, usage, active phase, tasks and recent events together. A separate worker lease allows concurrent status, pause and enqueue operations. Test concurrent submissions with the same idempotency key and conflicting settings edits.
2. **Bound dispatch.** The [worker](../src/worker.rs) checks pause, schedule and quota before a model step, then checks eligibility again after the provider probe. Sleep while blocked. Exercise overnight windows, daylight saving changes, delayed readings, shutdown during a probe and automatic wake after reset.
3. **Make progress verifiable.** Pin an independent task's base at submission. Start dependent work only from an approved commit. [Git operations](../src/worktree.rs) compare the working tree and index to the checked tree. [Local checks](../src/check.rs) have deadlines and bounded logs. Verify drift, empty revisions, unexpected branches, timeouts and interrupted commits.
4. **Keep the provider boundary narrow.** The [Claude adapter](../src/claude.rs) can implement and revise. The [Codex adapter](../src/codex.rs) can implement and always reviews in a separate session. Each uses the owner’s installed CLI. Reject unsupported identities, ambiguous meters, incomplete turns and invalid verdicts. Test with [offline Claude](../tests/claude_fixture.py) and [offline Codex](../tests/codex_fixture.py) in real temporary Git repositories.
5. **Make both clients usable.** The [CLI](../src/main.rs) supports JSON, stdin and idempotent task submissions. The [desktop app](../src/desktop/mod.rs) exposes the next action, schedule, measured limits, waiting reasons, review results and task files. [Native checks](../examples/verify_ui.rs) exercise clicks, keyboard shortcuts, focus, empty states and compact windows.
6. **Ship from the same checks.** [CI](../.github/workflows/check.yml) runs [scripts/check](../scripts/check) on Linux and macOS. The native Metal exercise is separate so hosted runners can build and test without a GPU. The [package script](../scripts/package-macos) builds a locally signed app with the same CLI.

## Two-provider acceptance criteria

- Pin the implementer at enqueue and keep it through retries, one permitted repair and changes to the default. Treat version 1 tasks as Codex tasks. Test duplicate keys and a default change while drafting.
- Give each provider its own threshold, meter, stale-reading backoff and blocking reason. Serialize checks for a single provider while keeping pause and the other provider responsive. Test a delayed high reading against an overlapping worker.
- Keep local checks outside the model and retain their evidence. If review must wait for Codex, resume at the checked tree. If the reviewer requests a repair, return the findings to the pinned implementer. No automatic fallback or account rotation.
- Verify the [desktop](../examples/verify_ui.rs) at full and compact sizes with synthetic account data. Exercise the worker in [CLI tests](../tests/queue.rs) without real credentials. A live integration check is separate from public CI and can use subscription capacity.

## How to evaluate a harness change

Roles are compiled into the app. Each pairs an instruction builder and a permitted CLI operation with the provider used for admission. Repositories cannot load executable plugins. An independent read-only review remains the owner's final quality check. There are no intermediate grading calls or mandatory subagent steps.

Use `scripts/check` to exercise the [offline scenarios](../tests/queue.rs) with real Git trees and deterministic provider responses. Compare outcomes, model attempts and checks for each case. The two CLI fixtures log the operations they receive, so the assertions can catch an unwanted call even if it fails.

- Complete work should pass the checks and one review. One genuine check failure can trigger one repair. Identical quick and full commands should run once.
- An implementation asking a question after a partial edit must stay held with zero checks or reviews. A blocked review should be able to resume without a second implementation.
- Missing host tools should cost no model attempt. A check stopped by a signal must leave the checked files available for retry.
- Older events and missing token reports must stay distinguishable from measured zeroes. `shiftkiln --json stats ID` gives the [local measurements](agent-cli.md#read-recent-results-without-a-provider-call) for one task.

The fixtures verify control flow. To assess model quality, use comparable real tasks and an independent check of the resulting behavior. Record provider and CLI versions, base commit, acceptance criteria and token-report coverage. Compare like-for-like successful results and count failed attempts too. Cached input and elapsed time alone cannot measure subscription savings.

## Boundaries

There is no hosted service, account pool, automatic merge, unattended push, model-based scheduler or MCP listener. A daily schedule works while the app or worker is running. A provider’s threshold applies to every recognized usage window for that provider. A single worker makes each dispatch decision easy to explain.

Before adding concurrency or another provider, measure time per approved task, repeated failures on identical bases, calls made while blocked and time spent in checks. Keep prerequisite completion separate from completion of the requested outcome. A faster queue is only useful if the verified work is correct.
