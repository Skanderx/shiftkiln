# Choose how many calls a task needs

Open [**Settings → Review**](interface/settings.png). The review mode applies to new tasks. Existing tasks keep their implementer and review mode through waits, repairs and restarts. Local verification and human acceptance gates still apply.

Use [**Compare all**](interface/settings-compare.png) to read the pros and cons of each option without changing your choices. **Show selected** returns to your draft. Only **Save settings** applies edits.

The usage example updates as you type. An 80% Claude limit aims to leave 20% of that plan for you. A 100% limit leaves no planned reserve. A call already in progress can exceed the target.

| Review | Use it for | A successful first attempt |
| --- | --- | --- |
| **Independent** (default) | Code that benefits from a second opinion | Implementation, then a fresh read-only call with Codex by default |
| **Same session** | Routine edits you can verify with good local checks | One Claude or Codex call covers implementation and self-review |
| **By risk** | Queues with a mix of documentation and code | The worker accepts same-session review for small documentation edits and requests independent review otherwise |

For a first trial, leave research off and try **Same session** on a small task with a clear acceptance test. Check the recipient line before submitting. Its planned call count covers a successful first attempt, including research when selected. Repairs, questions and new attempts after an interruption can add calls. The task detail identifies the review path. Use **Activity** to see actual calls and reported tokens. A smaller call count does not guarantee a particular token saving.

## Review fallback

The default is **Wait for Codex**. If you select **Use Claude** under **If Codex reaches its usage limit**, save the setting to allow Claude Sonnet to take independent reviews. This includes reviews already waiting, reviews required by project workflows and a separate review of Claude’s own implementation. The setting permits sending the task, selected specs, staged diff, review instructions and project context to Anthropic even if Codex wrote the change.

```sh
shiftkiln agents --claude-review-fallback on
shiftkiln agents --claude-review-fallback off
```

Shiftkiln needs a confirmed Codex usage window at your threshold with a future reset. Claude must pass its own account and usage checks. When both providers are limited the worker rechecks at the earlier opportunity within your work hours. Codex gets priority again after reset. Disabling fallback during a probe prevents the call. An admitted review finishes with its original provider.

This never switches research, implementation, repairs or same-session reviews. Login problems, ambiguous meters, review findings and held tasks still need their usual resolution. Benchmark replays keep their fixed reviewer. A binary, unreadable or larger than 256 KiB diff waits for Codex because the file-only reviewer needs the complete patch. Local checks and human gates still apply.

## What counts as review

The implementer re-reads the edits, checks them against the goal and a failure case, fixes defects and reports a concrete observation. The model has seen its own solution and can miss its own mistakes. The host requires a separate self-review line alongside the implementation summary. It cannot prove how carefully the model read the code. Missing evidence holds an eligible task for inspection.

Each receipt belongs to a specific Git tree and attempt. The host still runs the quick check when configured, verifies the full check and confirms that the tree has stayed unchanged. A repair needs fresh evidence. Self-review never sets the independent approval flag. A manual **Check existing edits** handoff from a blocked Claude task always goes through Codex.

**By risk** uses local Git objects and adds no classification call. It allows up to four added or modified regular files, 80 total added plus removed lines and 16 KiB per before/after file. Only plain UTF-8 text in root `README.md`, `README.txt` and visible `.md` or `.txt` files under `docs/` qualifies. Hidden paths, common agent instruction and security files, binary data, deletions, mode changes and uncertain results take the independent path. This is a routing rule, with no permission to merge or push.

**Project workflows** retain independent review by default. To use the selected mode with an imported workflow, select **Apply to project workflows**. That permits sending its review instructions to the implementer, including Anthropic if Claude implements. Routes with an owner acceptance gate, combined branches, corrections and benchmark replays always use independent review. The workflow files stay unchanged.

## Research only when it helps

Enable **Codebase research → Read-only scan**, or choose **Research first** for a single new task. A separate session looks for relevant files and tests before implementation. It uses Claude Haiku for Claude tasks and GPT-6 Luna for Codex tasks. Each scan can take up to five minutes and costs an extra call. The worker checks quota again before implementation. An unavailable model holds the task instead of sending it to another provider.

The worker verifies the clean base before and after the scan. Only the first 1,800 characters of notes pass to the implementer as untrusted context. Repairs reuse them. Research does not replace a check or approve anything.

## Ask while the worker continues

Open [**Foreman**](interface/foreman.png) in the queue (**Brief** on the smallest windows). The local view shows active steps, a task needing attention, capacity and what can run next. **Copy brief** gives your existing assistant a short status update. Opening or copying it never calls a model.

For an optional question, select **Claude** or **Codex** under **Settings → Foreman**. Choose the provider that is usually idle. Each explicit question makes one short call to that provider's lightweight model. The question and a status snapshot go to that provider. The snapshot contains task numbers, phases, timing, counts, provider limits, last observed peak percentages, refresh times and verification flags. It omits task titles, prompts, repository names, paths, logs and model replies. Keep sensitive details out of the question itself.

The answer is advisory. Shiftkiln starts the CLI in an empty temporary directory with tools restricted and a 30-second deadline. It cannot edit the queue through the answer. Shiftkiln stores no conversation on disk. The latest reply stays in the window. A busy provider, pause, closed work window or usage limit leaves local status available. Questions do not reserve a worker slot. The same provider's next preflight may wait briefly for an already admitted question.

## CLI

```sh
# Inspect preferences and the redacted queue without model calls.
shiftkiln --json agents
shiftkiln --json foreman
shiftkiln foreman 12

# Owner choices for future tasks.
shiftkiln agents --review same-session --research off
shiftkiln agents --include-workflows on
shiftkiln agents --review by-risk

# Choose a scan for this task only.
shiftkiln add "Map the parser boundary and handle blank lines" --research on

# Enable explicit questions and read a question from stdin.
shiftkiln agents --foreman claude
printf '%s\n' 'What can start next?' | shiftkiln foreman --provider claude --ask -

# Restore the defaults for future work.
shiftkiln agents --review independent --research off --include-workflows off --foreman local
```

See the [CLI contract](agent-cli.md) for submission guards, [provider guide](provider.md) for login and quotas and [workflow profile](open-factory.md) for project rules.
