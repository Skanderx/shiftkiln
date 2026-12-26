# Provider, usage and trust

Shiftkiln is a single-user tool for local development. It launches the official CLI programs that you install and sign in to yourself. It offers no hosted account service, credential sharing, subscription resale or remote transport. The MIT license covers Shiftkiln’s source. Your account agreements and provider policies govern access to the models.

## Supported setup

| Role | Install and sign in | Check the login and meter |
| --- | --- | --- |
| Optional implementation, revisions and fallback reviews | [Claude Code](https://code.claude.com/docs/en/setup) and `claude auth login` | `shiftkiln usage --provider claude` |
| Independent reviews and default implementation | [Codex CLI](https://developers.openai.com/codex/cli/) and `codex login` | `shiftkiln usage --provider codex` |

Select the default for new submissions using **Settings** or `shiftkiln implementer claude`. Use `shiftkiln implementer codex` to return to Codex. The worker saves the choice with the task and uses it for any revisions. The implementer stays fixed. Independent approval comes from a separate read-only session with Codex or, with owner consent during a confirmed Codex usage wait, Claude. With Claude implementation and independent review, both Anthropic and OpenAI can receive task and project context, including the implementation summary and findings for a revision. A Claude same-session task stays with Anthropic unless the owner explicitly hands incomplete edits to a separate reviewer.

- **Claude Code** was exercised with version 2.1.332 and a Pro subscription. The [adapter](../src/claude.rs) checks for a first-party Claude account on a Pro, Max, Ultra, Team or Enterprise plan. The CLI must confirm included usage and supply the required reports. Other plans and organizations may have different reports or admin policies. A plan name alone never authorizes work.
- **Codex** was exercised with version 0.177.3. The [adapter](../src/codex.rs) uses a personal ChatGPT subscription and selects the file-backed CLI login for both metering and execution. Keyring-only profiles, API-key logins, externally supplied tokens, free plans and organization accounts are outside this version’s supported Codex setup.
- The **worker’s environment** matters. A Mac app launched with `open` from an agent or shell can inherit its `CODEX_HOME` or `CLAUDE_CONFIG_DIR`. A successful `shiftkiln usage` checks the calling terminal’s profile. The worker checks again with its own profile before starting a turn.
- If Codex is signed in but Shiftkiln cannot verify a personal subscription, check which workspace the CLI is using. A successful `codex login status` confirms a login. Run `shiftkiln usage --provider codex` with the intended profile to check whether Shiftkiln can use it. The error leaves the account, plan and profile path private.
- If a terminal check succeeds while the worker reports a login error, quit the worker normally and reopen Shiftkiln with the intended profile. For example, if you verified your standard personal Codex profile at `~/.codex`, run `open --env CODEX_HOME="$HOME/.codex" "$HOME/Applications/Shiftkiln.app"`. For a foreground worker, use the same absolute profile directory for the check and `shiftkiln run`. Shiftkiln never switches profiles for you.
- Finder does not read your shell profile. Shiftkiln also looks in `~/.local/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. For version managers, start the worker from a terminal with the correct PATH.
- The [shared process launcher](../src/provider.rs) forwards a short list of environment variables, excluding API keys, tokens and provider endpoints. The CLIs handle login, credential storage and refresh. Shiftkiln reads no auth files and accepts no credentials.

## How metering works

**Claude.** The worker runs `claude auth status --json` and asks the CLI for its built-in [`/usage` report](https://code.claude.com/docs/en/commands) in a temporary directory with tools disabled. The [result](https://code.claude.com/docs/en/agent-sdk/typescript#sdkresultmessage) must identify a local usage command with zero model turns, API time and reported cost. The worker reads the English session and all-models weekly percentages and an optional Sonnet weekly window. Shiftkiln accepts the original format and the elapsed session and week labels reported by Claude Code 2.1.352. It reads the explicit reset time in the CLI’s time zone. Elapsed time alone never authorizes a restart. A session with zero usage can lack a reset time. This is a human-readable report inside JSON. Changes in wording, unknown windows, unsupported locales or missing data may stop dispatch. Check `/usage` directly in Claude Code when troubleshooting.

**Codex.** The worker starts `codex app-server --listen stdio://` in a temporary directory. It requests `account/read` and `account/rateLimits/read`, then closes the process. No network port is opened. The adapter validates the login and standard Codex bucket. It handles both primary and secondary windows, including a single weekly window if that is all the provider reports. An explicit provider refusal takes precedence over low percentages.

**Dispatch and recovery**

1. Before research, implementation, revision or independent review, the worker checks the relevant provider. It stores only window labels, percentages, reset times and an observation time from the report. A separate lock for each provider prevents overlapping usage checks from overwriting a newer reading. The queue remains available for edits.
2. Each provider has its own threshold, initially 85% used. At or above it, work for that provider waits until all exceeded windows have reset and the schedule is open. **The reset permits a new measurement.** Only a fresh reading below the threshold permits a model call. Pause, shutdown, limit and schedule changes take effect before dispatch.
3. The worker chooses the oldest runnable task. For example, when Codex is at its limit, a checked change can wait at review while another independent Claude implementation proceeds. When Codex becomes available, the worker verifies the saved tree again and resumes review. A prerequisite still needs an approved commit.
4. A just-expired report triggers retries after 15, 60 and 180 seconds. A further stale report, missing login, unavailable meter, conflicting data or exceeded limit without a reset time requires attention. Fix the cause and refresh the affected provider. If blocked, use **Retry usage** or `shiftkiln retry-usage --provider codex` (or `claude`). The worker keeps any manual pause, reset wait and other provider error. `shiftkiln resume` clears both provider errors and lifts a manual pause. An explicit pause always wins over a reset.
5. A recognized provider limit during a turn triggers another reading. A confirmed wait preserves the worktree and phase. Two consecutive mid-turn limit interruptions hold the task for inspection. Other execution failures do not trigger blind retries.

The threshold applies **before launching a model session**. One CLI invocation may make multiple requests. Shiftkiln cannot predict cost, stop at an exact percentage, account for concurrent clients instantly or guarantee zero credit use. It never buys credits or changes billing settings. Review your [Claude subscription](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan), [Codex plan and credit settings](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) and [shared limits](https://help.openai.com/en/articles/20001625-understanding-chatgpt-and-codex-shared-usage-limits). Local checks and an approved commit can finish without spending another model call.

## Provider policy decisions

Anthropic documents [subscription use with `claude -p`](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan) and [conditions for running Claude Code in products](https://code.claude.com/docs/en/legal-and-compliance#can-customers-offer-claude-code-in-their-products). Each end user signs in directly to the official, unmodified executable with their own account. Shiftkiln does not embed Claude login, modify the binary, change its authentication options or broker access. Running or preinstalling Claude Code in a product or service is subject to Anthropic’s [Commercial Terms](https://www.anthropic.com/legal/commercial-terms) and integration conditions unless otherwise agreed with Anthropic. Review them before distributing or operating an integration.

OpenAI documents [local and open-source app-server authentication](https://learn.chatgpt.com/docs/app-server#auth-endpoints) and [non-interactive Codex execution](https://learn.chatgpt.com/docs/non-interactive-mode). This project uses the existing local CLI login. OpenAI recommends its newer sign-in route for integrations and excludes commercial or hosted services from this authentication path. Do not repurpose this adapter for those services. Public CI runs exclusively against local fixtures.

## Trust model

**Use repositories, tasks and local executables you trust.** Separate Git worktrees keep edits away from the original checkout but share Git objects and references. Worktrees provide no OS-level security boundary. Use a separate OS account or isolated machine for work requiring stronger separation.

**Claude implementation.** Shiftkiln uses `claude --print --model sonnet` with [restricted and safe modes](https://code.claude.com/docs/en/cli-reference), session persistence off, no Chrome integration and an empty strict MCP configuration. It requests only Read, Glob, Grep, Edit and Write. The model can inspect and edit files. Shell commands, web tools and interactive approvals are unavailable. The host runs checks. Managed settings and hooks can still apply. Unexpected output, denied tools and incomplete turns hold the change for inspection.

**Claude review fallback.** [Owner consent](agent-settings.md#review-fallback) is off by default. The worker checks it again after the usage probe. It starts a fresh Sonnet call with only `Read,Glob,Grep`, passes the exact checked Git diff on stdin and requires a [structured verdict](https://code.claude.com/docs/en/headless) through `--json-schema`. A successful review can end with `end_turn` or `tool_use`. Both require a valid verdict in `structured_output`. Other sessions still require `end_turn`. Shiftkiln verifies the tree after review and before committing. An incomplete response, missing verdict or changed tree stops the task.

**Codex execution.** Shiftkiln uses `codex exec --ephemeral --json` with the OpenAI provider. Codex implementation uses the workspace-write sandbox. The reviewer uses read-only mode with a structured verdict. The adapter requests no shell network access, web search, plugins, nested agents or interactive approvals. Both CLIs contact their providers. Tool restrictions and an independent review cannot guarantee a safe or correct patch. Inspect code and tests before merging.

**Host checks run as you.** A command such as `cargo test` can execute new project code, read local files, use the network and change files outside the worktree. The environment allowlist and process deadlines do not isolate host checks. Checks should be deterministic foreground commands that do not start services, change tracked files, or require secrets. Use absolute paths for tools outside your worker’s PATH. Task submissions cannot change the registered check. Anyone with unrestricted shell access under your account can change local settings.

The worker rejects empty changes, some common credential filenames and private-key headers. This is a limited accident check. Use a trusted secret scanner for sensitive projects. Git hooks are disabled for the worker’s own Git operations. Put required verification in the registered command. The worker supports ordinary UTF-8 Git checkouts with an initial commit, no submodules and all needed objects available locally.

### When a tool stops a task

The task note distinguishes a denied Claude tool from a missing or invalid permission report. Codex stops on an MCP call in any role or a reported file change during read-only research or review. The note omits tool arguments, paths and event contents. A reported attempt does not establish whether files changed.

Inspect the worktree first. For a review interruption with unchanged files, retry without a note to repeat only the review. Any pending full check follows approval. If the instructions need correcting, a retry note requests fresh implementation and checks. Keep directions specific to each role. Claude has file tools only. Codex reviews with read-only shell commands.

## Optional model calls

[Agent settings](agent-settings.md) default to independent review, research off and a local foreman. Same-session review stays inside the original implementation invocation. Shiftkiln asks for a separate review observation and validates the result against local evidence. It never persists a CLI session for resumption.

The optional scan uses the implementation provider in a new read-only session with a five-minute deadline. It receives the goal, up to 3,200 characters of context, 1,200 characters of acceptance criteria and any owner clarification. Its 1,800-character note can stay in the private queue through repairs. The normal completion path removes it. Claude permits only Read, Glob and Grep. Codex uses its read-only sandbox. See the [Claude model aliases](https://code.claude.com/docs/en/model-config) for `haiku` and the [Codex model list](https://learn.chatgpt.com/docs/models) for `gpt-6-luna`. Availability depends on the CLI and plan. A scan never switches providers.

The foreman uses those lightweight models only on an explicit question. The admission check shares the provider's metering lock, checks pause and hours again after probing, and refuses a provider already working. Shiftkiln gives the CLI a fresh empty directory, the question and a redacted status projection. Claude gets an empty tool list. Codex runs read-only with shell, unified execution, image tools, computer use, apps, plugins and multi-agent execution disabled. The adapter rejects unexpected tool events. These CLI settings do not create a separate operating system account. A question has a 30-second model deadline. Questions stay out of task history and task statistics.

## What a session receives

Research, implementation and review receive only the [project spec revisions](memory.md) explicitly attached to this task. Their exact keys, IDs, titles and bodies persist in the queue. Source records and other revisions stay out of the prompt. Reading or updating memory makes no provider calls.

Each implementation or review sees the goal, any context and acceptance criteria, the registered command names and arguments, and the latest owner clarification with its question when available. Do not put secrets in command arguments. The worker gives each session a UTC start and deadline corresponding to the 30-minute process timeout. The clock starts after admission. Subscription percentages decide when to start work. They cannot tell a model how many tokens are left for this task.

An implementation can finish with `BLOCKED` on the first line followed by the question, or `BLOCKED: reason`. The same marker in Markdown bold is accepted. Only the final response of a successful, complete turn is interpreted. A review can return the structured verdict `blocked`. Both roles prefix a request for an owner decision with `QUESTION:` and a technical report with `TECHNICAL:`. For older, unmarked reports Shiftkiln checks the opening line for a direct request. Either path preserves changes and holds the current phase.

Claude is expected to return completed edits without running any commands. A `CHECKS:` report after `BLOCKED` means a specific test result is needed to continue incomplete work. The owner can explicitly queue those edits for verification. Older unmarked reports about missing command access can also offer this action. The message cannot trigger this action, approve a change or choose another provider. The normal snapshot, registered checks and independent review still apply.

Agent reports retain up to 16,384 characters locally with a visible notice if shortened. The worker sends at most 1,600 characters of a previous question and 2,400 characters of an implementation summary or review findings into the next session. The native Markdown reader renders raw HTML as text, blocks image loading and limits clickable links to HTTP and HTTPS.

**Local measurements.** Activity summarizes up to 256 recorded steps. For [Claude Code](https://code.claude.com/docs/en/agent-sdk/cost-tracking), Shiftkiln adds the uncached, cache-read and cache-creation input counts across the models in `modelUsage`. For [Codex](https://learn.chatgpt.com/docs/non-interactive-mode), it reads the input and output totals on `turn.completed` without adding cached or reasoning subtotals again. Missing or malformed counts leave that attempt unreported. Counts describe the work the CLI reported and can include cached tokens. They carry no estimate of billing, plan consumption or remaining quota. No extra model call is made to calculate them.

## Verification and local evidence

With independent review and two distinct commands the order is quick check, independent review, full check and commit. A rejected draft skips the full suite. A failing suite requires fresh checks and fresh approval after edits. With one command the independent order stays check, review and commit. In same-session mode self-review happens during implementation, followed by all distinct local checks and commit. A combined base always gets its separate integration check before implementation.

For a slow suite, build once and enumerate the expected tests. Try a previous failure or a newly added test early. Fill spare capacity with other cases. Confirm a parallel failure on an idle device before spending a repair. Include the early cases in the final evidence and account for every expected identity. Use exit 75 if a device, timeout or incomplete report prevents a verdict. Never accept a partial run or reuse old results across changed trees. The project script owns this scheduling.

A successful exit is required. Reserve exit code `75` for a temporary failure such as a busy test host. A timeout, signal or temporary failure holds the step with its edits intact. Inspect partial failures too. Retrying the same step rechecks the tree and preserves earlier successful steps. A note starts a new implementation. The worker never treats model output as a passing test.

The host provides `SHIFTKILN_IMPLEMENTATION_MS` when it measured implementation for this candidate. A runner can use that duration to keep first feedback short. The full command also receives `SHIFTKILN_QUICK_PASSED=1` if this exact tree passed the separate quick check. A standalone full or integration check must be self-contained. A split runner must cover every required test across the pair, including when the duration is absent.

Host checks get `SHIFTKILN_CHECK_DEADLINE_AT` (Unix seconds) and an empty `SHIFTKILN_PROOF_DIR`. A trusted runner can put up to 16 regular files there, at most 12 MiB each. Use lowercase PNG, JPG, JPEG, MP4, MOV, JSON or TXT extensions. A link, directory, oversized file or unsupported extension invalidates the attachment set. Keep sensitive output out of it. The app reveals the local folder only when requested. File contents never enter a model prompt through this feature. A screenshot can show alignment. Verify gestures and timing by trying the change.

The last 12 check records for each task retain the tree, attempt, elapsed time, exit status and an optional folder under `checks/<id>`. The local repeat detector compares a digest of the check command, phase, exit code and a nonempty diagnostic. It cannot establish a root cause or detect every change to the program behind a command. It never starts a retry.

## Check hints

Registration accepts one executable plus arguments per check. The worker detects missing absolute executables and checks its own PATH for bare program names before implementation. Repository-relative scripts can be created by the task itself. A missing tool, launch error, timeout or signal holds the step for inspection. A normal nonzero exit sends the failed check name, command and exit code to the implementer for a bounded repair.

To opt in, turn on **Failure hints** when connecting a repository, or use `shiftkiln init . --check './scripts/check' --share-check-hints`. Registration applies to future tasks. Register again without the option to disable it for future submissions. Existing tasks keep the commands and permission they were given.

With sharing on, Shiftkiln provides a fresh private file in `SHIFTKILN_HINT_FILE` to each check. A trusted script can write a small, deliberate diagnostic to it. For example, an executable `scripts/check` in a project that tests a plain text status marker might contain the following.

```sh
#!/bin/sh
if ! grep -qx ready status.txt
then
    if [ -n "$SHIFTKILN_HINT_FILE" ]
    then
        printf '%s\n' 'status.txt must contain the word ready on its own line.' > "$SHIFTKILN_HINT_FILE"
    fi
    exit 1
fi
```

Only a nonempty, valid UTF-8 message of at most 1,024 bytes, including newlines, can be used after a normal failure. Shiftkiln reads the original file descriptor, ignores invalid or oversized content, and drops the temporary file after the check. It does not extract hints from stdout or stderr. A hint can appear in local feedback, event history and JSON details. It goes to the implementer as untrusted data. The reviewer receives the implementation summary, which may refer to the fix.

**Treat the hint as shared text.** A check can run code changed by an agent. The channel limits size and rejects terminal controls, but cannot recognize private information. Use fixed, actionable messages, keep credentials and personal data out, and leave sharing off if you cannot trust the script and its dependencies.

## Owner review and launches

[Try](human-review.md) runs a trusted command on explicit request in a verified worktree. A registration can affect older results. Review commands and any scripts they call before launching. The program runs with your user permissions and inherits a restricted build environment. It can access files, open applications or use the network. Code in the checkout and ignored artifacts still require trust. The embedded iOS command installs on the chosen simulator and can replace its existing app.

Review suggestions are untrusted display text. Drafts and screenshot copies are private local data. Shiftkiln never attaches the screenshot, filename or launch log to a provider prompt. After confirmation it sends the correction text, steps and usual repository context under the selected provider settings. A program, agent or person with full access to your account can read local files. Keep planning agents limited to the [submission and inspection commands](agent-cli.md).

## Imported workflows

Treat [factory definitions](open-factory.md) as untrusted project content. Import is explicit. Each task captures the instructions for its selected implementation and review roles. Both sessions receive the shared project guidance. A model may still inspect other files in the checkout. The imported files cannot register commands, change provider consent or remove a check. A benchmark adds a suite, case and configuration name to the check environment. Validate them against an allowlist in trusted code.

An old commit can contain old build scripts and dependencies. Inspect it before queueing a replay. A successful preview establishes that the named commit exists locally. It cannot certify the safety of the code. Export includes all definition text, including test prompts. Review it for private material before sharing it.

## Local state

| Platform | Default directory |
| --- | --- |
| macOS | `~/Library/Application Support/Shiftkiln` |
| Linux | `~/.local/share/shiftkiln` |

Set an absolute `SHIFTKILN_HOME` or use `--home` for a dedicated queue outside all source repositories. Keep one queue per repository to avoid task branch name collisions. Use a local filesystem that supports file locks and atomic rename.

- `memory.sqlite3` contains project-scoped original sources, revision history, citations and a local full-text index. Treat the database, its journals and all exports as private plaintext. Keep them out of Git. Anyone with access to the same user files can read them.
- `queue.json` holds the queue, selected spec snapshots, project paths, instructions, criteria, review steps, decisions, drafts, clarifications, bounded summaries, opt-in hints, usage, the latest local failure excerpt and the last 256 events with available timing and token counts. It also stores active workflow files, task guidance and per-trial counters. State is private plaintext. Keep the directory out of Git and do not upload it with bug reports.
- `work/<id>` holds a linked worktree. `checks/<id>/` keeps the last 128 KiB of combined output for each check log. A retry of the same check may replace its log. Local check output is excluded from model prompts and JSON task summaries. Both providers can inspect repository files. Their own storage and telemetry follow CLI settings and provider policies.
- `reviews/` contains private screenshot copies. `try/<id>/` holds launch artifacts, including DerivedData for iOS. `checks/<id>/try.log` contains the most recent completed command’s local output, capped at 128 KiB. These files can outlive the worktree. Inspect them before cleanup.
- Version 0.10 writes queue format 9 and reads versions 1–8. Version 1 keeps Codex assignments. Versions 1 and 2 default to private checks. Version 3 retains failure hint choices. Version 4 keeps its Try commands and human decisions. Version 5 keeps its parallel setting. Earlier versions default to one task at a time. Reading leaves the file untouched. Version 6 retains its factory assignments, gates and replay data. Candidates already in verification keep their original order through commit or revision. Version 7 keeps its original check and approval receipts. Tasks from version 7 and earlier keep independent review. Version 8 preserves agent settings and verification receipts. All existing tasks start with no attached specs. A queue mutation or worker startup saves version 9. Memory operations alone leave the queue version untouched. A running older worker prevents migration. Quit both clients and back up the queue before upgrading. Clients older than 0.10 cannot read version 9.
- The optional `scripts/upgrade-macos` helper assumes the standard per-user installation and a locally built `target/Shiftkiln.app`. Close all clients first. It reserves the worker and queue locks, verifies the staged bundle, then saves the old app as `backups/upgrade-…/previous` and copies of `queue.json` and `memory.sqlite3` when present. That directory holds private data. It excludes linked worktrees, logs, screenshots and other queues. Keep a separate backup of anything else you need. To restore, quit both clients and restore the matching app and queue file together. Preserve any newer database before restoring a matching memory backup. Restoring an older queue loses later decisions and can reuse task IDs. Reconcile newer branches and worktrees before resuming.
- Parallel work shares the worker lease, provider meters and queue lock. Each task runs in its own linked worktree. One quick, full or integration check may run at a time. Only enable two tasks for projects that can safely share host resources. The two worktrees still share the same OS account and Git object database.
- Worker, usage and queue locks are separate. Edits use a synced temporary file and an atomic rename. Never hand-edit a running queue. Stop the worker before making a backup. Keep linked worktrees at their registered paths.
- After a crash, a new worker remeasures interrupted probes, recognizes an already-written approved commit only when tree and parent match, and holds uncertain work for inspection. An interrupted check is recorded as incomplete, so a retry without a note keeps the remaining repair allowance. Check for any remaining subprocesses before retrying. A note on retry requests fresh implementation and verification.
- Cancelled tasks retain their files. Inspect worktrees for ignored artifacts and local changes before removing them. Removing the app or CLI does not remove the queue.
