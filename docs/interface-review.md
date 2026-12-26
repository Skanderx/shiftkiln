# Reviewing a shift

A developer connects a trusted checkout, queues work, checks when the worker can proceed, answers a question and returns to the same list. The worker already keeps assignments stable, separates reviews and waits for fresh measurements. The old layout made the developer assemble that story from a sidebar, a status card and a separate Held tab.

This review covers first launch, Queue, Activity, Settings, Connect repository, New task and task detail in the English macOS app. It includes waiting, failure, confirmation and close states. The project uses GPUI, gpui-base, one light theme and a minimum window of 396 × 454 points. The [contributor instructions](../AGENTS.md), [plan](plan.md), [CLI contract](agent-cli.md) and [native exercise](../README.md#develop) define the conventions. All data here is synthetic. Frequency of use and time savings beyond counted interactions are assumptions.

## Independent branches

[Settings](interface/settings.png) lets the owner choose one task or up to two. [New task](interface/add.png) explains the independent branch default. The [queue with two active tasks](interface/parallel.png) names both steps and keeps Pause available. The native exercise switches the setting, saves it alongside a concurrent limit edit and renders both running and pausing states with synthetic data.

## What to borrow

| Source | Observed decision | Effort saved and adaptation | Limit |
| --- | --- | --- | --- |
| [Shiftkiln controls](../src/desktop/controls.rs) | Named buttons, focus styling, Tab through multiline fields | Reuse one keyboard and pointer path in forms and lists | A button alone cannot restore the originating list |
| [Worker overview](../src/model.rs) | Selects eligible work and computes the next check including work hours | Display the same answer on the queue without recalculating policy | Capacity is rechecked after reset. A start still depends on that reading. |
| [Linear views](https://linear.app/docs/custom-views#view-sidebars) | List and contextual details share a window | Keep a selected task next to its source list | Compact windows need a return path |
| [GitHub Actions logs](https://docs.github.com/en/actions/how-tos/monitor-workflows/use-workflow-run-logs) | Failure, elapsed time and an expanded step appear together | Put the reason and retry directly together | Local check output stays on disk |
| [Mac Screen Time](https://support.apple.com/guide/mac-help/set-schedules-time-allowances-screen-mchl630bc02f/mac) | Clock ranges sit under the named periods next to their controls | Keep exact hours with the visual schedule | Shiftkiln has one daily interval, including overnight |

The external examples were inspected through public product guides and their screenshots. Their live interactions were not tested.

## Findings at 1205ce9

| Severity | Domain | Location | Before | After | Why and effort |
| --- | --- | --- | --- | --- | --- |
| HIGH | Accessibility | `src/desktop/mod.rs:349–393` | Changing pages clears typed work. Reopening Settings overwrites the edits. | Guard unsaved forms and answers, preserve focus on return and make discarding explicit. | Keyboard shortcuts can lose a draft. Medium |
| HIGH | Layout | `src/desktop/panels.rs:261,1225` | At 396 × 520 the first screen shows no indication of usage below the entire queue. The same panel follows every form. | Put usage and schedule before work on Queue. Keep detailed readings available through a named control. | The reason to wait can be out of sight. Medium |
| MEDIUM | Layout | `src/desktop/panels.rs:385,1016,1060` | Even with a pending question, the default queue shows only a Held count. The answer follows the full task description. | Open the question straight from Queue and put the answer first. | Reaches the answer in one selection instead of two. Medium |
| MEDIUM | UI | `src/desktop/mod.rs:364,600` and `src/desktop/panels.rs:955` | Back always resets to Queue with 30 rows, including after opening an Activity item or prerequisite. | Keep the source, filter, loaded rows, position and selection. | Avoid re-opening Activity, paging and finding the row again. Medium |
| MEDIUM | Writing | `src/desktop/panels.rs:620,716` | Activity repeats task titles and scatters timing across summary and step rows. | Group consecutive steps, keep failures and measured time together and label incomplete token reports. | Makes adjacent attempts comparable without hiding chronology. Medium |

## Two directions

**A · Compact sidebar.** Keep the large-screen sidebar and full-page navigation. Reduce each provider to a line with details on demand. Put status, hours and Resume on one row above the list. On compact windows use top tabs, a short status row and a separate usage disclosure. Keep New task beside the title. Restore the previous page after inspecting a task. This reuses almost all the layout but still separates the schedule from resets and hides the list while answering.

**B · Firing Line, selected.** Use a single horizontal navigation bar with Pause or Resume. Give Queue one illustrated status band with the next 24 hours, then measured usage and tasks. Put questions in the list with an immediate way to answer. Show detail next to the list on wide windows and let it take the full width on compact ones. Keep the same action and provider disclosure while scrolling a form. Successful task submissions go to Queue. Back steps through prerequisites to the originating list.

B takes more layout work and reserves less width for long titles during inspection. It removes a navigation step for a pending question and keeps state visible while reading detail. It assumes people regularly switch between monitoring and intervention. Exact times and plain language remain usable without interpreting the artwork. The time strip shows eligibility, reset markers and deadlines, never projected completion.

## What changed

![Queue with a paused shift, work hours, two provider readings and a question above three tasks](queue.png)

The slate toolbar and cream workspace fill the window. Queue and Activity expand with it. The scroll area reaches both sides and the bottom edge, with padding inside for controls and text. Forms stay centered at a comfortable reading width. Each [raised button](../src/desktop/brick.rs) keeps a fixed hit area while its face moves. Tabs sit six points apart, and the selected tab meets the reading surface. The palette draws on Sanzo Wada’s color combinations 167 and 296.

### Native screens

| Start a shift | Set up the worker | Monitor and respond |
| --- | --- | --- |
| [First launch](interface/welcome.png) | [Settings](interface/settings.png) | [Queue at minimum size](interface/queue-396.png) |
| [Connect repository](interface/repository.png) | [New task](interface/add.png) | [Task and answer](interface/multiline.png) |
| [Queue at full size](queue.png) | [Activity](activity.png) | [Reproduce the screens](../README.md#develop) |
| [Try a commit](interface/try.png) | [Report a problem](interface/report.png) | [Run a human review](human-review.md) |
| [Agent report](interface/agent-reply.png) | [Compact report](interface/agent-reply-320.png) | [How to continue](../README.md#when-a-task-stops) |

### Interaction changes

[Compare all](interface/settings-compare.png) shows each benefit and drawback in Settings, including repository commands. The normal view follows the draft and estimates the usage you want to reserve. Run the native exercise with `--settings-only` to verify keyboard access, narrow layouts and draft preservation.

In 0.9, [Settings](interface/settings.png) groups review, research and Foreman choices together. [New task](interface/add.png) shows the planned call count before submission. [Foreman](interface/foreman.png) opens a live brief without starting an agent. Run the native exercise with `--agents-only` to check these controls at compact and full widths. See [agent settings](agent-settings.md) for the review rules.

The toolbar keeps Pause available while work is enabled. First launch has one main action, **Connect repository**. Once a task is waiting, **Resume** becomes the primary action on Queue. Work hours, reset times and deadlines share a local 24-hour strip. The workshop changes from daylight to moonlight when the worker waits for hours or quota. Its windows glow during a step. Each cone leans as its reading approaches the configured limit. Text gives the state, percentages, ages and times independently.

- **Queue and task detail.** A question or held step opens directly from Queue. Held still lists all exceptions. A blank retry repeats a technical step. For an owner question, entering a nonblank answer reveals **Send and restart**. Cancellation requires confirmation. At 920 points and above the source list stays beside the task. Below that, Back returns to the source list.
- **Agent replies.** A question puts the decision and answer field first. A request for verification offers **Check existing edits** above the formatted report. The offline exercise verifies that the action stays visible at 320 and 850 points, copying preserves the Markdown and checking edits leaves a paused queue paused.
- **Activity.** The [activity log](activity.png) keeps the selected attempt in view as new events arrive. Failed checks, later repairs and the time spent on each attempt remain distinct. When no steps exist, the next action depends on whether a project or task exists.
- **Settings and Connect repository.** Usage limits have live comparisons against the last unexpired readings. The working-hours preview shares the worker’s clock rules. Cancelling a connection returns to the originating section. Reloading after a conflicting edit protects unsaved values. Repository trust, check permissions and optional failure hints appear before saving.
- **New task.** The selected project is visible with its path and commands one selection away. Building on a task is optional. The footer keeps the recipients and submission action visible. If the default implementer changes, the existing recipient check still blocks submission until the draft uses the new default or the original default is restored.

- **Finished work.** A successful worker result has its own human review. Try verifies the recorded commit before launching it. Checked steps, a saved guide and a private fix draft survive closing the app. The explicit Queue fix control is the only desktop path from a draft to a dependent task. A changed recipient disables that action until the draft is previewed again.

## Review after implementation

| Domain | Evidence inspected | Result |
| --- | --- | --- |
| Accessibility | [Controls](../src/desktop/controls.rs), [navigation](../src/desktop/mod.rs), focus restoration, Tab and Shift-Tab, Return, Escape, keyboard shortcuts, named buttons, target bounds and AccessKit state | 1 original plus 1 found during verification, both resolved |
| Layout | [Queue and split view](../src/desktop/panels.rs), [forms](../src/desktop/forms.rs), 396 × 454 minimum, both sides of the 920-point transition and narrower stress cases | 2 resolved |
| Writing | [Forms](../src/desktop/forms.rs) and [activity and recovery](../src/desktop/ledger.rs), including partial token reports, check privacy, restart and cancellation | 1 resolved |
| Typography | System text, Avenir Next titles and Menlo numerals in [shared styles](../src/desktop/controls.rs). Long list values open into wrapping detail. The smallest labels are 12 points. | Clear |
| Colors | Measured [palette](../src/desktop/controls.rs) pairs. Ink on paper 10.95∶1, muted text on paper 6.28∶1, pale text on the dark banner 7.86∶1, white on teal 7.75∶1, focus on white 8.41∶1 and field edges on white 3.65∶1. | Clear |
| UI | [Illustrations](../src/desktop/print.rs), [schedule and usage](../src/desktop/shift.rs), list selection, prerequisite links, history, pagination and recovery | 1 resolved |
| Motion | Static vector artwork and direct state changes. Scroll bounce is disabled. No looping animation or timed content reveal. | Clear |

All five original findings were addressed. During verification a separate accessibility check failed. GPUI Base’s visual selection styling did not expose the active control to AccessKit. [Navigation and choices](../src/desktop/controls.rs) now set toggle state. Rows and disclosures report whether their detail is open. The native exercise checks both the active and inactive states. No finding was excluded.

## Verification

- `scripts/check` passed on macOS for version 0.7.1 with formatting, Clippy, three offline simulator tests, 46 unit tests and 88 integration tests. The separate CLI-only configuration passed 33 unit tests and the same 88 integration tests.
- Build with `cargo build --locked --features ui-tests --example verify-ui`, then run `target/debug/examples/verify-ui target/screens --sweep`. With a custom Cargo target directory, use its `debug/examples` directory. The equivalent one-command run is in [Develop](../README.md#develop). The native Metal exercise passed with 187 captures at 16 window widths. The count represents scenes captured during interaction sequences.
- The main Queue and detail pass sampled 320, 390, 396, 675, 768, 919, 920, 1024, 1100, 1280 and 1440 points. Additional scenes covered 640, 840, 850, 1040 and 1072. The two narrowest widths deliberately go below the Mac window minimum. Every captured button had a name, a target at least 24 points on each axis and horizontal bounds inside the window within one point. The first question action fit vertically throughout the main width pass.
- The native exercise checks that the scroll area fills the window below the tabs and that Queue shares its side margins with the toolbar. A separate measurement pass covered 174 window sizes from 320 to 2560 points wide at heights of 454 and 790 points. Queue, Activity, Settings and New task reached both sides. Form actions stayed aligned with the narrower fields. All 187 captures showed the expected app surfaces at the four corners.
- On a fresh queue, open Activity, start a connection, go back and register a temporary checkout. Submit an incomplete form, toggle hint sharing and complete the connection by keyboard. Switch the implementer while drafting. Submission remains disabled until the new recipient is confirmed. A concurrent edit to an unrelated preference survives saving. A conflicting change leaves the stored hours intact and exposes Reload settings.
- Open a held question in one selection. Type a multiline answer. Try to navigate, keep editing, then explicitly discard. Test an actual retry, a cancelled task with two-step confirmation, opening a prerequisite and going back, and closing with unsaved work. In a queue of 52 tasks and 10 repositories, load more, inspect tasks 52 and 51 and press Escape. The original row returned to the same coordinates.
- Inspect work outside scheduled hours, quota waits, active and pausing workers, a blocked provider, an imminent deadline, a failed check and closing the app. The fixture uses an isolated worker lease. Only the empty close exercise starts an idle worker. Real queue data and live provider calls are excluded. Tests cover overnight hours, spring and autumn clock changes, stale readings and incomplete token totals.

- At 320, 396, 920 and 1280 points, inspect a real temporary task commit, check and accept it, restart, report a failed step, edit and discard the draft. At 1100 points, prefill an iOS launch command, use `/bin/pwd` to verify the actual launch directory, attach an image from the test clipboard, reject a changed implementer, confirm an edited draft and reuse the guide on an independent task. Failure and Stop use harmless local programs. The fixture never starts Simulator.
- An earlier manual smoke test used a disposable SwiftUI project and a new iPhone 17 simulator. The launched screen showed the task revision. Both Git checkouts stayed clean. The temporary simulator was removed.

**Project workflows.** Run `verify-ui` with `--factory-only` to open a synthetic repository, review and activate its definition, preview a case and queue it while paused. The exercise checks that the preview creates no tasks, submits a separate task with the selected gate and opens the recorded trial at 320 points. The full sweep includes this path.

**Not verified** — Manual VoiceOver output, localized and right-to-left text, macOS display zoom, the Finder folder and screenshot pickers, physical phones and live subscription accounts. The tests use typed paths, synthetic readings and an offscreen renderer at 2× scale. The reviewed app uses one light theme and English copy.

**Approve** for the inspected scope. No high-severity finding remains.
