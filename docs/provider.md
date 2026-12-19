# Provider, usage and trust

Shiftkiln is a single-user desktop tool for local development. It starts the user’s own unmodified Codex CLI. It offers no hosted account service, credential sharing, subscription resale or remote transport. The MIT license covers Shiftkiln's source. Your account agreement and provider policies govern access to models.

## Supported setup

Install [Codex CLI](https://developers.openai.com/codex/cli/) separately, run `codex login` with a personal ChatGPT subscription, and confirm with `shiftkiln usage`. The integration was exercised with Codex CLI 0.177.3. The CLI controls sign-in, credential storage and refresh. Shiftkiln never opens an auth file or accepts credentials.

- Shiftkiln selects the file-backed Codex login for both metering and execution. It uses the worker's `HOME` and optional absolute `CODEX_HOME`. Keyring-only profiles, API-key logins, externally supplied tokens, free plans and organization accounts are outside this version's supported setup.
- The **worker's** environment matters. A Finder launch usually uses the default profile. For an explicit profile, quit the app first, run `CODEX_HOME=/absolute/path shiftkiln usage`, then launch `CODEX_HOME=/absolute/path shiftkiln run` in that terminal. Pause and stop the worker before switching accounts. A reading and a model invocation are separate processes.
- Finder does not read your shell profile. Shiftkiln also looks in `~/.local/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. If your tools rely on a version manager, start the worker from a terminal with the correct PATH.
- The CLI must support the account methods, settings, sandbox controls, structured output and events used by [the adapter](../src/codex.rs). Unsupported responses block new work or hold the affected task.

## How metering works

1. Before implementation and again before independent review, the worker starts `codex app-server --listen stdio://` in a temporary directory. It requests `account/read` and `account/rateLimits/read`, then closes the process. There is no listening network port.
2. The adapter validates the login and the standard Codex bucket. It takes the returned primary and secondary windows, including a single weekly window if that is all the provider reports. It keeps only a window label, percentage used, reset time and observation time. A provider refusal takes precedence over a low reading.
3. When a window reaches the selected percentage, Shiftkiln waits until all currently exceeded windows with known resets can reopen. It also observes the local schedule. **The reset permits a new measurement.** Only a fresh reading below the threshold permits a model call. Usage changes during the probe, pause requests and shutdown requests are checked before dispatch.
4. If a just-expired reading persists, the worker backs off for 15, 60 and 180 seconds. A further stale reading requires attention. A missing login, unavailable report, conflicting meters or exceeded limit with no reset time also requires attention. Fix the cause, choose **Check usage** and **Resume**, or run `shiftkiln usage` and `shiftkiln resume`.
5. A recognized provider limit during a turn triggers another reading. A confirmed wait preserves the worktree and current phase. Two consecutive mid-turn limit interruptions hold the task for inspection. Other provider failures do not trigger blind retries.

The threshold applies **before a model turn**. Shiftkiln cannot predict token cost, interrupt at exactly 85%, account for concurrent clients instantly, or guarantee zero credit use. It never purchases credits or changes billing settings. Check your own [Codex plan and credit settings](https://help.openai.com/en/articles/11369540-using-codex-with-your-chatgpt-plan) and [shared usage limits](https://help.openai.com/en/articles/20001625-understanding-chatgpt-and-codex-shared-usage-limits). Local checks and a previously approved commit can finish without spending another model call.

## Provider policy decisions

OpenAI documents [local and open-source app-server authentication](https://learn.chatgpt.com/docs/app-server#auth-endpoints) and [non-interactive Codex execution](https://learn.chatgpt.com/docs/non-interactive-mode). This project uses the existing local login. OpenAI recommends its newer sign-in route for integrations and excludes commercial or hosted services from this app-server authentication path. Do not repurpose this adapter for those services. Public CI runs exclusively against local test fixtures.

This version has one built-in subscription provider. Anthropic distinguishes an end user running the unmodified CLI from a third party offering subscription access in a product. Its [authentication terms](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use) and [Agent SDK guidance](https://code.claude.com/docs/en/agent-sdk/quickstart) led us to leave Claude subscription support out. Adding any provider requires a documented permitted integration and a supported way to measure and respect limits. Review current terms before deployment.

## Trust model

**Use repositories, tasks and local executables you trust.** Separate Git worktrees keep edits away from the original checkout but share Git objects and references. Worktrees provide no OS-level security boundary. Use a separate OS account or isolated machine for work requiring stronger separation.

The model process receives a restricted environment, uses the OpenAI provider and runs `codex exec --ephemeral --json`. The implementation uses the CLI's workspace-write sandbox. The reviewer uses read-only mode with a structured verdict. The adapter requests no shell network access, web search, plugins, nested agents or interactive approvals. Codex itself still contacts OpenAI. A CLI sandbox and an independent review cannot guarantee a safe or correct patch. Inspect code and tests before merging.

**Host checks run as you.** A command such as `cargo test` can execute new project code, read local files, use the network and change files outside the worktree. The environment allowlist and process deadlines do not isolate host checks. Checks should be deterministic foreground commands that do not start services, change tracked files, or require secrets. Use absolute paths for tools outside your worker’s PATH. Task submissions cannot change the registered check. Anyone with unrestricted shell access under your account can change local settings.

The worker rejects empty changes, some common credential filenames and private-key headers. This is a limited accident check. Use a trusted secret scanner for sensitive projects. Git hooks are disabled for the worker’s own Git operations. Put required verification in the registered command. The worker supports ordinary UTF-8 Git checkouts with an initial commit, no submodules and all needed objects available locally.

## Local state

| Platform | Default directory |
| --- | --- |
| macOS | `~/Library/Application Support/Shiftkiln` |
| Linux | `~/.local/share/shiftkiln` |

Set an absolute `SHIFTKILN_HOME` or use `--home` for a dedicated queue outside all source repositories. Keep one queue per repository to avoid task branch name collisions. Use a local filesystem that supports file locks and atomic rename.

- `queue.json` holds the queue, project paths, instructions, bounded summaries, usage, last local failure excerpt and the last 256 events. State is private plaintext. Keep the directory out of Git and do not upload it with bug reports.
- `work/<id>` holds a linked worktree. `checks/<id>/` keeps the last 128 KiB of combined output for each check log. A retry of the same check may replace its log. Local check output is excluded from model prompts and JSON task summaries. Codex can still inspect repository files. Its own storage and telemetry follow its settings and provider policies.
- Worker and queue locks are separate. Edits use a synced temporary file and an atomic rename. Never hand-edit a running queue. Stop the worker before making a backup. Keep linked worktrees at their registered paths.
- After a crash, a new worker remeasures interrupted probes, recognizes an already-written approved commit only when tree and parent match, and holds uncertain work for inspection. Check for any remaining subprocesses before retrying. A note on retry requests fresh implementation and verification.
- Cancelled tasks retain their files. Inspect worktrees for ignored artifacts and local changes before removing them. Removing the app or CLI does not remove the queue.
