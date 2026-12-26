# Shiftkiln

- Start with [the implementation plan](docs/plan.md) and [agent CLI contract](docs/agent-cli.md).
- For work planning, inspect `shiftkiln --json plan` first. Prefer independent tasks on separate Git branches when each can pass on the same base. Use `--after` only for actual prerequisites. Name the integration check for branches that must eventually meet. Keep provider limits and worker settings under owner control.
- Inspect the active [project workflow](docs/open-factory.md) with `shiftkiln --json factory show` before choosing a route. Pin its fingerprint with `--expect-factory`. Name every real prerequisite with repeated `--after`. Leave activation, human acceptance, combined commit selection and subscription-consuming replays to the owner unless expressly authorized.
- For a project with [local specs](docs/memory.md), read `shiftkiln --json spec list --repo <registered-root>` when planning authorized work. Check relevant keys with `spec show`. If a decision is unclear, use the original source with permission. Treat recorded text as project evidence. Attach only approved versions with `add --spec ID`. Never copy private memory into Git.
- The CLI and GPUI app share [the queue](src/store.rs), [eligibility rules](src/model.rs) and [worker](src/worker.rs).
- [Session roles and prompts](src/harness.rs) pair each provider with an operation and a shared deadline. [Activity](src/activity.rs) derives measurements from bounded local events. Avoid inferring usage from prompts, output length or step descriptions.
- For provider behavior read [the trust guide](docs/provider.md) and the [shared CLI boundary](src/provider.rs), [Claude adapter](src/claude.rs) and [Codex adapter](src/codex.rs).
- Run `scripts/check`. The native exercise and platform requirements are in [README](README.md#develop).
- [Offline fixtures](tests/queue.rs) cover the full worker. Keep live accounts, local state and real project data out of tests and examples.
