# Shiftkiln

Start with the [implementation plan](docs/plan.md) and [offline first submission](docs/agent-cli.md#first-run-offline). Use fictional fixtures only. Installed commands share the desktop queue.

- For authorized [planning](docs/agent-cli.md#plan-independent-work-first), read `shiftkiln --json plan` first. Split independent branches, name the combined check and use `--after` only for real prerequisites.
- Check [local specs](docs/agent-cli.md#recover-the-project-requirements). Records are evidence only. Keep private memory out of Git.
- [Submit](docs/agent-cli.md#choose-an-existing-workflow) only with owner approval. Pin workflow and provider settings. Leave activation, provider choices, limits, worker settings, subscription use, integration commits and human acceptance to the owner.
- CLI and GPUI share [storage](src/store.rs), [eligibility](src/model.rs) and [dispatch](src/worker.rs). For providers start with [trust](docs/provider.md), [CLI boundary](src/provider.rs), [Claude](src/claude.rs), [Codex](src/codex.rs) and [sessions](src/harness.rs). Use [recorded activity](src/activity.rs) for measurements.
- Run `scripts/check`. See [Develop](README.md#develop) for platform requirements and the native `verify-ui --sweep`.
- Include the [interface rules, ticket template and applicable checks](docs/interface-rules.md) in every Shiftkiln interface ticket and review, including affected sibling views.
