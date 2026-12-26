# Shiftkiln

A local coding task queue with a native [GPUI](https://github.com/zed-industries/gpui) app for macOS and a small Rust CLI for macOS and Linux. Choose Claude Code or Codex to implement tasks. Set work hours and a separate usage limit for each provider. Submit work yourself or let an agent queue it through the CLI.

<!-- Queue screenshot from the synthetic fixture in examples/verify_ui.rs -->

![Shiftkiln showing a paused queue, work hours, Claude and Codex usage, and a question ready to answer above three fictional tasks.](docs/queue.png)

<!-- Task flow, safety invariants and default policy from src/worker.rs, src/model.rs and src/worktree.rs -->

Each task starts in a separate Git worktree. Your chosen CLI implements the change and handles any revision. By default, with a distinct quick check, Shiftkiln runs it first, asks Codex to review the staged diff in a fresh read-only session, then runs the expensive suite only on approval. With one check, that check runs before review. Every path requires the full check and a review receipt for the same Git tree before commit. [Try the finished change](docs/human-review.md), check it against a guide and send a correction from that commit. You decide what to merge or push.

Keep project workflows and regression cases in Git with the [Open Factory profile](docs/open-factory.md). Choose specialized instructions per task, hold dependent work for human approval and replay a change from its original commit. Planning, preview and reporting run locally.

**Before you start**

Use only trusted local repositories and tasks. **Checks and Try commands run with your user permissions** and may execute code changed by a model. Codex can send task and project context to OpenAI. Choosing Claude also shares context with Anthropic. Read the [trust and usage guide](docs/provider.md) before connecting private work.

## Install

<!-- Build requirements from Cargo.toml, scripts/package-macos, scripts/install-macos, src/codex.rs and src/claude.rs -->

You need Git 2.36 or newer, [Rust](https://rustup.rs/) 1.100 or newer, and the official [Codex CLI](https://developers.openai.com/codex/cli/) with a personal ChatGPT subscription. The Mac app also needs Xcode with its command line tools and Metal. Sign in directly with `codex login`. Shiftkiln uses the CLI's file-backed login. Codex is the primary independent reviewer and the default implementer on fresh installs.

To use Claude for implementation or fallback reviews, also install the official [Claude Code CLI](https://code.claude.com/docs/en/setup) and sign in with `claude auth login` using your own supported subscription. Each provider manages its own login. Shiftkiln ships neither CLI and has no credential importer or API-key fallback. Review the [integration conditions and tested versions](docs/provider.md) before use.

```sh
git clone https://github.com/Skanderx/shiftkiln.git
cd shiftkiln
```

**Mac app and CLI**

```sh
scripts/install-macos
```

Open **Shiftkiln** from your home Applications folder. The installer creates `~/Applications/Shiftkiln.app` and links `~/.local/bin/shiftkiln` to the bundled CLI. Put `~/.local/bin` on your PATH if needed. The app is locally signed and built from source. To upgrade the per-user installation, quit the app and all workers, run `scripts/package-macos`, then run `scripts/upgrade-macos`. If you already built the package, only the second command is needed. It verifies the bundled signature, refuses a busy queue, backs up the previous app, queue file and any project memory, and keeps the CLI link. It leaves the worker stopped. Use the same `SHIFTKILN_HOME` as your worker. Shiftkiln 0.10 reads queue versions 1 through 9. Starting a worker or changing an older queue saves it as v9. Upgrade both clients together. Existing tasks retain their agent settings, check receipts and check order. Earlier releases cannot read v9. [Back up before upgrading](docs/provider.md#local-state) if you might need to downgrade.

**CLI only**

```sh
cargo install --locked --path . --bin shiftkiln
```

The CLI builds without the desktop dependencies. Both front ends share a queue. Install only one CLI on your PATH.

## First task

<!-- Defaults and actions from src/model.rs, src/main.rs and src/desktop/mod.rs -->

The queue starts **paused**. In **Settings**, select **Claude Code** or **Codex** for new tasks, choose your usage limits and work hours, then save. On **Queue**, select a provider to see its usage windows, reset times and last reading. Choose **Connect repository** and enter the command that verifies it. Shiftkiln opens **New task** for that project. Choose **Add to queue**, then **Resume** when ready. Keep the app open or use `shiftkiln run` in a terminal. Only one worker can own a queue.

These terminal commands use Claude for implementation and Codex for review in a Rust repository. For Codex alone, skip the three lines that mention Claude.

```sh
cd /path/to/your/project
shiftkiln usage --provider codex
shiftkiln usage --provider claude
shiftkiln limit 80 --provider claude
shiftkiln implementer claude
shiftkiln init . --check 'cargo test --locked' --quick 'cargo fmt --check'
shiftkiln add 'Handle empty search results' --key search-empty-v1 \
  --prompt 'People currently see a flash of stale results.' \
  --accept 'Show a stable empty state and add a regression test.'
shiftkiln limit 85 --provider codex
shiftkiln schedule 22:00-07:00
shiftkiln resume
shiftkiln run
```

Use `shiftkiln schedule off` to allow work at any hour. Hours follow the machine’s local clock and can run overnight. **Resume** permits work. A running app or foreground worker and an awake machine are required for automatic starts and restarts. Closing the app stops its own worker after the current step. It installs no background service.

## Remember project decisions

Open **Project Memory** with **⌘3** or choose **Settings → Repositories → Memory**. Save the original wording of a decision, link a short spec to its sources and revise it when the decision changes. In **New task**, attach the exact specs you want the agents to receive. Each task keeps those versions across retries.

```sh
shiftkiln spec list --repo "$PWD"
shiftkiln memory search 'delivery window' --repo "$PWD"
```

[Find original evidence, update a spec and control what goes to an agent](docs/memory.md). Search and editing run locally.

## Give a project its own workflow

With the project connected, run `shiftkiln factory init --repository owner/project` at its root. Review the files in `.shiftkiln` and run `shiftkiln factory validate`. In **Settings → Review factory**, expand each route and choose **Use this factory**. New tasks can then select a workflow. Edit and reimport the definition whenever you want to change future work.

[Set up workflows, approval gates and historical replays](docs/open-factory.md). The local Open Factory v0.2.0 profile leaves your providers, checks and usage limits under your control.

## Try a change

Open **Queue → Finished** and select a completed task. Choose **Set up Try** once to enter a trusted project command. Examples include `open index.html` and `try-ios Paperfold "iPhone 17"`. Click **Try** to launch the verified task checkout. The queue can stay paused.

![A finished task with separate automated checks, an iPhone Simulator launch command and two human review steps.](docs/interface/try.png)

Check each step and choose **Accept**, or select **Needs a fix** to describe a problem. **Preview fix** saves a local draft. A screenshot stays on your Mac. Only **Queue fix** creates a new task based on this commit. **Save guide** makes a scenario reusable on later changes. [Review walkthrough and CLI examples](docs/human-review.md).

## Choose how agents work

In **Settings**, each choice shows a pro and a con. **Compare all** shows the alternatives, including repository checks and failure hints, while keeping your draft intact. **Show selected** returns to the shorter view.

Choose **Settings → Review** for new tasks. **Independent** starts a separate read-only review with Codex by default. **Same session** asks Claude or Codex to inspect and fix its own edits in the implementation call. **By risk** uses self-review for small documentation edits and keeps independent review for other changes. Local checks still run. Imported workflows keep independent review unless you opt in separately. Gated work always retains a second reviewer.

Under **Settings → Review → If Codex reaches its usage limit**, choose **Use Claude** and save. This allows Anthropic to receive the task, changes and project context for pending and new independent reviews when Codex has a confirmed usage wait. Claude must have capacity. Choose **Wait for Codex** to turn it off. See [review fallback](docs/agent-settings.md#review-fallback) for exceptions.

Use **Research first** on a task that needs a map of the codebase. It adds a short read-only call using Haiku or GPT-6 Luna. Open **Foreman** in the queue for an instant local brief. Choose a provider in Settings to ask a question while the other provider works. Each question uses a call. [Agent settings, tradeoffs and examples](docs/agent-settings.md)

## Run at your pace

<!-- Admission, waits, recovery and checks implemented by src/worker.rs, src/check.rs, src/model.rs, src/codex.rs and src/claude.rs -->

- **Pause** finishes the current step and persists across restarts. No new model call starts if you pause during a usage check.
- **Work hours** shows the next 24 hours in local time. The filled band marks when new steps may start. Short white ticks show provider resets and a tall amber mark shows the next check, opening or session deadline. Select the timeline to edit hours.
- **Usage** is the percentage *used* in each provider window. Both limits default to 85%. At or above a limit, the worker waits for the affected windows to reset, then rechecks within your work hours. Each model call needs a fresh reading.
- **Each task keeps its implementer.** Changing the default affects only future submissions. If Codex is at its limit, an independent review waits unless you enable Claude review fallback. Independent Claude work can continue. A provider failure never sends a task to an alternate implementer.
- **A running call can cross the threshold.** This setting cannot enforce a hard spending cap. Other sessions share capacity and your provider's credit settings still apply. Missing or inconsistent readings stop new calls. See [provider behavior](docs/provider.md).
- **Checks** accept one executable with arguments per field. Use a trusted script for several commands. The optional quick check gets five minutes. The full check, implementation and independent review have separate 30-minute deadlines. Shiftkiln shows the real session deadline to the model and in the queue. When you register identical quick and full commands, only the full check runs.
- **Held** means the task needs attention. One automatic revision is allowed after a failed check or review. Further failures, unexpected changes and interrupted work stop that task. Other independent tasks can proceed. Open the task to see the reason, local logs, worktree and retry controls.

## Keep verification light

The progress bar has four stages, **Prepare → Implement → Verify → Commit**. During Verify, open the task to see the exact step, its evidence and the action a retry will repeat. A combined base gets checked during Prepare. Optional research runs in that stage too.

Register a quick check when a cheap command catches mistakes early. A parser, a focused unit test or a whitespace check might take seconds. If the only useful check is already fast, leave the quick field empty. Reserve simulator runs, release builds and broad suites for the full check. Claude has file tools only. Codex implementers can run targeted probes and are asked to leave registered checks to the host. A summary from an agent cannot substitute for a check.

Use **Activity** or `shiftkiln stats` to compare time spent with how often each step requested changes. “Review 2/5” means two of five completed reviews requested changes. Incomplete attempts appear separately. In a narrow window, choose **Show timing and usage** for the full breakdown. A request can also mean a test needs fixing. To check whether a step caught a product bug, reproduce the reported behavior on the earlier and corrected trees. **Queue → Needs you** puts decisions with the most downstream work first. Open a result to try it, inspect local evidence or save a private regression draft. Choose **Later** to set aside an optional review.

```sh
shiftkiln plan --explain
shiftkiln inbox
shiftkiln proof 7
shiftkiln audit
```

A check that cannot finish because of a temporary host problem can exit with **75**. That holds the same step without requesting a code repair. After resolving the problem, retry without a note. [Check evidence and recovery](docs/provider.md#verification-and-local-evidence) covers the script contract.

## When a task stops

<!-- Task criteria and reporting from src/harness.rs, src/provider.rs, src/worker.rs, src/store.rs, src/desktop/panels.rs and src/desktop/ledger.rs -->

Give the agent a goal and, optionally, a reason and **acceptance criteria**. The implementer, any repair session and the reviewer all see the same criteria.

Open the task in **Queue → Needs you** to see why it stopped. Shiftkiln keeps the edits on the task branch and shows the next action above the agent's report.

- **Needs input** means the agent has a question. Choose **Answer**, enter the decision and select **Send and restart**. The CLI equivalent is `shiftkiln retry 1 --note 'Target macOS 15 and newer'`. Your answer goes to implementation and review.
- **Design questions** can show an interactive HTML comparison above the answer field. Select **Expand** to see more of it or **Hide** to focus on your reply. Choosing a view inside the preview only changes the model on screen. Send your answer in Shiftkiln. You can revisit the comparison under **Previous question**.
- **Awaiting checks** means Claude needs Shiftkiln to run a project check. Claude has file tools only. Choose **Check existing edits** to queue the changes for the project's checks and independent review. This skips another implementation call. Pause, work hours and usage limits still apply.
- **Technical problems** need no written answer. Resolve the reported problem and use the retry button for that step, such as **Retry full check** or **Retry review**. A blocked reviewer can reuse the checked tree. An optional note starts a fresh implementation and verification.

Reports support headings, lists, tables and code. Select text or use **Copy** for the original Markdown. Code blocks have a separate **Copy** button.

Failure output stays local. A failed check gives the implementer its command and exit code. Trusted check scripts can also send an [optional short hint](docs/provider.md#check-hints). Sharing starts off.

To investigate a wait, run `shiftkiln audit`. The [read-only audit](docs/agent-cli.md#review-an-unexplained-stop-with-codex) lists ordinary waits, missing workers and conflicting claims. It reads one snapshot, omits task text and never calls a provider.

## Control the queue

<!-- All user-facing subcommands from src/main.rs::Action -->

| Command | Purpose |
| --- | --- |
| `shiftkiln status` | See the current step, reason for waiting, work hours and last usage reading. |
| `shiftkiln --json audit` | Inspect waits and inconsistent task records without changing the queue. |
| `shiftkiln stats` · `shiftkiln stats 1` | See recent outcomes, elapsed time and reported tokens for the queue or one task. |
| `shiftkiln list` · `shiftkiln show 1` | Find a task, inspect the branch, checks, review and recent events. |
| `shiftkiln try 1` | Verify and run the finished worktree with the configured Try command. |
| `shiftkiln review 1` | Inspect a human review, record steps and preview a correction. |
| `shiftkiln pause` · `shiftkiln resume` | Save or lift a manual pause. |
| `shiftkiln schedule 09:00-17:00` · `shiftkiln schedule off` | Set one daily interval or permit all hours. |
| `shiftkiln implementer claude` · `shiftkiln implementer codex` | Choose the implementer for future tasks. |
| `shiftkiln agents` | Show the review, research, project and foreman settings. |
| `shiftkiln agents --review same-session` | Ask the implementer to review in the same call. |
| `shiftkiln foreman` · `shiftkiln foreman 12` | Read live status with no model call. |
| `shiftkiln agents --claude-review-fallback on` | Allow Claude to review when Codex reaches its limit. Use `off` to revoke this permission. |
| `shiftkiln limit 80 --provider claude` | Set the threshold for one provider, from 1 to 100% used. Omit `--provider` for Codex. |
| `shiftkiln usage --provider claude` · `shiftkiln usage --provider codex` | Check a subscription through its CLI. Plain `shiftkiln usage` checks Codex. |
| `shiftkiln retry-usage --provider codex` · `shiftkiln retry-usage --provider claude` | After fixing the worker’s login, let it recheck just that provider. Keeps any pause, reset wait and other provider error. |
| `shiftkiln init . --check 'npm test'` | Register or update a repository for future tasks. |
| `shiftkiln add 'Improve errors' --after 1` | Start from task 1’s approved commit once available. |
| `shiftkiln retry 1 --note 'Preserve the empty state'` | Ask for a new implementation. Omit the note to retry a technical stop. Questions require an answer. |
| `shiftkiln retry 1 --checks` | Queue existing edits on a task marked **Awaiting checks**. |
| `shiftkiln cancel 1` | Cancel queued or held work. Files remain on disk. |
| `shiftkiln plan` | See which branches are ready and which changes require an earlier commit. |
| `shiftkiln factory show` | Inspect the active definition, routes and suites. |
| `shiftkiln bench plan layout --variant focused` | Check the saved commits and preview a historical replay. |
| `shiftkiln bench report --score` | See recorded checks, repairs and owner decisions. |
| `shiftkiln parallel on` · `shiftkiln parallel off` | Allow up to two independent tasks or return to one at a time. |
| `shiftkiln run --until UNIX_SECONDS` | Persist a pause at the deadline, finish current steps and exit. |
| `shiftkiln run` · `shiftkiln run --once` | Watch continuously or run one task up to its first wait. |

An agent can use `--json`, a stable `--key` and a prompt on stdin. See the [agent CLI contract](docs/agent-cli.md) for a complete example. There is no HTTP or MCP server to run.

<!-- Keyboard bindings from src/desktop/mod.rs::init and src/desktop/panels.rs::list_keys -->

In the Mac app, **↑** and **↓** move between rows in Queue or Activity. Press **Return** to inspect a task and **Esc** to step back. Wide windows keep the list beside the task. Leaving an edited form or reply asks before discarding changes. If the CLI changes the default implementer during a draft, Shiftkiln asks you to confirm the new recipient before you can submit.

| Shortcut | Action |
| --- | --- |
| **⌘1** · **⌘2** · **⌘,** | Open Queue, Activity or Settings |
| **⌘N** | Start a task |
| **Tab** · **Shift-Tab** | Move between controls |
| **⌘↩** | Save, submit a typed reply or preview a private correction |
| **⇧⌘P** | Pause or resume the queue |
| **⌘R** | Refresh usage |

## Where time and tokens went

<!-- Recent history, metrics and retention from src/activity.rs, src/worker.rs and src/desktop/ledger.rs -->

Open **Activity** or run `shiftkiln stats`. Both summarize up to 256 recent steps. Activity groups consecutive steps by task and shows how much recorded time went to each provider, checks and other work. See which tasks needed repairs or a decision, how long checks took, and how many sessions reported token counts. Older steps may have timing only. Token totals can be partial. Use `shiftkiln usage` for subscription limits.

![Activity with fictional data showing a repair, an input request, check time and token counts for Claude and Codex.](docs/activity.png)

## Inspect a result

<!-- Branch names and paths from src/model.rs::Task, src/store.rs and src/worktree.rs -->

Run `shiftkiln show 1` to find the exact base, worktree and approved commit. From the original repository, inspect the task’s own changes with `git show shiftkiln/task-1`. Independent tasks start from the committed HEAD at submission. Uncommitted edits stay in your checkout. Use `--after` for changes that must build on each other.

Shiftkiln keeps worktrees, branches and local check logs for inspection. After you have integrated a result and checked for files you want to keep, you can use `git worktree remove <worktree-path>` and `git branch -d shiftkiln/task-1`. Keep queued and held worktrees in place. The [storage guide](docs/provider.md#local-state) explains retention and recovery.

## Work on two branches

Choose **Settings → Independent tasks → Up to two** to let a second task run while the first branch runs its checks. If one prepared task needs a busy provider, the worker looks for the oldest compatible prepared task, such as a branch ready for checks. You can also overlap a Claude implementation with a Codex review. Shiftkiln uses one worker, one call per provider and one check at a time. Each new session still needs a fresh usage reading. The default is **One at a time**.

Run `shiftkiln plan` to see the starting commits. Queue independent work without a dependency. If two changes both require task 7, give both `--after 7`. Each gets a separate branch from the same approved commit. Neither inherits the other's changes. When a follow-up needs both results, name both IDs with `--after 8 --after 9`. Combine their commits on your own branch. Use `shiftkiln integrate 10 "$(git rev-parse HEAD)"` for follow-up 10. Shiftkiln verifies ancestry and checks the combined tree before implementation. See the [planning examples](docs/agent-cli.md#plan-independent-work-first).

## Develop

<!-- Development commands and CI targets from scripts/check, examples/verify_ui.rs and .github/workflows/check.yml -->

```sh
rustup component add rustfmt clippy
scripts/check
# On macOS with Metal
cargo run --locked --features desktop --bin shiftkiln-app
cargo run --locked --features ui-tests --example verify-ui -- target/screens
# Only project memory, revision history and explicit attachments
cargo run --locked --features ui-tests --example verify-ui -- target/screens --memory-only

# Only the workflow and benchmark exercise
cargo run --locked --features ui-tests --example verify-ui -- target/screens --factory-only

# Only Settings comparisons, draft guidance and usage limits
cargo run --locked --features ui-tests --example verify-ui -- target/screens --settings-only

# Only agent settings, draft recipients and the live brief
cargo run --locked --features ui-tests --example verify-ui -- target/screens --agents-only

# Only the launch, feedback and human review workflow
cargo run --locked --features ui-tests --example verify-ui -- target/screens --review-only
# Include minimum-size windows, long lists and additional worker states
cargo run --locked --features ui-tests --example verify-ui -- target/screens --sweep
# Exercise the embedded WebKit view in a logged-in macOS session.
scripts/verify-preview-macos
```

Tests require Python 3 and Git. They use temporary repositories and offline substitutes for both CLIs. CI needs no provider accounts or model calls. The optional native check exercises mouse and keyboard input and renders fictional tasks offscreen. Add `--sweep` to check compact and split layouts, recovery actions, deadline and reset displays, and a return to the end of a long list.

Read the [implementation plan](docs/plan.md) and [interface review](docs/interface-review.md). Contributions are welcome under the [MIT license](LICENSE).
