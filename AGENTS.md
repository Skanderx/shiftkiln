# Shiftkiln

- Start with [the implementation plan](docs/plan.md) and [agent CLI contract](docs/agent-cli.md).
- The CLI and GPUI app share [the queue](src/store.rs), [eligibility rules](src/model.rs) and [worker](src/worker.rs).
- [Session roles and prompts](src/harness.rs) pair each provider with an operation and a shared deadline. [Activity](src/activity.rs) derives measurements from bounded local events. Avoid inferring usage from prompts, output length or step descriptions.
- For provider behavior read [the trust guide](docs/provider.md) and the [shared CLI boundary](src/provider.rs), [Claude adapter](src/claude.rs) and [Codex adapter](src/codex.rs).
- Run `scripts/check`. The native exercise and platform requirements are in [README](README.md#develop).
- [Offline fixtures](tests/queue.rs) cover the full worker. Keep live accounts, local state and real project data out of tests and examples.
