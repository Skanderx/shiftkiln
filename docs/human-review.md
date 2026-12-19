# Try a finished change

In **Queue → Finished**, open a task marked **To try**. Its detail shows the local commit, the automated result and your checklist. You can try an older result while the worker is paused or busy on another task. The queue can keep moving while you review.

![A finished Paperfold task shows the reviewed commit, an iOS launch button and two steps for checking ruler alignment.](interface/try.png)

## Set up Try once per repository

Choose **Set up Try** on a result or under **Settings → Repositories**. Select an example to fill the field, edit it, then choose **Save command**. You can also supply `--try` during `shiftkiln init`. Saving never launches anything. Clear the field to disable Try. Registering the same repository again replaces its settings, including the launcher.

| Project | Example Try command |
| --- | --- |
| Static page on macOS | `open index.html` |
| Development server that opens a browser | `npm run dev -- --open` |
| Rust app | `cargo run --locked` |
| iOS app on macOS | `try-ios Paperfold "iPhone 17"` |
| Custom preview | `./scripts/preview` |

Only configure **trusted** projects and programs. A Try command runs with your permissions and can execute code changed by the agent. Enter a single executable and its arguments. Quote paths containing spaces. Pipes, shell chaining and variable expansion require your own trusted script. Never put credentials in a command. Review steps and suggestions are display text. Shiftkiln never runs them.

Click **Try** or run `shiftkiln try 1`. Shiftkiln verifies the linked worktree, named branch, full commit ID, parent, Git tree, staged content and working files. A missing checkout or unexpected edit stops the launch. Inspect **Show files** and **Check logs**. If a command exits with an error, **Show Try log** reveals its local output file. Shiftkiln leaves local edits alone. Git-ignored files and external build caches are outside the snapshot. Choose a command that rebuilds the app from this checkout.

The command starts in the task worktree. It receives `SHIFTKILN_TASK_ID`, `SHIFTKILN_COMMIT` and a private output directory in `SHIFTKILN_TRY_DIR`. Prefer that directory for generated files. The ordinary build environment is restricted as for checks. Try keeps the last 128 KiB of combined output in `checks/<id>/try.log`. One Try command can run per queue. **Stop command**, closing the app that launched it, Control-C in the launching terminal or a one-hour timeout stops the foreground process group. A browser or app already opened independently can stay open.

### iPhone Simulator

The Mac build embeds [the iOS helper](../scripts/try-ios). It uses Xcode’s command line tools and `/usr/bin/python3`. Choose an installed iOS simulator by exact name or UDID. If names repeat, use the UDID from `xcrun simctl list devices available`. The example can suggest the name of a single top-level Xcode project. Confirm that it matches your app scheme.

```sh
shiftkiln init . --check './scripts/check' --try 'try-ios Paperfold "iPhone 17"'
```

For a nested project, append `--project App/Paperfold.xcodeproj` or `--workspace App/Paperfold.xcworkspace` inside the Try command. The helper expects one iOS app product, a Debug configuration and standard DerivedData product locations. It builds for the selected simulator, boots it, installs the app, relaunches that bundle ID and opens the device window. This can replace an existing simulator installation and reuse its data. Use a dedicated test simulator when that matters. It never targets a physical phone. Xcode’s [Device Hub](https://developer.apple.com/documentation/xcode/managing-your-simulated-and-physical-devices-in-device-hub) and earlier Simulator front ends are supported. The [Device Hub launch sequence](https://github.com/react-native-community/cli/issues/2866) waits for the device to boot before requesting its window.

## Check the result

Use **How to try it** on a new task to supply one action and expected result per line. The CLI equivalent is repeatable `--step`. Both agents see these steps. Without explicit steps, the normal implementation turn can suggest up to three `TRY:` lines. If none are available, the checklist uses the acceptance criteria or task title. No extra model turn is needed.

Check the steps as you go. They survive a restart. **Accept** becomes available when all are checked. It records your decision locally. Automated checks, Codex approval and your decision stay separate. Acceptance never merges or pushes. By default, dependent work can start from a completed commit before you review it.

A [workflow with an acceptance gate](open-factory.md#route-a-task-and-wait-for-a-human) shows its question in task detail. New dependent work waits for your approval. A correction you explicitly queue can proceed immediately. If you request a fix, those dependents follow its reviewed commit and wait for your acceptance there. Other branches can continue. Restarting a review leaves already prepared worktrees pinned to their existing commits.

**Check again** resets the decision and step checkmarks on the same commit. **Save guide** pins this scenario for the same repository. Choose it under **How to try it** when creating another task. A copied guide starts unchecked. To change the starting revision too, use **Build on an earlier task**.

```sh
shiftkiln review 1
shiftkiln review 1 pass 1
shiftkiln review 1 pass 2
shiftkiln review 1 accept
shiftkiln review 1 save-guide
shiftkiln add 'Preserve alignment after zooming' --guide-from 1
```

## Send a correction

Choose **Needs a fix**, select the failing step and describe the result. You can choose a local PNG or JPEG or use **Paste image**. The private copy is limited to 12 MiB. It stays outside the worktree. Only the text of the confirmed task goes to the agents with their usual project context. Include any important visual detail in your note.

![Feedback form for the second review step with a description of the ruler slipping during rotation.](interface/report.png)

**Preview fix** or **⌘↩** saves a private draft. It includes the original commit, steps, failed step, observation, acceptance criteria and recipients. You can leave and come back, edit, or discard. Check the preview before choosing **Queue fix**. Only that confirmation creates a dependent task. If the implementer changes, edit and preview again. Discarding a draft removes its private screenshot copy and leaves the original file alone.

```sh
shiftkiln review 1 draft --step 2 --note 'The left end slips when I rotate the paper.'
shiftkiln review 1 preview
# If preview printed revision 3, confirm exactly that draft.
shiftkiln review 1 queue-fix 3
```

For a note from stdin, use `--note -`. Add `--screenshot /path/to/image.png`, omit the option to keep the current attachment, or use `--remove-screenshot`. `shiftkiln review 1 discard` removes a private draft. Ordinary `status`, `list`, `show` and `review` responses omit draft text and screenshot paths. The explicit `preview` includes your note. Anyone with access to the local queue can read its files.

After confirmation, **View fix** opens the linked task. The correction starts from the original commit and inherits its steps and criteria. Its checks, quota limits, work hours and review follow the usual rules. The original task stays complete.
