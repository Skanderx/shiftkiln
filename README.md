# Shiftkiln

A local coding task queue with a native [GPUI](https://github.com/zed-industries/gpui) app for macOS and a small Rust CLI for macOS and Linux. Set work hours and a Codex usage threshold. Queue tasks yourself or let an agent submit them. Review the resulting Git branches when you’re ready.

![Shiftkiln showing a paused queue, the next three tasks, a held task and two usage windows. The example uses fictional data.](docs/queue.png)

<!-- Task flow, safety invariants and default policy from src/worker.rs, src/model.rs and src/worktree.rs -->

Each task starts in a separate Git worktree. Codex implements the change, your checks run, and a fresh read-only Codex session reviews the staged diff. Shiftkiln commits only the tree that passed those steps. You decide what to merge or push.

**Before you start**

Use only trusted local repositories and tasks. **Checks run with your user permissions** and may execute code changed by a model. Codex sends prompts and project context to OpenAI. Read the [trust and usage guide](docs/provider.md) before connecting private work.

## Install

<!-- Build requirements from Cargo.toml, scripts/package-macos, scripts/install-macos and src/codex.rs -->

You need Git 2.36 or newer, [Rust](https://rustup.rs/) 1.100 or newer, and the official [Codex CLI](https://developers.openai.com/codex/cli/) with a personal ChatGPT subscription. The Mac app also needs Xcode with its command line tools and Metal. Install the CLI separately and sign in with `codex login`. Shiftkiln uses the CLI's file-backed login. It has no sign-in form, credential importer or API-key fallback.

```sh
git clone https://github.com/Skanderx/shiftkiln.git
cd shiftkiln
```

**Mac app and CLI**

```sh
scripts/install-macos
```

Open **Shiftkiln** from your home Applications folder. The installer creates `~/Applications/Shiftkiln.app` and links `~/.local/bin/shiftkiln` to the bundled CLI. Put `~/.local/bin` on your PATH if needed. The app is locally signed and built from source. For an upgrade, quit the app, run `scripts/package-macos` and replace the old app with `target/Shiftkiln.app`. The existing CLI link and queue continue to work.

**CLI only**

```sh
cargo install --locked --path . --bin shiftkiln
```

The CLI builds without the desktop dependencies. Both front ends share a queue. Install only one CLI on your PATH.

## First task

<!-- Defaults and actions from src/model.rs, src/main.rs and src/desktop/mod.rs -->

The queue starts **paused**. In the app, click **Check usage**, connect a repository, enter the command that verifies it, then choose **New task**. Set work hours in **Settings** and click **Resume** when ready. Keep the app open or use `shiftkiln run` in a terminal. Only one worker can own a queue.

For a Rust repository, the same workflow in a terminal looks like this.

```sh
cd /path/to/your/project
shiftkiln usage
shiftkiln init . --check 'cargo test --locked' --quick 'cargo fmt --check'
shiftkiln add 'Handle empty search results and add a regression test' --key search-empty-v1
shiftkiln limit 85
shiftkiln schedule 22:00-07:00
shiftkiln resume
shiftkiln run
```

Use `shiftkiln schedule off` to allow work at any hour. Hours follow the machine’s local clock and can run overnight. **Resume** permits work. A running app or foreground worker and an awake machine are required for automatic starts and restarts. Closing the app stops its own worker after the current step. It installs no background service.

## Run at your pace

<!-- Admission, waits, recovery and checks implemented by src/worker.rs, src/check.rs, src/model.rs and src/codex.rs -->

- **Pause** finishes the current step and persists across restarts. No new model call starts if you pause during a usage check.
- **Usage** is the percentage *used* in each standard Codex window. At the default 85%, the worker waits if any measured window is at or above 85%. It checks again after the relevant reset and within your work hours. A fresh reading must permit the next model call.
- **A running call can cross the threshold.** This setting cannot enforce a hard spending cap. Other sessions share capacity and your provider's credit settings still apply. Missing or inconsistent readings stop new calls. See [provider behavior](docs/provider.md).
- **Checks** accept one executable with arguments per field. Use a trusted script for several commands. The optional quick check gets five minutes. The full check and each model turn get 30 minutes each.
- **Held** means the task needs attention. One automatic revision is allowed after a failed check or review. Further failures, unexpected changes and interrupted work stop that task. Other independent tasks can proceed. Open the task to see the reason, local logs, worktree and retry controls.

## Control the queue

<!-- All user-facing subcommands from src/main.rs::Action -->

| Command | Purpose |
| --- | --- |
| `shiftkiln status` | See the current step, reason for waiting, work hours and last usage reading. |
| `shiftkiln list` · `shiftkiln show 1` | Find a task, inspect the branch, checks, review and recent events. |
| `shiftkiln pause` · `shiftkiln resume` | Save or lift a manual pause. |
| `shiftkiln schedule 09:00-17:00` · `shiftkiln schedule off` | Set one daily interval or permit all hours. |
| `shiftkiln limit 80` · `shiftkiln usage` | Change the threshold or request current measurements. |
| `shiftkiln init . --check 'npm test'` | Register or update a repository for future tasks. |
| `shiftkiln add 'Improve errors' --after 1` | Start from task 1’s approved commit once available. |
| `shiftkiln retry 1 --note 'Preserve the empty state'` | Ask for a new implementation. Omit the note to retry the held step. |
| `shiftkiln cancel 1` | Cancel queued or held work. Files remain on disk. |
| `shiftkiln run` · `shiftkiln run --once` | Watch continuously or run one task up to its first wait. |

An agent can use `--json`, a stable `--key` and a prompt on stdin. See the [agent CLI contract](docs/agent-cli.md) for a complete example. There is no HTTP or MCP server to run.

<!-- Keyboard bindings from src/desktop/mod.rs::init -->

On macOS use **⌘N** for a task, **⌘↩** to save, **⌘,** for settings, **⌘R** to check usage, **⌘1** for the queue, **⌘2** for activity and **Esc** to go back.

## Inspect a result

<!-- Branch names and paths from src/model.rs::Task, src/store.rs and src/worktree.rs -->

Run `shiftkiln show 1` to find the exact base, worktree and approved commit. From the original repository, inspect the task’s own changes with `git show shiftkiln/task-1`. Independent tasks start from the committed HEAD at submission. Uncommitted edits stay in your checkout. Use `--after` for changes that must build on each other.

Shiftkiln keeps worktrees, branches and local check logs for inspection. After you have integrated a result and checked for files you want to keep, you can use `git worktree remove <worktree-path>` and `git branch -d shiftkiln/task-1`. Keep queued and held worktrees in place. The [storage guide](docs/provider.md#local-state) explains retention and recovery.

## Develop

<!-- Development commands and CI targets from scripts/check, examples/verify_ui.rs and .github/workflows/check.yml -->

```sh
rustup component add rustfmt clippy
scripts/check
# On macOS with Metal
cargo run --locked --features desktop --bin shiftkiln-app
cargo run --locked --features ui-tests --example verify-ui -- target/screens
```

Tests require Python 3 and Git. They use temporary repositories and a fake provider. CI needs no Codex account or live model calls. The optional native check exercises mouse and keyboard input and renders fictional tasks offscreen.

Read the [implementation plan and design decisions](docs/plan.md). Contributions are welcome under the [MIT license](LICENSE).
