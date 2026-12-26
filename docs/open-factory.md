# Project workflows and historical replays

Use a project workflow when the same instructions, review questions or regression scenarios keep coming up. Keep the definition under version control. Shiftkiln uses a small local profile of [Open Factory v0.2.0](https://github.com/warpdotdev/open-factory-spec/blob/main/SPEC.md). The desktop and CLI use the same parser, queue and worker.

## Try a workflow

In a **trusted** Git repository, register your own check first. Skip the first command if the project is already connected. Replace `demo/orchard` with your repository identity.

```sh
shiftkiln init . --check 'cargo test --locked'
shiftkiln factory init --repository demo/orchard
shiftkiln factory validate
```

Read the generated `.shiftkiln/factory.yaml` and `workers/*/worker.md`. In **Settings**, find your repository and choose **Review factory**. Expand a workflow to see which text goes to the implementer and reviewer. After checking the displayed version, choose **Activate for new tasks**. Opening the page, validating files or previewing cases uses no model sessions.

![An active project factory showing its default and design workflows, required approval and a layout replay.](interface/factory.png)

The equivalent CLI commands work from the project root.

```sh
shiftkiln factory import
shiftkiln --json factory show
shiftkiln add 'Keep filters reachable' --route default --key filter-layout-v1
shiftkiln factory export ../orchard-workflow
shiftkiln factory remove
```

- `init` and `export` require a new directory. Export writes just the normalized definition. It excludes tasks, repository contents, credentials, executable checks, screenshots and local state. Review the text before sharing it.
- `validate [folder]` and `import [folder]` default to `.shiftkiln`. `import`, `show`, `export`, `remove` and the benchmark commands accept `--repo PATH`. The owner chooses the local repository. Its network remote is never consulted.
- `import --expect SHA256` checks the full fingerprint returned by `validate`. The desktop also checks that the active version has not changed since opening the page. A file edit alone cannot activate new guidance. Reopen and import it deliberately.
- Each task retains its selected route, guidance, fingerprint, implementation provider and registered checks. A replacement or removal affects new tasks. A confirmed correction retains the original route. Keep earlier definitions in Git to reconstruct a full historical suite.
- `add --expect-factory SHA256` rejects a stale workflow. An empty string requires a project with no active workflow. Omit `--route` to use `default`. An unknown route fails.

**Check the instructions before importing.** Workflow guidance can be sent to the selected provider and to OpenAI for review. Role-specific instructions are included only in the respective prompt. The model can still read repository files. Keep secrets out. Repository checks and Try commands can execute code changed by an agent. Only the owner registers trusted commands. See [provider boundaries and storage](provider.md).

## Route a task and wait for a human

The generated starter uses one implementation and one independent review. To add a second path, replace its `blueprint` with this example. Keep the generated workers.

```yaml
blueprint:
  worker: foreman
  start:
    to:
      - {stage: layout, when: route is design}
      - {stage: implement, when: otherwise}
  stages:
    implement:
      worker: builder
      prompt: Add a regression test for the smallest reproducible case.
      to: review
    review:
      worker: reviewer
      prompt: Inspect the checked diff and regression coverage.
      to: end
    layout:
      worker: builder
      prompt: Exercise the smallest window and keyboard path.
      to: inspect
    inspect:
      worker: reviewer
      prompt: Verify hit targets, text wrapping and focus order.
      gates:
        accept:
          prompt: Try the compact layout before building on this commit.
          outputs: accepted
      to: end
```

Validate and import again. Choose **design** under **Workflow** in New task, or run the following.

```sh
shiftkiln add 'Reflow the filter panel' --route design \
  --step 'Shrink the window and follow the controls with Tab.'
```

Assume this creates task 7. A task with `--after 7` waits for the checked commit **and** your acceptance. After the automated review, open task 7 in **Finished**, [try the result](human-review.md) and check each step. Choose **Accept revision** to release its dependents. Unrelated branches can proceed during the review.

Only an explicitly confirmed correction can build directly on the unaccepted result. New dependents follow that correction and wait for its acceptance. If the correction is cancelled, reopen the original review with **Restart review** and decide how to proceed. A review restarted after a dependent worktree was prepared cannot move that worktree to another commit. No step merges or publishes a result.

### Specialist guidance

The foreman body supplies shared instructions. The scheduler selects an explicit route locally. It starts no foreman session. Give an implementation stage its own worker by setting `worker: layout-builder` and adding `workers/layout-builder/worker.md`.

```markdown
---
workerRole: implement
harness:
  type: claude-code
---
Test keyboard navigation and focus restoration at the smallest supported width.
```

Omit `harness` to use the owner's implementation choice. An explicit harness must match it. Codex is the primary independent reviewer on every path. Only the owner can allow [Claude review fallback](agent-settings.md#review-fallback). A mismatch blocks submission. A workflow cannot switch providers, bypass usage checks or choose model flags.

By default an imported workflow keeps a separate review. Only the owner can choose **Apply to project workflows** in [agent settings](agent-settings.md). This permits the project's review text to be sent to the implementer as criteria. It can change the effective review path on ungated tasks, including those with a Codex review worker. The stored definition and fingerprint are unchanged. Human gates, combined work, corrections and replays retain a separate review. Benchmark replays always keep Codex.

Use `skills/<id>/SKILL.md` for both roles or `workers/<worker>/skills/<id>/SKILL.md` for one worker. A local skill overrides the shared skill of the same name. Give it frontmatter with `name` matching the directory and a nonempty `description`, followed by the instructions. A stage prompt can also be `{file: stages/layout.md}`. The guidance limit is 16 KiB per role, including shared text, the worker, stage and skills.

## Join independent branches

Use separate tasks for changes that each pass from the same base. A new task can name 1–16 different prerequisites from one project.

```sh
shiftkiln add 'Exercise filters during export' --after 7 --after 8
shiftkiln plan
```

Assume the new task is 9. Once both prerequisites are approved, the plan says `integration`. Combine the commits in a branch you control and inspect the result. Supply that commit with `shiftkiln integrate 9 "$(git rev-parse HEAD)"` or choose **Check combined HEAD** in task 9. This operation pins an existing commit. It leaves your index and working files alone.

Git must find every prerequisite commit in that history. A squash or cherry-pick lacks the required ancestry. Shiftkiln runs the full registered check on the combined tree before asking a model to work. A failure holds the task with an integration log. Fix the environment and retry without a note, or cancel and requeue with a different base. After implementation, the usual checks and independent review still run.

## Save a regression draft

When a defect recurs, open the held or completed task and choose **Save regression draft**. The CLI equivalent is `shiftkiln bench draft 7`. The project needs an active factory, a matching route and a locally available starting commit. A draft cannot change your workflow, start a replay or submit another task.

The new private directory contains two parts.

- `notes.json` records the source task, starting commit, candidate tree, result commit when available, reason, last check and workflow and check fingerprints. Keep these notes local.
- `draft/benchmarks/regression-7/` contains a validated suite and one case. The prompt starts with the title. Success criteria come from the explicit acceptance text or first owner-entered step. A missing expectation gets a reminder to write one. The files use JSON syntax, which the YAML loader accepts. Original prompts, agent reports, fix notes, screenshots and logs stay out of the draft.

Edit the case to describe one observable outcome. Check that the failure happens at the pinned starting commit and that the fix resolves it. Review all text for private material before copying the suite into your project definition. If you decide to adopt the case, validate and preview that definition before importing it. Plan a replay separately and review the pinned provider and check command before spending usage.

## Replay a historical case

Start with a small case whose behavior you can verify. Capture its **starting** commit locally, before the fix. Keep the registered check independent of the change where possible. For the design example above, create `.shiftkiln/benchmarks/layout/suite.yaml`.

```yaml
name: Layout regressions
scopeMode: task
tasks: [filters]
configurations:
  - name: general
  - name: focused
    x-shiftkiln:
      route: design
```

Create `.shiftkiln/benchmarks/layout/tasks/filters.yaml`. Use your declared repository and replace the sample SHA with a local commit.

```yaml
title: Keep filters reachable
prompt: Restore keyboard access to the filter list after reopening the panel.
successCriteria: A regression test covers keyboard access and selection restoration.
startingRepoRefs:
  - github.com:demo/orchard@0123456789012345678901234567890123456789
x-shiftkiln:
  route: default
  steps:
    - Reopen the filter panel. The same entry is selected.
```

A suite contains 1–32 named cases. A configuration can override their route. Without a configuration override each case uses its own route or `default`. A suite with no configurations gets one named `default`. Pinned commits must exist locally. Shiftkiln never fetches them.

```sh
shiftkiln factory validate
shiftkiln factory import
shiftkiln --json bench plan layout --variant focused --case filters
```

Review the base, route, implementer, approval requirement, definition fingerprint and check fingerprint. In **Settings → View factory**, preview a configuration and optionally choose **Only this case**. **Queue replay** creates work that can use your subscriptions immediately if the queue is running.

```sh
shiftkiln bench queue layout --variant focused --case filters --run focused-01
shiftkiln bench report --run focused-01 --score
shiftkiln --json bench report --score
```

- Omit `--case` to preview or queue all cases in one configuration. Use a new run label for a new trial. An identical submission with the same label and project returns the original IDs. A conflicting reuse fails. The whole selection is added in a single transaction.
- For scripts, pass the preview's `fingerprint`, `checks` and `implementer` as `--expect`, `--expect-checks` and `--expect-implementer`. The check fingerprint covers registered command strings and failure-hint consent. It cannot detect a changed executable at the same path. Record tool versions, simulator settings and the trusted check revision separately.
- Each replay has a new queue ID, branch and worktree. Checks receive `SHIFTKILN_BENCHMARK_SUITE`, `SHIFTKILN_BENCHMARK_CASE` and `SHIFTKILN_BENCHMARK_VARIANT`. Map known cases to required tests in trusted code. Never evaluate an environment value as a command.
- Preview, validation and reporting are offline. Queueing never changes pause, schedule, thresholds or parallelism. The usual worker, quotas, review and repair rules apply. A run name is local to a project.

### Compare two runs

To evaluate a change to the worker guidance, keep the case and checks fixed. After both runs exist, use `shiftkiln bench compare general-01 focused-01` or add `--json`. Pairing uses suite and case IDs, so task numbers and completion order can differ. The comparison rejects different selections, commits, case instructions, check registrations and implementation providers. It permits different workflows and role instructions. Each pair includes both records. The candidate minus baseline change in calls, repairs, check count and elapsed time is `null` until both have verified commits.

### Reading results

In both report and compare, `owner_clarification` is true when the task has a nonblank owner note stored from a retry. Plain output marks that task ID with `(owner clarification)`. Neither command prints the note. A question alone leaves the flag false. A stored reply can change the agent’s input, but the flag cannot tell you whether the agent used it or whether other help occurred. It does not affect pairing, scores or deltas.

Compare the same case, base and check setup across runs. Include unfinished work. The report retains per-case checks, failed checks, repairs, time spent in steps, provider attempts and token-report coverage after the 256-event Activity window rolls over. Time excludes queue waits and usage probes. A missing token report stays unknown. Counts cannot establish exact subscription savings.

`--score` adds three local observations. `verified` becomes true after checks, review and commit or false on cancellation. `first_pass` describes a verified commit with one implementation and no repairs, failures, interruptions, questions or limits. `accepted` records an owner's acceptance or confirmed request for changes. Missing evidence is `null`. A held case can still be retried. A correction is a separate task. These observations use no grading model.

## Profile boundary

This is an explicitly limited reader and writer for [Open Factory](https://github.com/warpdotdev/open-factory-spec). Use `schemaVersion: "0.2.0"`, one `owner/name` repository, `workerDefaults: {}`, a local foreman and implementation → review → end. A start selects a single stage or up to 12 branches using `route is <id>` and a final `otherwise`. The local runtime interprets `gates.accept` after a verified commit and `x-shiftkiln` for replay routes and checklist steps. Other runtimes may interpret those choices differently.

Keep this directory dedicated to the definition. Use regular UTF-8 documents, up to 32 KiB each, 256 KiB total and 256 entries. Identifiers use 1–64 ASCII letters, digits, dots, hyphens or underscores, starting with a letter or digit. The reader normalizes line endings and rejects symbolic links, unreferenced files, unsupported fields and invalid references. Inheritance, arbitrary conditions, hooks, shell runners, credential blocks, remote execution, model overrides and custom scorers are outside this profile. The desktop expects the project folder `.shiftkiln`. The CLI can read or export another directory.
