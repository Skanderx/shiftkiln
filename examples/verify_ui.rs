//! Offline native interaction smoke test. Only synthetic tasks are displayed.
use anyhow::{Context, Result, ensure};
use gpui::{
    AnyWindowHandle, ElementId, HeadlessAppContext, InputEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseUpEvent, ScrollDelta, ScrollEvent, point, px, size,
};
use gpui_base::test_support;
use serde_json::json;
use shiftkiln::{Provider, Store, desktop, now};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

struct Screen {
    app: HeadlessAppContext,
    window: AnyWindowHandle,
    out: PathBuf,
}
impl Screen {
    fn new(store: &Store, width: f32, height: f32, out: &Path) -> Result<Self> {
        Self::open(store, width, height, out, false)
    }
    fn open(
        store: &Store,
        width: f32,
        height: f32,
        out: &Path,
        own_idle_worker: bool,
    ) -> Result<Self> {
        if own_idle_worker {
            let state = store.read()?;
            ensure!(
                state.paused && state.tasks.is_empty() && state.projects.is_empty(),
                "Only an empty, paused fixture may start a worker"
            );
        }
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        app.update(desktop::init);
        let window = app
            .open_window(size(px(width), px(height)), |w, cx| {
                desktop::mount(store.clone(), own_idle_worker, w, cx)
            })?
            .into();
        Ok(Self {
            app,
            window,
            out: out.to_owned(),
        })
    }
    fn draw(&mut self) -> Result<()> {
        self.app.run_until_parked();
        self.app.update_window(self.window, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
        })?;
        self.app.run_until_parked();
        Ok(())
    }
    fn shot(&mut self, name: &str) -> Result<()> {
        self.draw()?;
        self.draw()?;
        let image = self.app.capture_screenshot(self.window)?;
        let path = self.out.join(format!("{name}.png"));
        image.save(&path)?;
        // Reuse the existing synthetic captures as local check evidence.
        // No second render and no real project data in the screenshots.
        if matches!(
            name,
            "queue"
                | "held"
                | "detail"
                | "activity"
                | "settings"
                | "try"
                | "add"
                | "verification"
                | "factory-preview"
        ) && let Some(folder) = std::env::var_os("SHIFTKILN_PROOF_DIR")
        {
            let file = PathBuf::from(folder).join(format!("{name}.png"));
            let mut dest = fs::File::create_new(file)?;
            std::io::copy(&mut fs::File::open(&path)?, &mut dest)?;
        }
        println!("Captured {name} {:?}", image.dimensions());
        self.app.update_window(self.window, |_, w, _| {
            for item in test_support::snapshots(w) {
                if item.role() == Some(gpui::Role::Button) {
                    let b = item.bounds();
                    assert!(
                        b.size.width >= px(24.) && b.size.height >= px(24.),
                        "{name}: small button {:?} {b:?}",
                        item.path()
                    );
                    // Offscreen vertical controls still need to fit horizontally.
                    assert!(
                        b.left() >= px(-1.) && b.right() <= w.viewport_size().width + px(1.),
                        "{name}: horizontal overflow {:?} {b:?}",
                        item.path()
                    );
                    assert!(
                        !item.label().unwrap_or_default().is_empty(),
                        "Button missing label {:?}",
                        item.path()
                    );
                }
            }
        })?;
        Ok(())
    }
    fn require(&mut self, id: impl Into<ElementId>) -> Result<test_support::ElementSnapshot> {
        let id = id.into();
        self.draw()?;
        let item = self
            .app
            .update_window(self.window, |_, w, _| test_support::find(w, &[], &id))?
            .unwrap_or_else(|| panic!("Missing {id:?}"));
        ensure!(
            item.visible(),
            "Control outside viewport {id:?}: {:?}",
            item.bounds()
        );
        Ok(item)
    }
    fn absent(&mut self, id: impl Into<ElementId>) -> Result<()> {
        let id = id.into();
        self.draw()?;
        let exists = self.app.update_window(self.window, |_, w, _| {
            test_support::find(w, &[], &id).is_some()
        })?;
        ensure!(!exists, "Unexpected control {id:?}");
        Ok(())
    }
    /// Bounded. The caller still asserts the final state.
    fn wait_for(&mut self, id: &'static str, present: bool) -> Result<()> {
        for _ in 0..200 {
            self.draw()?;
            let found = self.app.update_window(self.window, |_, w, _| {
                test_support::find(w, &[], &id.into()).is_some()
            })?;
            if found == present {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        Ok(())
    }
    fn insert(&mut self, text: &str) -> Result<()> {
        self.app.update_window(self.window, |_, w, cx| {
            w.dispatch_keystroke(
                Keystroke {
                    modifiers: Default::default(),
                    key: "text".into(),
                    key_char: Some(text.into()),
                },
                cx,
            );
        })?;
        self.draw()
    }
    fn scroll(&mut self, dy: f32) -> Result<()> {
        self.app.update_window(self.window, |_, w, cx| {
            let size = w.viewport_size();
            w.dispatch_event(
                ScrollEvent {
                    position: point(size.width / 2., size.height / 2.),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })?;
        self.draw()?;
        self.draw()
    }
    fn click(&mut self, id: impl Into<ElementId>) -> Result<()> {
        let id = id.into();
        let hit = self.require(id.clone())?;
        ensure!(hit.disabled() != Some(true), "Cannot click {id:?}");
        let position = hit.bounds().center();
        for event in [
            MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
        ] {
            self.app
                .update_window(self.window, |_, w, cx| w.dispatch_event(event, cx))?;
            self.draw()?;
        }
        Ok(())
    }
    // Drive the scroll view like a user, including controls below the fold.
    fn reach(&mut self, id: impl Into<ElementId>) -> Result<()> {
        let id = id.into();
        for _ in 0..32 {
            self.draw()?;
            let dy = self.app.update_window(self.window, |_, w, _| {
                let item =
                    test_support::find(w, &[], &id).unwrap_or_else(|| panic!("Missing {id:?}"));
                let b = item.bounds();
                // Use the actual scroll viewport. The tabs and pinned
                // form footer can all hide the centre of a partially visible key.
                let page = test_support::find(w, &[], &"main".into())
                    .expect("Missing scroll viewport")
                    .bounds();
                if b.top() < page.top() {
                    104.
                } else if b.bottom() > page.bottom() || !item.visible() {
                    -104.
                } else {
                    0.
                }
            })?;
            if dy == 0. {
                return Ok(());
            }
            self.scroll(dy)?;
        }
        anyhow::bail!("Failed to reach {id:?}")
    }
    fn tab_to_setting(&mut self, name: &str) -> Result<()> {
        // A full traversal includes the two fallback choices. Derive the
        // bound from the current form so each focusable control can be visited.
        self.draw()?;
        let controls = self
            .app
            .update_window(self.window, |_, w, _| test_support::snapshots(w).len())?;
        for _ in 0..=controls {
            self.key("tab")?;
            if self.app.update_window(self.window, |_, w, _| {
                test_support::snapshots(w)
                    .iter()
                    .any(|item| item.label() == Some(name) && item.focused() == Some(true))
            })? {
                return Ok(());
            }
        }
        anyhow::bail!("Could not tab to {name}")
    }

    fn key(&mut self, k: &str) -> Result<()> {
        self.app.update_window(self.window, |_, w, cx| {
            // GPUI activates a focused button on key-up. Text input runs
            // on key-down, so simulate both halves of a physical keystroke.
            let key = Keystroke::parse_with_os(k, cx.platform_info().os).unwrap();
            w.dispatch_keystroke(key.clone(), cx);
            w.dispatch_event(gpui::KeyUpEvent { keystroke: key }.to_platform_input(), cx);
        })?;
        self.draw()
    }
}

fn verify_design_question(root: &Path, repo: &Path, out: &Path) -> Result<()> {
    let store = Store::open(Some(root.join("design")))?;
    store.register(repo, "cargo test", None)?;
    let t = store.enqueue(None, "Choose a layout", "Compare the layouts", None, None)?;
    let file = store.home().join("queue.json");
    let mut sample = serde_json::to_value(store.read()?)?;
    let task = &mut sample["tasks"][0];
    task["status"] = "held".into();
    task["phase"] = "implement".into();
    task["base"] = task["source_commit"].clone();
    task["blocker"] = json!({"provider":"codex","reason":r#"QUESTION: Which view should open first?
I recommend A to keep the list visible.

```html
<style>main {display:grid;grid-template-columns:1fr 1fr;gap:1em}article{background:#efe6d5;padding:1em}i{display:block;height:6px;background:#536f69;margin:.6em}</style>
<main><article>A. List<i></i><i></i><i></i></article><article>B. Detail<details><summary>Task</summary>Notes</details></article></main>
```"#});
    fs::write(&file, serde_json::to_vec(&sample)?)?;
    for width in [320., 396., 1072.] {
        let mut ui = Screen::new(&store, width, 830., out)?;
        ui.click("question")?;
        ui.reach("toggle-design")?;
        ensure!(ui.require("toggle-design")?.expanded() == Some(true));
        let h = ui.require("design-preview")?.bounds().size.height;
        ui.click("resize-design")?;
        ensure!(ui.require("design-preview")?.bounds().size.height > h);
        ui.click("toggle-design")?;
        ui.absent("design-preview")?;
        ensure!(ui.require("toggle-design")?.expanded() == Some(false));
        ui.click("toggle-design")?;
        ui.click("resize-design")?;
        ui.reach("design-preview")?;
        ui.require("design-preview")?;
        ui.key("escape")?;
        ui.absent("design-preview")?;
        ui.require("question")?;
    }
    let docs = store.worktree(t.id).join("docs/interface-options");
    fs::create_dir_all(&docs)?;
    fs::write(
        docs.join("index.html"),
        "<details><summary>Layout A</summary>Task list</details>",
    )?;
    sample["tasks"][0]["blocker"]["reason"] =
        "QUESTION: Which layout?\n\n[Compare](docs/interface-options/index.html)\n\nA or B".into();
    fs::write(&file, serde_json::to_vec(&sample)?)?;
    let mut ui = Screen::new(&store, 960., 880., out)?;
    ui.click("question")?;
    ui.absent("retry")?;
    ui.tab_to_setting("Your answer or retry note")?;
    ui.insert("Start with the list.")?;
    ui.reach("toggle-design")?;
    ui.click("toggle-design")?;
    ui.absent("design-preview")?;
    ensure!(
        ui.require("retry")?.label() == Some("Send and restart"),
        "Closing the preview lost the answer"
    );
    ensure!(
        store.read()?.task(t.id)?.needs_input(),
        "Preview changed the queue"
    );
    println!("Verified design questions and inline preview controls");
    Ok(())
}

fn verify_replies(root: &Path, repo: &Path, out: &Path) -> Result<()> {
    let store = Store::open(Some(root.join("reports")))?;
    store.register(repo, "cargo test", None)?;
    let title = "Keep the preview steady while dragging a handle";
    let t = store.enqueue(None, title, title, None, None)?;
    let dir = store.worktree(t.id);
    ensure!(
        Command::new("git")
            .current_dir(repo)
            .args(["worktree", "add", "-q", "-b", &t.branch()])
            .arg(&dir)
            .status()?
            .success(),
        "Could not prepare sample edits"
    );
    fs::write(dir.join("Preview.swift"), "// Offline fixture")?;
    let file = store.home().join("queue.json");
    let mut sample = serde_json::to_value(store.read()?)?;
    let task = &mut sample["tasks"][0];
    task["implementer"] = "claude".into();
    task["status"] = "held".into();
    task["phase"] = "implement".into();
    task["attempts"] = 1.into();
    task["base"] = task["source_commit"].clone();
    task["note"] = "Claude needs input. I can't run commands.".into();
    task["blocker"] = json!({"provider":"claude","reason":r#"I can't run commands here. The preview still needs a check at `PreviewTests.swift:42`.

**What changed**

- **Handle position** stays fixed when the pointer crosses the edge.
- **Undo** restores the previous angle.
  - Added `testDraggingAcrossTheEdgeKeepsTheOriginalHandleSelected`.
  - Kept the existing checks for *both* handles.

### What to verify

1. Drag the left handle across the frame.
2. Check that **Undo** returns it to `30°`.

```swift
XCTAssertEqual(preview.angle, 30)
```

| Case | Expected |
| --- | --- |
| Edge | Holds |
| Undo | Restores |"#});
    fs::write(&file, serde_json::to_vec(&sample)?)?;
    for width in [320., 850.] {
        let mut ui = Screen::new(&store, width, 850., out)?;
        ui.absent("question")?;
        ui.click("attention")?;
        ui.require("check-edits")?;
        ui.absent("retry")?;
        ui.shot(&format!("agent-reply-{}", width as usize))?;
        ui.scroll(-455.)?;
        ui.shot(&format!("agent-reply-end-{}", width as usize))?;
    }
    let mut ui = Screen::new(&store, 1120., 800., out)?;
    ui.click("attention")?;
    ui.click("retry-note")?;
    ui.absent("check-edits")?;
    ui.require("retry")?;
    ui.click("retry-note")?;
    ui.absent("retry")?;
    ui.click("copy-report")?;
    let source = ui
        .app
        .update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    ensure!(
        source.as_deref() == sample["tasks"][0]["blocker"]["reason"].as_str(),
        "Copy lost Markdown"
    );
    ui.click("check-edits")?;
    for _ in 0..250 {
        ui.draw()?;
        if store.read()?.task(t.id)?.phase == shiftkiln::Phase::Check {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    ensure!(
        store.read()?.task(t.id)?.phase == shiftkiln::Phase::Check && store.read()?.paused,
        "Check action should queue the snapshot without resuming the worker"
    );
    Ok(())
}

// The scroll viewport fills the window below the tabs. Only the controls keep a reading inset.
fn fills_window(ui: &mut Screen, with_queue: bool) -> Result<()> {
    let viewport = ui
        .app
        .update_window(ui.window, |_, w, _| w.viewport_size())?;
    let page = ui.require("main")?.bounds();
    let tabs = ui.require("queue")?.bounds();
    ensure!(
        page.left() == px(0.)
            && page.right() == viewport.width
            && page.top() == tabs.bottom()
            && page.bottom() == viewport.height,
        "Unexpected frame around the page: {page:?} in {viewport:?}"
    );
    if with_queue {
        let first = ui.require("current")?.bounds();
        let last = ui.require("new-task")?.bounds();
        let pause = ui.require("pause")?.bounds();
        ensure!(
            first.left() > px(0.)
                && first.left() <= px(24.)
                && first.left() == viewport.width - last.right()
                && last.right() == pause.right(),
            "Queue and toolbar must use the same window margins at {viewport:?}"
        );
    }
    Ok(())
}

fn rows_line_up(ui: &mut Screen) -> Result<()> {
    for row in [
        &["queue", "activity", "settings"][..],
        &["current", "held", "finished", "new-task"][..],
    ] {
        let first = ui.require(row[0])?.bounds();
        let mut last = first;
        for &id in &row[1..] {
            let b = ui.require(id)?.bounds();
            ensure!(
                b.top() == first.top() && b.bottom() == first.bottom(),
                "{id} wrapped or changed height: {first:?} {b:?}"
            );
            ensure!(
                b.left() - last.right() >= px(5.),
                "Crowded neighbours before {id}"
            );
            last = b;
        }
    }
    Ok(())
}

// Start on Activity, drag onto Settings and release. Neither target should
// activate. Then use both input paths and compare the same toolbar bounds.
fn verify_navigation(ui: &mut Screen) -> Result<()> {
    let queue = ui.require("queue")?.bounds();
    let away = ui.require("settings")?.bounds().center();
    let activity = ui.require("activity")?.bounds();
    let pause = ui.require("pause")?.bounds();
    ui.tab_to_setting("Activity")?;
    let focused = ui.require("activity")?;
    ensure!(focused.description() == Some("Activity  ⌘2"));
    ensure!(focused.bounds() == activity && focused.selected() == Some(false));
    for event in [
        MouseDownEvent {
            position: activity.center(),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        gpui::MouseMoveEvent {
            position: away,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }
        .to_platform_input(),
        MouseUpEvent {
            position: away,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
    ] {
        ui.app
            .update_window(ui.window, |_, w, cx| w.dispatch_event(event, cx))?;
        ensure!(ui.require("activity")?.bounds() == activity);
        ensure!(ui.require("queue")?.selected() == Some(true));
    }
    ui.click("activity")?;
    ensure!(ui.require("activity")?.selected() == Some(true));
    ensure!(ui.require("activity")?.bounds() == activity);
    ensure!(ui.require("queue")?.bounds() == queue);
    ensure!(ui.require("pause")?.bounds() == pause);
    ui.key("cmd-1")?;
    ensure!(ui.require("queue")?.selected() == Some(true));
    Ok(())
}

// Compare regions inside the same button at rest and on press.
// Its bevel, face and attached side move within a fixed click target.
fn press_brick(ui: &mut Screen, id: &'static str, frame: &str) -> Result<()> {
    let target = ui.require(id)?;
    let disabled = target.disabled() == Some(true);
    let b = target.bounds();
    let position = b.center();
    let rest = ui.app.capture_screenshot(ui.window)?;
    ui.app.update_window(ui.window, |_, w, cx| {
        w.dispatch_event(
            MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        )
    })?;
    ui.shot(frame)?;
    ensure!(
        ui.require(id)?.bounds() == b,
        "{id} shifted its hit box on press"
    );
    let held = ui.app.capture_screenshot(ui.window)?;
    ensure!(rest.dimensions() == held.dimensions());
    let scale = ui.app.update_window(ui.window, |_, w, _| {
        rest.width() as f32 / f32::from(w.viewport_size().width)
    })?;
    let device = |p: gpui::Pixels| (f32::from(p) * scale).round() as u32;
    let changed = |from, to| {
        (device(from)..device(to).min(rest.height())).any(|y| {
            (device(b.left())..device(b.right()).min(rest.width()))
                .any(|x| rest.get_pixel(x, y) != held.get_pixel(x, y))
        })
    };
    if disabled {
        ensure!(!changed(b.top(), b.bottom()), "{id} moved when disabled");
    } else {
        ensure!(
            changed(b.top(), b.top() + px(6.)),
            "{id} bevel stayed still"
        );
        ensure!(
            changed(b.top() + px(6.), b.bottom() - px(5.)),
            "{id} face stayed still"
        );
        ensure!(
            changed(b.bottom() - px(5.), b.bottom()),
            "{id} side stayed still"
        );
    }
    ui.app.update_window(ui.window, |_, w, cx| {
        w.dispatch_event(
            MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        )
    })?;
    ui.draw()
}

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/screens".into()),
    );
    fs::create_dir_all(&out)?;
    let tmp = tempfile::tempdir()?;
    let store = Store::open(Some(tmp.path().join("queue")))?;
    let repository = tmp.path().join("orchard");
    fs::create_dir(&repository)?;
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["commit", "-qm", "Start", "--allow-empty"],
    ] {
        ensure!(
            Command::new("git")
                .current_dir(&repository)
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@localhost"
                ])
                .args(args)
                .status()?
                .success(),
            "Could not create sample repository"
        );
    }
    if std::env::args().any(|s| s == "--memory-only" || s == "--sweep") {
        verify_memory(tmp.path(), &repository, &out)?;
    }
    if std::env::args().any(|s| s == "--memory-only") {
        return Ok(());
    }
    if std::env::args().any(|s| s == "--settings-only" || s == "--sweep") {
        verify_settings_guide(tmp.path(), &repository, &out)?;
    }
    if std::env::args().any(|s| s == "--settings-only") {
        return Ok(());
    }
    if std::env::args().any(|s| s == "--agents-only" || s == "--sweep") {
        verify_agents(tmp.path(), &repository, &out)?;
    }
    if std::env::args().any(|s| s == "--agents-only") {
        return Ok(());
    }
    if std::env::args().any(|s| s == "--factory-only" || s == "--sweep") {
        verify_factory(tmp.path(), &repository, &out)?;
    }
    if std::env::args().any(|s| s == "--factory-only") {
        return Ok(());
    }
    verify_design_question(tmp.path(), &repository, &out)?;
    if std::env::args().any(|s| s == "--design-only") {
        return Ok(());
    }
    verify_replies(tmp.path(), &repository, &out)?;
    if std::env::args().any(|s| s == "--replies-only") {
        return Ok(());
    }
    verify_review(tmp.path(), &out)?;
    if std::env::args().any(|s| s == "--review-only") {
        return Ok(());
    }
    if std::env::args().any(|s| s == "--sweep") {
        let idle = Store::open(Some(tmp.path().join("empty-for-close")))?;
        let mut ui = Screen::open(&idle, 640., 510., &out, true)?;
        ui.draw()?;
        ui.key("cmd-w")?;
        ui.shot("closing")?;
        ui.absent("pause")?;
        ui.absent("first-project")?;
    }
    store.set_provider_limit(Provider::Claude, 80)?;
    {
        let mut ui = Screen::new(&store, 1072., 736., &out)?;
        ui.shot("welcome")?;
        fills_window(&mut ui, false)?;
        ui.absent("pause")?;
        ui.key("cmd-2")?;
        ui.shot("empty-activity")?;
        ui.click("activity-connect")?;
        ui.require("browse")?;
        ui.key("escape")?;
        ui.require("activity-connect")?;
        ui.key("cmd-1")?;
        ui.click("first-project")?;
        ui.shot("repository")?;
        ensure!(
            ui.require("share-hints")?.bounds().bottom() + px(12.)
                <= ui.require("save")?.bounds().top(),
            "The privacy control should clear the pinned footer"
        );
        ui.key("cmd-enter")?;
        ui.require("dismiss")?;
        ui.shot("repository-error")?;
        ui.click("dismiss")?;
        // Removing the focused Dismiss button must leave keyboard navigation active.
        ui.key("escape")?;
        ui.require("first-project")?;
        ui.key("cmd-n")?;
        ui.require("browse")?;
        ui.click("share-hints")?;
        ui.shot("repository-hints")?;
        ensure!(
            ui.require("share-hints")?.checked() == Some(true),
            "Failure hints missing toggle state"
        );
        ui.click("share-hints")?;
        ui.key("escape")?;
        ui.click("settings")?;
        ui.click("implement-claude")?;
        ui.click("implement-codex")?;
        ui.click("implement-claude")?;
        ui.click("parallel-tasks")?;
        ensure!(
            ui.require("parallel-tasks")?.checked() == Some(true)
                && ui.require("serial-tasks")?.checked() == Some(false),
            "Parallel work choice missing toggle state"
        );
        ensure!(
            ui.require("hours")?.bounds().bottom() <= ui.require("main")?.bounds().bottom(),
            "Set hours must clear the settings footer"
        );
        ui.click("hours")?;
        ensure!(ui.require("hours")?.checked() == Some(true));
        ui.shot("settings")?;
        ensure!(
            ui.require("implement-claude")?.checked() == Some(true)
                && ui.require("implement-codex")?.checked() == Some(false),
            "Implementer choice missing toggle state"
        );
        ui.tab_to_setting("Claude usage limit (%)")?;
        ui.key("cmd-a")?;
        ui.insert("76")?;
        ui.tab_to_setting("Start time")?;
        ui.key("cmd-a")?;
        ui.insert("25:00")?;
        ui.key("tab")?;
        ui.click("save")?;
        ui.shot("settings-invalid-hours")?;
        let unchanged = store.read()?;
        ensure!(
            unchanged.schedule.is_none() && unchanged.claude.limit == 80,
            "Invalid hours saved part of the draft"
        );
        // Save must focus the start field so a correction needs no extra navigation.
        ui.key("cmd-a")?;
        ui.insert("21:30")?;
        ui.shot("settings-overnight")?;
        store.set_limit(72)?;
        ui.key("cmd-enter")?;
        let corrected = store.read()?;
        ensure!(
            corrected.schedule == Some("21:30-07:00".parse()?),
            "Corrected overnight hours were not saved"
        );
        ensure!(
            corrected.claude.limit == 76,
            "Correction lost the Claude edit"
        );
        ensure!(
            store.read()?.parallel,
            "Parallel task setting was not saved"
        );
        ensure!(
            store.read()?.codex.limit == 72,
            "Settings lost a concurrent CLI edit"
        );
        ensure!(
            store.read()?.implementer == Provider::Claude,
            "Claude was not selected"
        );
        store.set_limit(85)?;
        ui.click("settings")?;
        ui.absent("reload")?;
        ui.click("always")?;
        ensure!(
            ui.require("always")?.checked() == Some(true),
            "Expected all hours after choosing it"
        );
        ui.tab_to_setting("Claude usage limit (%)")?;
        ui.key("cmd-a")?;
        ui.insert("60")?;
        store.set_schedule(Some("09:00-13:00".parse()?))?;
        ui.key("cmd-enter")?;
        ensure!(
            store.read()?.schedule.unwrap().start == "09:00",
            "Conflicting settings were overwritten"
        );
        ensure!(
            store.read()?.claude.limit == 76,
            "Conflict saved part of the draft"
        );
        ui.shot("settings-conflict")?;
        // Expanding the guide must leave the conflict and its recovery visible.
        ui.click("compare-settings")?;
        ui.require("reload")?;
        ui.require("dismiss")?;
        ui.click("compare-settings")?;
        ui.require("dismiss")?;
        ui.click("reload")?;
        ui.require("stay")?;
        ui.click("discard")?;
        ui.absent("reload")?;
        ensure!(
            ui.require("hours")?.checked() == Some(true),
            "Reload did not restore saved hours"
        );
        ui.key("escape")?;
        store.set_provider_limit(Provider::Claude, 80)?;
        store.set_schedule(Some("22:00-07:00".parse()?))?;
    }
    {
        let store = Store::open(Some(tmp.path().join("connect-recovery")))?;
        let mut ui = Screen::new(&store, 1072., 900., &out)?;
        ui.draw()?;
        ui.click("first-project")?;
        ui.insert(&repository.display().to_string())?;
        ui.key("tab")?; // Browse
        ui.key("tab")?; // Full check
        ui.insert("cargo test && cargo build")?;
        ui.key("tab")?;
        ui.insert("cargo fmt --check")?;
        ui.key("tab")?;
        ui.insert("open index.html")?;
        ui.click("share-hints")?;
        ui.key("cmd-enter")?;
        ui.require("dismiss")?;
        ensure!(
            store.read()?.projects.is_empty(),
            "Invalid check registered a repository"
        );
        ensure!(
            ui.require("share-hints")?.checked() == Some(true),
            "Failed connection lost hint consent"
        );
        ui.click("share-hints")?;
        ensure!(
            ui.require("share-hints")?.checked() == Some(false),
            "Could not turn off hint sharing after a failed connection"
        );
        ui.click("share-hints")?;
        ui.key("cmd-enter")?; // Revalidate and return focus to the full check.
        ui.require("dismiss")?;
        ui.key("escape")?;
        ui.require("discard")?;
        ui.key("escape")?; // Keep editing the invalid full check.
        ui.key("cmd-a")?;
        ui.insert("cargo test")?;
        ui.key("cmd-enter")?;
        let projects = store.read()?.projects;
        ensure!(
            projects.len() == 1
                && projects[0].root == repository.canonicalize()?
                && projects[0].check == "cargo test"
                && projects[0].quick.as_deref() == Some("cargo fmt --check")
                && projects[0].try_command.as_deref() == Some("open index.html")
                && projects[0].share_check_hints,
            "Correcting the full check lost the folder, commands or hint preference"
        );
    }
    {
        let mut ui = Screen::new(&store, 1072., 736., &out)?;
        ui.draw()?;
        ui.click("first-project")?;
        ui.insert(&repository.display().to_string())?;
        ui.key("tab")?; // Browse
        ui.key("tab")?; // Full check
        ui.insert("cargo test")?;
        ui.key("tab")?;
        ui.insert("cargo fmt --check")?;
        ui.key("cmd-enter")?;
        let projects = store.read()?.projects;
        if projects.is_empty() {
            ui.shot("connect-failure")?;
        }
        ensure!(
            projects.len() == 1
                && projects[0].check == "cargo test"
                && projects[0].quick.as_deref() == Some("cargo fmt --check")
                && !projects[0].share_check_hints,
            "Repository registration or check privacy failed"
        );
        ui.require("save")?;
        ui.key("escape")?;
        ui.shot("empty-queue")?;
        ui.require("new-task")?;
        ui.key("cmd-2")?;
        ui.click("activity-add")?;
        ui.click("repositories")?;
        ui.click("back")?;
        ui.require("activity-add")?;
        ui.key("cmd-1")?;
    }
    for title in [
        "Keep filters when reopening the search panel",
        "Show recent imports in the library",
        "Restore keyboard focus after saving",
        "Handle empty results without a flash",
        "Improve export error messages",
    ] {
        store.enqueue(
            None,
            title,
            "Keep this change small and add a regression test.",
            None,
            None,
        )?;
    }
    let state = store.home().join("queue.json");
    let mut fixture = serde_json::to_value(store.read()?)?;
    fixture["usage"] = json!({"checked_at":now(),"windows":[{"name":"5h","used":68,"resets_at":now()+7100},{"name":"7d","used":42,"resets_at":now()+265000}]});
    fixture["claude"]["usage"] = json!({"checked_at":now(),"windows":[{"name":"5h","used":36,"resets_at":now()+10600},{"name":"7d","used":59,"resets_at":now()+357600}]});
    fixture["tasks"][3]["status"] = "held".into();
    fixture["tasks"][3]["phase"] = "implement".into();
    fixture["tasks"][3]["acceptance"] = "Show a stable empty state on launch.".into();
    fixture["tasks"][3]["blocker"] =
        json!({"provider":"claude","reason":"Which view should appear before the first search?"});
    fixture["tasks"][3]["note"] =
        "Claude needs input. Which view should appear before the first search?".into();
    fixture["tasks"][4]["status"] = "done".into();
    fixture["events"] = json!([
        {"id":5,"at":now()-780,"phase":"implement","seconds":86,"outcome":"passed","provider":"claude","tokens":{"input":9840,"output":1240},"message":"Claude implementation ready for checks."},
        {"id":5,"at":now()-756,"phase":"quick_check","seconds":24,"outcome":"revision","message":"Quick check failed (cargo fmt --check, exit 1)."},
        {"id":5,"at":now()-718,"phase":"implement","seconds":38,"outcome":"passed","provider":"claude","tokens":{"input":7140,"output":188},"message":"Claude implementation ready for checks."},
        {"id":5,"at":now()-694,"phase":"quick_check","seconds":24,"outcome":"passed","message":"cargo fmt --check passed."},
        {"id":5,"at":now()-631,"phase":"check","seconds":63,"outcome":"passed","message":"cargo test passed."},
        {"id":5,"at":now()-570,"phase":"review","seconds":61,"outcome":"passed","provider":"codex","tokens":{"input":8240,"output":742},"message":"Codex read-only review approved."},
        {"id":5,"at":now()-569,"phase":"commit","seconds":1,"outcome":"committed","message":"Approved and committed on shiftkiln/task-5"},
        {"id":4,"at":now()-300,"phase":"implement","seconds":18,"outcome":"needs_input","provider":"claude","message":"Claude needs input. Which view should appear before the first search?"}
    ]);
    fs::write(&state, serde_json::to_vec(&fixture)?)?;
    let mut ui = Screen::new(&store, 1072., 736., &out)?;
    ui.shot("queue")?;
    fills_window(&mut ui, true)?;
    ui.click("usage-claude")?;
    ui.require("refresh-claude")?;
    ui.shot("usage")?;
    ensure!(
        ui.require("usage-claude")?.expanded() == Some(true),
        "Missing usage disclosure state"
    );
    ui.key("escape")?;
    ensure!(
        ui.require("usage-claude")?.expanded() == Some(false),
        "Usage disclosure stuck open"
    );
    ui.key("cmd-shift-p")?;
    ensure!(!store.read()?.paused, "Keyboard resume failed");
    ui.key("cmd-shift-p")?;
    ensure!(store.read()?.paused, "Keyboard pause failed");
    ui.click("question")?;
    ui.absent("retry")?;
    ui.absent("check-edits")?;
    ui.insert("Show recent searches first.")?;
    ui.key("enter")?;
    ui.insert("Keep a clear button beside each one.")?;
    ui.shot("multiline")?;
    ui.key("cmd-2")?;
    ui.require("stay")?;
    ui.key("escape")?;
    ensure!(
        ui.require("retry")?.label() == Some("Send and restart"),
        "Reply missing after returning"
    );
    ui.key("escape")?;
    ui.click("discard")?;
    ui.require("question")?;
    ui.click("usage-claude")?;
    ui.click("refresh-claude")?;
    ui.click("usage-codex")?;
    ui.click("refresh-codex")?;
    ui.key("escape")?;
    ui.click("pause")?;
    ensure!(!store.read()?.paused, "Resume failed");
    ui.click("pause")?;
    ensure!(store.read()?.paused, "Pause failed");
    ensure!(
        ui.require("held")?
            .label()
            .unwrap_or_default()
            .contains("Needs you")
    );
    ui.click("held")?;
    ui.shot("held")?;
    ui.click(("task", 4_u64))?;
    ui.key("escape")?;
    ui.require(("task", 4_u64))?;
    ui.click(("task", 4_u64))?;
    ui.shot("detail")?;
    for k in ["h", "o", "m", "e"] {
        ui.key(k)?;
    }
    ui.click("cancel")?;
    ui.require("keep")?;
    ui.absent("retry")?;
    ui.key("escape")?;
    ensure!(
        ui.require("retry")?.label() == Some("Send and restart")
            && store.read()?.task(4)?.needs_input(),
        "Aborting cancellation lost the reply or changed the hold"
    );
    ui.click("cancel")?;
    ui.click("keep")?;
    ui.absent("confirm")?;
    ensure!(
        ui.require("retry")?.label() == Some("Send and restart"),
        "Keep task lost the draft answer"
    );
    ui.click("retry")?;
    ensure!(
        store.read()?.task(4)?.status == shiftkiln::Status::Queued
            && store.read()?.task(4)?.blocker.is_none()
            && store.read()?.task(4)?.guidance == "home",
        "Retry failed"
    );
    ui.key("cmd-2")?;
    ui.shot("activity")?;
    ui.key("down")?;
    ui.key("enter")?;
    ui.require("back")?;
    ui.shot("activity-detail")?;
    ui.key("escape")?;
    ui.require(("event", 0_usize))?;
    ui.key("down")?;
    ui.key("enter")?;
    ui.require("back")?;
    ui.click("back")?;
    ui.require(("event", 1_usize))?;
    ui.key("cmd-n")?;
    ui.shot("add")?;
    ui.click("repositories")?;
    ui.shot("task-project")?;
    ui.key("escape")?;
    ui.click("dependency")?;
    ui.insert("#5")?;
    ui.shot("task-dependency")?;
    ui.key("cmd-a")?;
    ui.key("backspace")?;
    ui.key("escape")?;
    for k in ["a", "b", "c", "cmd-2"] {
        ui.key(k)?;
    }
    ui.shot("discard")?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.tasks.len() == 5,
        "Save bypassed discard prompt"
    );
    ui.key("escape")?; // keep editing
    ui.key("cmd-w")?;
    ui.require("stay")?;
    ui.key("escape")?;
    ui.key("escape")?; // explicit discard before leaving the draft
    ui.click("discard")?;
    ui.key("cmd-n")?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.tasks.len() == 5,
        "Cancelled draft leaked into a new task"
    );
    for k in [
        "t",
        "e",
        "s",
        "t",
        "tab",
        "p",
        "a",
        "s",
        "s",
        "tab",
        "shift-tab",
        "tab",
        "o",
        "k",
        "cmd-enter",
    ] {
        ui.key(k)?;
    }
    if store.read()?.tasks.len() != 6 {
        ui.shot("key-failure")?;
    }
    ensure!(store.read()?.tasks.len() == 6, "Keyboard submission failed");
    let saved = store.read()?;
    ensure!(
        saved.task(6)?.title == "test"
            && saved.task(6)?.prompt == "pass"
            && saved.task(6)?.acceptance.as_deref() == Some("ok")
            && saved.task(6)?.implementer == Provider::Claude,
        "Tab should focus task context then acceptance criteria"
    );
    // A concurrent agent changing the default must not change the recipient
    // of an open task form without explicit confirmation, even on repeated ⌘N.
    ui.key("cmd-n")?;
    ui.key("a")?;
    ui.key("tab")?;
    ui.insert("Keep the filter visible.")?;
    ui.click("guide-options")?;
    ui.insert("Resize the search panel.")?;
    ui.key("escape")?;
    ui.click("dependency")?;
    ui.insert("#5, x")?;
    ui.key("escape")?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.tasks.len() == 6 && ui.require("dependency")?.expanded() == Some(true),
        "Invalid prerequisites should reopen the field without queuing"
    );
    ui.key("cmd-a")?;
    ui.insert("#5, #6")?;
    ui.key("escape")?;
    ui.shot("task-multiple-prerequisites")?;
    store.set_implementer(Provider::Codex)?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.tasks.len() == 6,
        "Draft changed provider silently"
    );
    ui.key("cmd-n")?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.tasks.len() == 6,
        "Reopening a draft changed its implementer"
    );
    ui.shot("provider-changed")?;
    ensure!(
        ui.require("save")?.disabled() == Some(true),
        "Provider change must disable submission"
    );
    press_brick(&mut ui, "save", "brick-disabled")?;
    ensure!(ui.require("save")?.disabled() == Some(true));
    ui.click("adopt-implementer")?;
    ui.key("cmd-enter")?;
    if store.read()?.tasks.len() != 7 {
        ui.shot("failed-submit")?;
    }
    let saved = store.read()?;
    let task = saved.task(7)?;
    ensure!(
        saved.tasks.len() == 7
            && task.implementer == Provider::Codex
            && task.acceptance.is_none()
            && task.title == "a"
            && task.prompt == "Keep the filter visible."
            && task.steps == ["Resize the search panel."]
            && task.after == Some(5)
            && task.also_after == [6],
        "Correcting prerequisites and confirming the provider must queue the intact draft once"
    );
    store.cancel(7)?;
    store.set_implementer(Provider::Claude)?;
    ui.click(("task", 1_u64))?;
    ui.click("cancel")?;
    ui.shot("cancel")?;
    ui.key("escape")?;
    ui.click("cancel")?;
    ui.click("keep")?;
    ui.click("cancel")?;
    ui.click("confirm")?;
    ensure!(store.read()?.task(1)?.status == shiftkiln::Status::Cancelled);
    let mut small = Screen::new(&store, 396., 520., &out)?;
    small.shot("compact")?;
    press_brick(&mut small, "new-task", "brick-push-button")?;
    small.require("save")?;
    small.key("escape")?;
    small.require("new-task")?;
    press_brick(&mut small, "activity", "brick-push-tab")?;
    ensure!(small.require("activity")?.checked() == Some(true));
    small.key("cmd-1")?;
    small.click("activity")?;
    small.shot("compact-activity")?;
    small.click("settings")?;
    small.shot("compact-settings")?;
    let mut limited = serde_json::to_value(store.read()?)?;
    limited["paused"] = false.into();
    for task in limited["tasks"].as_array_mut().unwrap() {
        if task["status"] == "queued" {
            task["phase"] = "review".into();
        }
    }
    limited["usage"]["windows"][0]["used"] = 86.into();
    fs::write(&state, serde_json::to_vec(&limited)?)?;
    let mut waiting = Screen::new(&store, 1072., 736., &out)?;
    ensure!(store.read()?.overview(true, now()).mode == shiftkiln::Mode::Limited);
    waiting.shot("limited")?;
    waiting.click("pause")?;
    ensure!(store.read()?.paused, "Cannot pause a waiting queue");
    let mut blocked = limited;
    blocked["usage"]["windows"][0]["used"] = 36.into();
    blocked["claude"]["blocker"] = "Sign in with claude auth login and retry usage.".into();
    for task in blocked["tasks"].as_array_mut().unwrap() {
        if task["status"] == "queued" {
            task["phase"] = "implement".into();
        }
    }
    fs::write(&state, serde_json::to_vec(&blocked)?)?;
    let mut attention = Screen::new(&store, 1072., 736., &out)?;
    attention.shot("blocked")?;
    attention.click("pause")?;
    ensure!(store.read()?.paused, "Cannot pause a blocked queue");
    fs::write(&state, serde_json::to_vec(&blocked)?)?;
    let mut retry = Screen::new(&store, 1072., 736., &out)?;
    retry.click("retry-usage")?;
    let saved = store.read()?;
    ensure!(
        !saved.paused && saved.claude.blocker.is_none(),
        "Retry did not clear a Claude hold"
    );
    // The lease makes this isolated queue look online. No task is dispatched.
    let _lease = shiftkiln::Worker::acquire(store.clone())?;
    let mut live = serde_json::to_value(store.read()?)?;
    let since = now() - 320;
    live["active"] = json!({"id":2,"phase":"implement","since":since,"probing":false,"deadline_at":since + 1800});
    fs::write(&state, serde_json::to_vec(&live)?)?;
    let mut running = Screen::new(&store, 1072., 736., &out)?;
    ensure!(store.read()?.overview(store.online()?, now()).mode == shiftkiln::Mode::Running);
    running.shot("running")?;
    running.click(("task", 2_u64))?;
    running.shot("session")?;
    running.key("escape")?;
    running.click("pause")?;
    running.shot("pausing")?;
    if std::env::args().any(|s| s == "--sweep") {
        sweep(&store, &fixture, &out)?;
    }
    println!("Native task controls verified");
    Ok(())
}

fn verify_pending_inspection(
    store: &Store,
    mixed: &serde_json::Value,
    next: &serde_json::Value,
    out: &Path,
) -> Result<()> {
    // Hold the worker lease ourselves. Only the real window refresh timer runs.
    let idle = Store::open(Some(store.home().join("activity-refresh")))?;
    let _lease = shiftkiln::Worker::acquire(idle.clone())?;
    let mut ui = Screen::open(&idle, 1072., 1200., out, true)?;
    let file = idle.home().join("queue.json");
    let mut state = mixed.clone();
    let refresh = |ui: &mut Screen, state: &serde_json::Value| -> Result<()> {
        fs::write(&file, serde_json::to_vec(state)?)?;
        ui.app.advance_clock(std::time::Duration::from_secs(1));
        ui.draw()
    };
    ui.draw()?;
    refresh(&mut ui, &state)?;
    ui.key("cmd-2")?;
    ui.click(("event", 1_usize))?;
    ui.absent("retry")?;
    ui.insert("Keep this answer.")?;
    ui.require("retry")?;
    ui.click(("event", 3_usize))?;
    ui.require("discard")?;
    state["events"].as_array_mut().unwrap().push(next.clone());
    refresh(&mut ui, &state)?;
    ui.click("discard")?;
    let step = ui.require("activity-selected-step")?;
    let name = step.label().unwrap_or_default();
    ensure!(
        name.contains("#5") && name.contains("Failed · repair requested · 850 ms"),
        "Discard opened the wrong Activity step: {name}"
    );
    ensure!(ui.require(("event", 4_usize))?.expanded() == Some(true));

    // Expiry cancels navigation, including when Discard beats the next tick.
    for before_tick in [false, true] {
        if !before_tick {
            ui.click(("event", 2_usize))?;
            ui.insert("Do not lose this answer.")?;
        } else {
            refresh(&mut ui, &state)?;
        }
        ui.click(("event", 4_usize))?;
        ui.require("discard")?;
        let mut expired = state.clone();
        expired["events"] = json!(vec![next; shiftkiln::HISTORY_LIMIT]);
        if before_tick {
            fs::write(&file, serde_json::to_vec(&expired)?)?;
            ui.click("discard")?;
        } else {
            refresh(&mut ui, &expired)?;
        }
        ui.absent("discard")?;
        ensure!(
            ui.require("retry")?.label() == Some("Send and restart"),
            "An expired attempt discarded the answer"
        );
        ui.insert(" Kept.")?;
    }
    // An unreadable queue cannot verify a pending destination. Both the timer
    // and an immediate Discard must restore the draft and its keyboard focus.
    refresh(&mut ui, &state)?;
    for before_tick in [false, true] {
        ui.click(("event", 4_usize))?;
        ui.require("discard")?;
        fs::write(&file, b"{")?;
        if before_tick {
            ui.click("discard")?;
        } else {
            ui.app.advance_clock(std::time::Duration::from_secs(1));
        }
        ui.absent("discard")?;
        ensure!(ui.require("retry")?.label() == Some("Send and restart"));
        refresh(&mut ui, &state)?;
        ui.insert(" Still here.")?;
    }
    ui.click("retry")?;
    let saved = idle.read()?;
    let note = &saved.task(4)?.guidance;
    ensure!(
        note == "Do not lose this answer. Kept. Kept. Still here. Still here.",
        "Recovery lost the retry note or did not return focus to it: {note:?}"
    );
    Ok(())
}

// Opt-in because capturing every Metal frame is more expensive than dispatch.
fn verify_activity(store: &Store, fixture: &serde_json::Value, out: &Path) -> Result<()> {
    let mut mixed = fixture.clone();
    let events = &fixture["events"];
    // A repair and another task's unreported session finish between quick checks.
    mixed["events"] = json!([events[1], events[2], events[7], events[3]]);
    mixed["events"][2]["at"] = events[2]["at"].clone();
    mixed["events"][0]["seconds"] = 0.into();
    mixed["events"][0]["elapsed_ms"] = 850.into();
    verify_pending_inspection(store, &mixed, &events[4], out)?;
    fs::write(store.home().join("queue.json"), serde_json::to_vec(&mixed)?)?;
    let mut ui = Screen::new(store, 1072., 900., out)?;
    ui.draw()?;
    ui.key("cmd-2")?;
    ui.shot("activity-interleaved")?;
    for (i, (task, outcome)) in [
        ("#5", "Passed on retry"),
        ("#4", "Tokens not reported"),
        ("#5", "7,140 in"),
        ("#5", "Failed · repair requested. 850 ms"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.key("down")?;
        let row = ui.require(("event", i))?;
        let name = row.label().unwrap_or_default();
        ensure!(
            name.contains(task) && name.contains(outcome),
            "Unexpected Activity row {i}: {name}"
        );
    }
    let failed = ("event", 3_usize);
    let before = ui.require(failed)?;
    ui.key("enter")?;
    ensure!(ui.require("back")?.label() == Some("Back to Activity"));
    ensure!(ui.require(failed)?.expanded() == Some(true));
    let step = ui.require("activity-selected-step")?;
    let label = step.label().unwrap_or_default();
    ensure!(
        label.contains("#5") && label.contains("Failed · repair requested · 850 ms"),
        "Wrong failed attempt in detail: {label}"
    );
    ui.key("escape")?;
    let after = ui.require(failed)?;
    ensure!(
        after.expanded() == Some(false)
            && before.label() == after.label()
            && before.bounds() == after.bounds()
    );
    ui.key("up")?;
    ui.key("enter")?;
    ensure!(
        ui.require(("event", 2_usize))?.expanded() == Some(true),
        "Back lost the failed check's keyboard position"
    );
    ui.scroll(-1500.)?;
    ui.click(("event", 0_usize))?;
    let retry = ui.require("activity-selected-step")?;
    let label = retry.label().unwrap_or_default();
    ensure!(
        label.contains("#5") && label.contains("Passed on retry · 24s"),
        "Wrong retry in detail: {label}"
    );
    ui.click("back")?;
    ui.absent("activity-selected-step")?;
    // Keep a specific attempt selected when the history advances during inspection.
    // No live worker. Cmd-R still reads the changed fixture after handling the action.
    let file = store.home().join("queue.json");
    let mut refreshed = Screen::new(store, 1072., 1200., out)?;
    refreshed.draw()?;
    refreshed.key("cmd-2")?;
    refreshed.click(failed)?;
    let failure = refreshed.require("activity-selected-step")?;
    let mut history = mixed["events"].as_array().unwrap().clone();
    history.push(events[4].clone());
    mixed["events"] = json!(history);
    fs::write(&file, serde_json::to_vec(&mixed)?)?;
    refreshed.key("cmd-r")?;
    let current = refreshed.require("activity-selected-step")?;
    refreshed.shot("activity-refreshed")?;
    ensure!(
        failure.label() == current.label(),
        "Refresh changed the inspected step from {:?} to {:?}",
        failure.label(),
        current.label()
    );
    let moved = ("event", 4_usize);
    ensure!(refreshed.require(moved)?.expanded() == Some(true));
    refreshed.key("escape")?;
    refreshed.key("enter")?;
    ensure!(
        refreshed.require(moved)?.expanded() == Some(true),
        "Back lost focus after refresh"
    );
    // Escape itself must pick up a pending append, without Cmd-R or a tick.
    mixed["events"]
        .as_array_mut()
        .unwrap()
        .push(events[4].clone());
    fs::write(&file, serde_json::to_vec(&mixed)?)?;
    refreshed.key("escape")?;
    refreshed.key("enter")?;
    ensure!(
        refreshed.require(("event", 5_usize))?.expanded() == Some(true)
            && refreshed.require("activity-selected-step")?.label() == failure.label(),
        "Escape before refresh reopened a different attempt"
    );
    // Fill the retained log with fresh events. The expired selection must disappear.
    let mut later = Vec::new();
    for i in 0..shiftkiln::HISTORY_LIMIT {
        let mut next = events[4].clone();
        next["at"] = (now() + i as i64).into();
        later.push(next);
    }
    mixed["events"] = json!(later);
    fs::write(&file, serde_json::to_vec(&mixed)?)?;
    refreshed.key("cmd-r")?;
    refreshed.absent("activity-selected-step")?;

    // A single millisecond reading among older seconds-only records.
    let mut long = fixture.clone();
    let mut failure = events[1].clone();
    failure["elapsed_ms"] = 850.into();
    failure["seconds"] = 0.into();
    let mut attempts = vec![failure];
    attempts.extend(vec![events[3].clone(); 31]);
    long["events"] = json!(attempts);
    fs::write(&file, serde_json::to_vec(&long)?)?;
    for (width, height) in [(1280., 790.), (396., 454.), (320., 454.)] {
        let mut history = Screen::new(store, width, height, out)?;
        history.draw()?;
        history.key("cmd-2")?;
        let metrics = if width < 530. {
            "activity-breakdown"
        } else {
            "activity-metrics"
        };
        history.click(metrics)?;
        ensure!(history.require(metrics)?.expanded() == Some(true));
        history.click(metrics)?;
        let oldest = ("event", 31_usize);
        history.absent(oldest)?;
        history.scroll(-10000.)?;
        history.click("more")?;
        history.scroll(-10000.)?;
        let before = history.require(oldest)?;
        history.click(oldest)?;
        let selected = history.require("activity-selected-step")?;
        ensure!(
            selected
                .label()
                .unwrap_or_default()
                .contains("Failed · repair requested · 850 ms")
        );
        history.key("escape")?;
        let restored = history.require(oldest)?;
        ensure!(
            restored.focused() == Some(true) && restored.bounds() == before.bounds(),
            "Lost Activity position at {width}"
        );
        history.key("enter")?;
        ensure!(history.require("activity-selected-step")?.label() == selected.label());
        history.key("escape")?;
    }
    Ok(())
}

// 320 and 390 exercise smaller layouts than the Mac window manager permits.
fn sweep(store: &Store, fixture: &serde_json::Value, out: &Path) -> Result<()> {
    let file = store.home().join("queue.json");
    verify_states(store, fixture, out)?;
    verify_activity(store, fixture, out)?;
    fs::write(&file, serde_json::to_vec(fixture)?)?;
    for width in [320, 390, 396, 675, 768, 919, 920, 1024, 1100, 1280, 1440] {
        let height = match width {
            320..=396 => 454.,
            675..=768 => 620.,
            _ => 790.,
        };
        let mut ui = Screen::new(store, width as f32, height, out)?;
        ui.shot(&format!("queue-{width}"))?;
        fills_window(&mut ui, true)?;
        rows_line_up(&mut ui)?;
        let first = ui.require("question")?.bounds();
        ensure!(
            first.bottom() <= ui.require("main")?.bounds().bottom(),
            "Answer extends outside the scroll viewport at width {width}"
        );
        ui.require("pause")?;
        if [320, 396, 1280].contains(&width) {
            verify_navigation(&mut ui)?;
        }
        ui.require("new-task")?;
        ui.key("down")?;
        ui.key("enter")?;
        ui.shot(&format!("detail-{width}"))?;
        ui.require("back")?;
        if width >= 920 {
            ensure!(ui.require("question")?.selected() == Some(true));
        } else {
            ui.absent("rack")?;
        }
        if [320, 396, 1280].contains(&width) {
            ui.insert("Keep the original order.")?;
            ui.key("cmd-2")?;
            ui.require("stay")?;
            ui.key("cmd-1")?;
            ui.require("stay")?;
            ui.key("escape")?;
            ui.key("escape")?;
            ui.click("discard")?;
        } else {
            ui.key("escape")?;
        }
        let restored = ui.require("question")?;
        ensure!(restored.focused() == Some(true) && restored.bounds() == first);
        if [320, 396, 768, 920, 1280].contains(&width) {
            ui.key("cmd-2")?;
            ui.shot(&format!("activity-{width}"))?;
            fills_window(&mut ui, false)?;
            if width <= 396 {
                let latest = ui.require(("event", 0_usize))?.bounds();
                ensure!(
                    latest.bottom() <= ui.require("main")?.bounds().bottom(),
                    "Activity summary clips the latest step at {width}"
                );
                ensure!(ui.require("activity-breakdown")?.expanded() == Some(false));
                ui.click("activity-breakdown")?;
                ensure!(ui.require("activity-breakdown")?.expanded() == Some(true));
                ui.shot(&format!("activity-breakdown-{width}"))?;
                ui.click("activity-breakdown")?;
                ensure!(ui.require(("event", 0_usize))?.bounds() == latest);
            } else {
                ui.absent("activity-breakdown")?;
            }
            ui.key("cmd-,")?;
            ui.shot(&format!("settings-{width}"))?;
            ui.require("save")?;
            if width == 320 || width == 396 {
                ui.tab_to_setting("End time")?;
                ui.key("cmd-a")?;
                ui.insert("22:00")?; // Same as the start.
                ui.scroll(1950.)?;
                ui.click("save")?;
                ui.shot(&format!("settings-error-{width}"))?;
                let save = ui.require("save")?.bounds();
                ensure!(
                    ui.app.update_window(ui.window, |_, w, _| {
                        test_support::snapshots(w).iter().any(|item| {
                            item.label() == Some("End time")
                                && item.focused() == Some(true)
                                && item.visible()
                                && item.bounds().bottom() < save.top()
                        })
                    })?,
                    "End time did not return to view at {width}"
                );
                ui.key("cmd-a")?;
                ui.insert("07:00")?;
                ui.require("save")?;
            }
            ui.scroll(-1950.)?;
            ui.shot(&format!("schedule-{width}"))?;
            let section = ui.require("settings-repo")?.bounds();
            ui.click("settings-repo")?;
            ui.shot(&format!("repository-{width}"))?;
            ui.require("save")?;
            ui.click("back")?;
            ensure!(
                ui.require("settings-repo")?.bounds() == section,
                "Cancel lost the repository section at {width}"
            );
            if width <= 396 {
                ui.click("settings-repo")?;
                ui.key("cmd-enter")?;
                let alert = ui.require("feedback")?;
                ensure!(
                    alert.role() == Some(gpui::Role::Alert)
                        && ui.require("browse")?.bounds().bottom() <= alert.bounds().top()
                        && alert.bounds().bottom() < ui.require("save")?.bounds().top(),
                    "The folder and its alert should be visible together at {width}"
                );
                ui.shot(&format!("repository-error-{width}"))?;
                ui.insert("/Projects/Orchard/Development/Shared components/experimental-accessibility-and-keyboard-navigation/desktop-client")?;
                ui.absent("dismiss")?;
                ui.shot(&format!("repository-path-{width}"))?;
                ui.click("back")?;
                ui.click("discard")?;
                ui.require("settings-repo")?;
            }
            ui.click("settings-repo")?;
            ui.key("cmd-,")?;
            ui.require("settings-repo")?;
            ui.key("escape")?;
            ensure!(
                ui.require("activity")?.checked() == Some(true),
                "Settings was stacked twice"
            );
            ui.require(("event", 0_usize))?;
            ui.key("cmd-n")?;
            ui.shot(&format!("task-{width}"))?;
            ui.key("cmd-enter")?;
            ui.shot(&format!("error-{width}"))?;
            ui.require("save")?;
            ui.require("dismiss")?;
            if width <= 396 {
                ui.key("a")?;
                store.set_implementer(Provider::Codex)?;
                ui.key("cmd-enter")?;
                ui.shot(&format!("recipient-{width}"))?;
                ensure!(
                    ui.require("save")?.disabled() == Some(true),
                    "Stale recipient enabled"
                );
                ui.click("adopt-implementer")?;
                ui.require("save")?;
                ui.click("back")?;
                ui.click("discard")?;
                store.set_implementer(Provider::Claude)?;
                ensure!(
                    store.read()?.tasks.len() == 5,
                    "Draft escaped the recipient check"
                );
            }
        }
    }
    let mut long = fixture.clone();
    let path = format!("/sample/{}", "checkout-without-breaks".repeat(6));
    long["projects"][0]["root"] = path.clone().into();
    long["tasks"][0]["project"]["root"] = path.into();
    long["tasks"][0]["title"]="Plan an exceptionally long repository migration without losing local changes, user-owned edits or cached credentials".into();
    long["tasks"][1]["after"] = 1.into();
    long["tasks"][3]["blocker"]["reason"] =
        format!("Can I use this example? {}", "component".repeat(20)).into();
    long["claude"]["usage"]["windows"] = json!([
        {"name":"5h","used":100,"resets_at":now()-60},
        {"name":"7d","used":100,"resets_at":now()+4800},
        {"name":"Sonnet 7d","used":94,"resets_at":null}
    ]);
    long["usage"]["windows"] = json!([{"name":"5h","used":100,"resets_at":null},{"name":"7d","used":100,"resets_at":null}]);
    long["events"][0]["tokens"] = json!({"input":75_486_259_111_u64,"output":12345678});
    for i in 2..=10 {
        let mut project = long["projects"][0].clone();
        project["root"] = format!("/sample/library-{i}").into();
        long["projects"].as_array_mut().unwrap().push(project);
    }
    for i in 6..=52 {
        let mut task = long["tasks"][2].clone();
        task["id"] = i.into();
        task["title"] = format!("Inspect batch {i}").into();
        long["tasks"].as_array_mut().unwrap().push(task);
    }
    fs::write(&file, serde_json::to_vec(&long)?)?;
    for width in [320, 396, 840, 1072] {
        let mut ui = Screen::new(store, width as f32, 682., out)?;
        ui.shot(&format!("stress-{width}"))?;
        fills_window(&mut ui, true)?;
        rows_line_up(&mut ui)?;
        ui.click("usage-claude")?;
        ui.shot(&format!("resets-{width}"))?;
        ui.key("escape")?;
        ui.click("question")?;
        ui.shot(&format!("question-{width}"))?;
        ui.key("escape")?;
        ui.click(("task", 2_u64))?;
        ui.shot(&format!("dependency-{width}"))?;
        ui.click("parent")?;
        ui.shot(&format!("parent-{width}"))?;
        ui.key("escape")?;
        ui.require("parent")?;
        ui.key("escape")?;
        ui.require("new-task")?;
        ui.key("cmd-n")?;
        ui.click("repositories")?;
        ui.shot(&format!("projects-{width}"))?;
        ui.key("escape")?;
        ui.require("save")?;
        ui.key("escape")?;
        ui.key("cmd-2")?;
        ui.shot(&format!("tokens-{width}"))?;
    }
    let mut ui = Screen::new(store, 1024., 660., out)?;
    ui.draw()?;
    ui.scroll(-5000.)?;
    ui.click("more")?;
    ui.scroll(-5000.)?;
    let before = ui.require(("task", 52_u64))?.bounds();
    ui.click(("task", 52_u64))?;
    ui.shot("deep-detail")?;
    ui.require(("task", 52_u64))?;
    ui.click(("task", 51_u64))?;
    ensure!(
        ui.require(("task", 51_u64))?.expanded() == Some(true),
        "Selected task missing detail state"
    );
    ui.key("escape")?;
    ensure!(
        ui.require(("task", 51_u64))?.expanded() == Some(false),
        "Escape must reach the source list after inspecting a sibling"
    );
    ui.absent("back")?;
    let after = ui.require(("task", 52_u64))?.bounds();
    ensure!(
        before == after,
        "Back lost pagination or position: {before:?} vs {after:?}"
    );
    ui.shot("deep-return")?;
    Ok(())
}

// The caller holds the synthetic queue's worker lease without running it.
fn verify_states(store: &Store, fixture: &serde_json::Value, out: &Path) -> Result<()> {
    let render = |data: &serde_json::Value, mode: shiftkiln::Mode, name: &str| -> Result<Screen> {
        fs::write(store.home().join("queue.json"), serde_json::to_vec(data)?)?;
        ensure!(
            store.read()?.overview(store.online()?, now()).mode == mode,
            "Wrong worker mode for {name}"
        );
        let mut ui = Screen::new(store, 1072., 736., out)?;
        ui.shot(name)?;
        Ok(ui)
    };
    use shiftkiln::Mode;
    let mut sample = fixture.clone();
    sample["paused"] = false.into();
    sample["schedule"] = serde_json::Value::Null;
    render(&sample, Mode::Ready, "ready")?;
    let clock = |hours: i64| {
        jiff::Timestamp::from_second(now() + hours * 3600)
            .unwrap()
            .to_zoned(jiff::tz::TimeZone::system())
            .strftime("%H:%M")
            .to_string()
    };
    sample["schedule"] = json!({"start":clock(6),"end":clock(9)});
    render(&sample, Mode::Scheduled, "scheduled")?;
    sample["schedule"] = serde_json::Value::Null;
    sample["tasks"][0]["phase"] = "implement".into();
    sample["active"] = json!({"id":1,"phase":"implement","since":now()-25,"probing":true});
    let mut preflight = render(&sample, Mode::Running, "preflight")?;
    preflight.click("usage-claude")?;
    ensure!(preflight.require("refresh-claude")?.disabled() == Some(true));
    press_brick(&mut preflight, "refresh-claude", "brick-busy")?;
    ensure!(preflight.require("refresh-claude")?.disabled() == Some(true));
    sample["active"]["probing"] = false.into();
    sample["active"]["deadline_at"] = (now() + 170).into();
    render(&sample, Mode::Running, "deadline")?;
    let mut pair = sample.clone();
    pair["parallel"] = true.into();
    pair["tasks"][1]["phase"] = "check".into();
    pair["tasks"][1]["status"] = "queued".into();
    pair["tasks"][1]["after"] = serde_json::Value::Null;
    pair["second"] = json!({"id":2,"phase":"check","since":now()-16,"probing":false});
    render(&pair, Mode::Running, "parallel")?;
    let mut delayed = pair.clone();
    let mut client = pair["projects"][0].clone();
    client["root"] = "/sample/client/api".into();
    let mut server = client.clone();
    server["root"] = "/sample/server/api".into();
    delayed["projects"] = json!([pair["projects"][0], client, server]);
    delayed["tasks"][0]["project"] = client.clone();
    delayed["tasks"][1]["project"] = server;
    delayed["tasks"][3]["project"] = client.clone();
    delayed["tasks"][4]["project"] = client;
    delayed["claude"]["usage"]["windows"][0]["used"] = 95.into();
    delayed["tasks"][4]["status"] = "queued".into();
    delayed["tasks"][4]["after"] = 4.into();
    let file = store.home().join("queue.json");
    fs::write(&file, serde_json::to_vec(&delayed)?)?;
    {
        let mut narrow = Screen::new(store, 320., 454., out)?;
        narrow.shot("parallel-wait-320")?;
        narrow.reach("show-queue-row")?;
        narrow.click("show-queue-row")?;
        narrow.require(("task", 3_u64))?;
    }
    let mut compact = Screen::new(store, 396., 454., out)?;
    compact.shot("parallel-wait")?;
    let worker = compact.require("worker")?;
    let summary = worker.label().unwrap_or_default();
    ensure!(
        summary.contains("#1 Implement · client/api")
            && summary.contains("#2 Full check · server/api"),
        "Ambiguous running projects: {summary}"
    );
    ensure!(
        compact
            .require("show-queue-row")?
            .label()
            .unwrap_or_default()
            .contains("#3 waiting · Claude usage limit")
    );
    compact.click("show-queue-row")?;
    compact.require(("task", 3_u64))?;
    compact.key("enter")?;
    compact.require("back")?;
    compact.key("escape")?;
    compact.reach("question")?;
    ensure!(
        compact
            .require("question")?
            .label()
            .unwrap_or_default()
            .contains("client/api")
    );
    compact.reach("held")?;
    compact.click("held")?;
    compact.reach(("task", 4_u64))?;
    let held = compact.require(("task", 4_u64))?;
    ensure!(held.label().unwrap_or_default().contains("client/api"));
    let before = held.bounds();
    compact.click(("task", 4_u64))?;
    compact.require("back")?;
    delayed["claude"]["usage"] = pair["claude"]["usage"].clone();
    fs::write(&file, serde_json::to_vec(&delayed)?)?;
    compact.key("escape")?;
    ensure!(compact.require(("task", 4_u64))?.bounds() == before);
    compact.key("enter")?;
    compact.require("back")?;
    compact.key("escape")?;
    compact.reach("current")?;
    compact.click("current")?;
    compact.reach("show-queue-row")?;
    ensure!(
        compact
            .require("show-queue-row")?
            .label()
            .unwrap_or_default()
            .contains("#5 waiting · After #4 (held)"),
        "The shortcut must follow the remaining dependency after capacity returns"
    );
    for (id, expected) in [
        (1_u64, "Running. client/api. Implement"),
        (2, "Running. server/api. Full check"),
        (3, "Queued. orchard. Claude"),
        (5, "After #4 (held)"),
    ] {
        compact.reach(("task", id))?;
        let row = compact.require(("task", id))?;
        ensure!(
            row.label().unwrap_or_default().contains(expected),
            "Unexpected queue row {id}: {:?}",
            row.label()
        );
    }
    pair["paused"] = true.into();
    render(&pair, Mode::Pausing, "parallel-pausing")?;
    sample["active"] = serde_json::Value::Null;
    sample["claude"]["usage"]["windows"][0] = json!({"name":"5h","used":95,"resets_at":null});
    render(&sample, Mode::Blocked, "missing-reset")?.require("remeasure")?;
    sample["tasks"] = json!([fixture["tasks"][3]]);
    render(&sample, Mode::Attention, "needs-input")?.require("question")?;
    sample["tasks"][0]["blocker"] =
        json!({"provider":"claude","reason":"QUESTION: Which view should appear first?"});
    fs::write(
        store.home().join("queue.json"),
        serde_json::to_vec(&sample)?,
    )?;
    let mut question = Screen::new(store, 1072., 736., out)?;
    question.click("question")?;
    question.insert("   ")?;
    question.absent("retry")?;
    let held_question = store.read()?;
    let unanswered = held_question.task(4)?;
    ensure!(
        unanswered.needs_input()
            && unanswered.phase == shiftkiln::Phase::Implement
            && unanswered.guidance.is_empty()
            && unanswered.previous_question.is_none(),
        "Whitespace cleared a pending question"
    );
    sample["tasks"][0]["blocker"] = serde_json::Value::Null;
    sample["tasks"][0]["phase"] = "check".into();
    sample["tasks"][0]["base"] = "deadbeef".into();
    sample["tasks"][0]["note"] =
        "The full check failed again. Inspect the output and retry when ready.".into();
    sample["tasks"][0]["local_failure"] =
        "Expected an empty collection after the second search.".into();
    let mut held = render(&sample, Mode::Attention, "check-failed")?;
    held.require("attention")?;
    held.key("down")?;
    held.key("enter")?;
    held.require("retry")?;
    held.key("escape")?;
    held.click("attention")?;
    held.shot("repair")?;
    held.require("retry")?;
    held.require("files")?;
    held.require("copy")?;
    ensure!(
        held.require("retry")?.label() == Some("Retry full check"),
        "Wrong failed check recovery"
    );
    held.absent("check-edits")?;
    for width in [320., 396.] {
        let mut narrow = Screen::new(store, width, 454., out)?;
        narrow.click("attention")?;
        narrow.shot(&format!("check-recovery-{width}"))?;
        ensure!(
            narrow.require("retry")?.bounds().bottom() <= px(454.),
            "Check retry clipped at {width}"
        );
    }
    held.click("retry")?;
    let queued = store.read()?;
    let task = queued.task(4)?;
    ensure!(
        task.status == shiftkiln::Status::Queued
            && task.phase == shiftkiln::Phase::Check
            && task.base == "deadbeef"
            && !task.local_failure.is_empty(),
        "Retry lost the failed check or its output"
    );

    sample["tasks"][0]["phase"] = "implement".into();
    sample["tasks"][0]["blocker"] =
        json!({"provider":"claude","reason":"TECHNICAL: Cannot run tests.\nShould I skip checks?"});
    let mut technical = render(&sample, Mode::Attention, "technical-held")?;
    technical.absent("question")?;
    technical.click("attention")?;
    technical.absent("check-edits")?;
    technical.click("retry-note")?;
    technical.insert("Use the project tools.")?;
    ensure!(
        technical.require("retry")?.label() == Some("Restart with note"),
        "Technical note must restart implementation"
    );

    let task = &mut sample["tasks"][0];
    task["blocker"] = serde_json::Value::Null;
    task["revised"] = true.into();
    task["feedback"] = "Keep the empty collection.".into();
    task["note"] = "Revision limit reached. Keep the empty collection.".into();
    sample["events"] = json!([{"id":4,"at":now(),"phase":"check","seconds":2,
        "outcome":"revision_limit","message":"Revision limit reached. Keep the empty collection."}]);
    let mut limit = render(&sample, Mode::Attention, "revision-held")?;
    limit.click("attention")?;
    limit.shot("revision-recovery")?;
    limit.absent("check-edits")?;
    ensure!(
        limit.require("retry")?.label() == Some("Retry implementation"),
        "Revision retry mislabels its next step"
    );
    limit.click("retry")?;
    let queued = store.read()?;
    let task = queued.task(4)?;
    ensure!(
        task.status == shiftkiln::Status::Queued
            && task.phase == shiftkiln::Phase::Implement
            && task.feedback == "Keep the empty collection."
            && task.guidance.is_empty(),
        "Blank revision retry lost findings"
    );

    // The prompt counts characters, not bytes. Keep the full stored review.
    for length in [2400, 2401] {
        let feedback: String = "é x ".chars().cycle().take(length).collect();
        sample["tasks"][0]["feedback"] = feedback.clone().into();
        sample["tasks"][0]["note"] = format!("Revision limit reached. {feedback}").into();
        sample["events"][0]["phase"] = "review".into();
        sample["events"][0]["message"] = sample["tasks"][0]["note"].clone();
        fs::write(
            store.home().join("queue.json"),
            serde_json::to_vec(&sample)?,
        )?;
        let mut review = Screen::new(store, 1072., 736., out)?;
        review.click("attention")?;
        for note_open in [false, true] {
            if note_open {
                review.click("retry-note")?;
            }
            let guidance = review.require("revision-guidance")?;
            ensure!(
                guidance.label().is_some_and(|text| !text.is_empty()
                    && text.contains("only the first 2,400 characters") == (length > 2400)),
                "Incorrect retry scope at {length} characters"
            );
        }
        review.click("retry")?;
        ensure!(
            store.read()?.task(4)?.feedback == feedback,
            "Retry truncated the stored review"
        );
    }
    sample["tasks"] = json!([]);
    sample["events"] = json!([]);
    render(&sample, Mode::Idle, "idle")?;
    Ok(())
}

// This separate fixture has a genuine Git result. Try launches /bin/pwd
// inside it so the native process path is exercised without user programs.
fn verify_review(root: &Path, out: &Path) -> Result<()> {
    use shiftkiln::{HumanStatus, Phase, Status, Submission};
    let git = |dir: &Path, args: &[&str]| -> Result<String> {
        let result = Command::new("git")
            .current_dir(dir)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@localhost",
            ])
            .args(args)
            .output()?;
        ensure!(result.status.success(), "Git failed in review fixture");
        Ok(String::from_utf8(result.stdout)?.trim().to_owned())
    };
    let project = root.join("Paperfold");
    let repo = project.as_path();
    fs::create_dir_all(repo.join("Paperfold.xcodeproj"))?;
    fs::write(
        repo.join("Paperfold.xcodeproj/project.pbxproj"),
        "Only a fixture",
    )?;
    git(repo, &["init", "-q", "-b", "main"])?;
    git(repo, &["add", "."])?;
    git(repo, &["commit", "-qm", "Initial fixture"])?;
    let store = Store::open(Some(root.join("review-queue")))?;
    store.register(repo, "./scripts/check", None)?;
    store.set_implementer(Provider::Claude)?;
    let title = "Keep the ruler on the crease";
    store.submit(Submission {
        title,
        prompt: title,
        steps: &[
            "Drag the ruler onto the crease → it snaps into place.".into(),
            "Rotate the paper → both ends stay on the crease.".into(),
        ],
        acceptance: Some("The ruler stays aligned while the paper rotates."),
        ..Default::default()
    })?;
    let dir = store.worktree(1);
    fs::create_dir_all(dir.parent().unwrap())?;
    git(
        repo,
        &[
            "worktree",
            "add",
            "-b",
            "shiftkiln/task-1",
            dir.to_str().unwrap(),
        ],
    )?;
    let mut fixture = store.read()?;
    let t = &mut fixture.tasks[0];
    t.base = git(&dir, &["rev-parse", "HEAD"])?;
    fs::write(dir.join("ruler.txt"), "Example result")?;
    git(&dir, &["add", "ruler.txt"])?;
    git(&dir, &["commit", "-qm", title])?;
    t.tree = git(&dir, &["rev-parse", "HEAD^{tree}"])?;
    t.commit = Some(git(&dir, &["rev-parse", "HEAD"])?);
    t.status = Status::Done;
    t.phase = Phase::Commit;
    t.review =
        "The alignment checks passed.\nVERIFY: Rotate the paper while holding the ruler.".into();
    t.attempts = 1;
    t.verification.attempt = 1;
    t.verification.tree = t.tree.clone();
    t.verification.full_ms = Some(8200);
    t.verification.reviewed = true;
    let folder = store.logs(1).join("proof-example");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("ruler.txt"), "Synthetic check output")?;
    t.verification
        .recent
        .push(serde_json::from_value(serde_json::json!({
            "phase":"check", "attempt":1, "tree":t.tree, "elapsed_ms":8200,
            "at":now(), "exit":0, "files":1, "proof":"proof-example"
        }))?);
    let path = store.home().join("queue.json");
    fs::write(&path, serde_json::to_vec(&fixture)?)?;
    let mut ui = Screen::new(&store, 1100., 808., out)?;
    ui.click("held")?;
    ui.click(("task", 1_u64))?;
    ui.reach(("proof", 0_usize))?;
    ui.shot("verification")?;
    ui.reach("defer-review")?;
    ui.click("defer-review")?;
    ensure!(store.read()?.task(1)?.human.deferred);
    ui.key("escape")?;
    ui.require("toggle-later")?;
    ui.absent(("task", 1_u64))?;
    ui.click("toggle-later")?;
    ui.click(("task", 1_u64))?;
    ui.reach("defer-review")?;
    ui.click("defer-review")?;
    ensure!(!store.read()?.task(1)?.human.deferred);
    ui.key("escape")?;
    ui.click("finished")?;
    ui.click(("task", 1_u64))?;
    ui.click("setup-try")?;
    ui.absent("clear-command")?;
    ui.reach("example-ios")?;
    ui.click("example-ios")?;
    ui.shot("try-setup")?;
    ui.key("cmd-enter")?;
    let trial_state = store.read()?;
    ensure!(
        trial_state.projects[0].try_command.as_deref() == Some("try-ios Paperfold \"iPhone 17\"")
    );
    ui.shot("try")?;
    let log = store.logs(1).join("try.log");
    ui.click("edit-try")?;
    ui.scroll(-2000.)?;
    ui.click("example-web")?;
    ui.key("cmd-z")?;
    ui.key("escape")?; // Undo restored the saved command, so no discard prompt.
    ui.click("edit-try")?;
    ui.absent("example-ios")?;
    ui.key("tab")?; // Clear command
    ui.key("tab")?; // Static page
    ui.key("enter")?;
    ui.insert(" preview.html")?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.projects[0].try_command.as_deref() == Some("open index.html preview.html")
    );
    ui.click("edit-try")?;
    ui.insert(" |")?;
    ui.key("cmd-enter")?;
    ui.require("dismiss")?;
    ensure!(
        store.read()?.projects[0].try_command.as_deref() == Some("open index.html preview.html")
    );
    ui.click("clear-command")?;
    ui.absent("clear-command")?;
    ui.key("cmd-enter")?;
    ensure!(store.read()?.projects[0].try_command.is_none());
    ui.absent("stop-try")?;
    ensure!(!log.exists(), "Try setup launched a command");
    ui.click("setup-try")?;
    ui.key("cmd-a")?;
    ui.insert("/bin/pwd")?;
    ui.key("cmd-enter")?;
    ensure!(store.read()?.projects[0].try_command.as_deref() == Some("/bin/pwd"));
    ui.require("try")?;
    ui.click("try")?;
    for _ in 0..250 {
        ui.draw()?;
        if log.is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    ensure!(fs::read_to_string(log)?.trim() == dir.to_string_lossy());
    ui.draw()?;
    ui.click("edit-try")?;
    ui.click("example-ios")?;
    ui.key("cmd-enter")?;
    ensure!(ui.require("accept")?.disabled() == Some(true));
    ui.click(("guide-step", 1_u64))?;
    ensure!(ui.require(("guide-step", 1_u64))?.checked() == Some(true));
    ui.click("save-guide")?;
    ui.click("report")?;
    // Empty feedback must leave the description ready for keyboard recovery.
    ui.click("save")?;
    ensure!(store.read()?.task(1)?.human.status() == HumanStatus::Pending);
    ui.insert("The left end slips as soon as I rotate the paper.")?;
    ui.reach(("failed-step", 1_u64))?;
    ui.click(("failed-step", 1_u64))?;
    ensure!(ui.require(("failed-step", 1_u64))?.checked() == Some(true));
    ui.reach(("failed-step", 2_u64))?;
    ui.click(("failed-step", 2_u64))?;
    ui.shot("report")?;
    // HeadlessAppContext uses an in-memory test clipboard, never the Mac's.
    let png = fs::read(out.join("try.png"))?;
    let screen = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.clone());
    ui.app
        .update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_image(&screen)));
    ui.reach("paste-screenshot")?;
    ui.click("paste-screenshot")?;
    ui.reach("clear-screenshot")?;
    ui.require("clear-screenshot")?;
    ui.click("clear-screenshot")?;
    ui.absent("clear-screenshot")?;
    ui.reach("paste-screenshot")?;
    ui.click("paste-screenshot")?;
    ui.shot("report-attached")?;
    ui.key("escape")?;
    ui.require("stay")?;
    ui.click("stay")?;
    ui.key("cmd-enter")?;
    let draft = store.read()?;
    ensure!(draft.tasks.len() == 1 && draft.task(1)?.human.status() == HumanStatus::Draft);
    ensure!(draft.task(1)?.fix_preview()?.failed_step == 2);
    ensure!(fs::read(store.screenshot(draft.task(1)?).unwrap())? == png);
    ui.shot("fix-preview")?;
    ui.key("cmd-enter")?;
    ensure!(store.read()?.tasks.len() == 1, "Shortcut queued a draft");
    // The discard step replaces sharing. Escape keeps the private copy.
    ui.reach("discard-fix")?;
    ui.click("discard-fix")?;
    ui.absent("queue-fix")?;
    ui.reach("keep-fix")?;
    ensure!(ui.require("keep-fix")?.focused() == Some(true));
    ui.key("escape")?;
    ui.reach("discard-fix")?;
    ensure!(ui.require("discard-fix")?.focused() == Some(true));
    let retained = store.read()?;
    ensure!(
        retained.tasks.len() == 1
            && retained.task(1)?.human.revision == draft.task(1)?.human.revision
    );
    ensure!(fs::read(store.screenshot(retained.task(1)?).unwrap())? == png);
    ui.reach("queue-fix")?;
    ui.shot("confirm-fix")?;
    // The person read a Claude draft. A concurrent CLI edit cannot silently
    // send it to another implementer, even before the next desktop tick.
    store.set_implementer(Provider::Codex)?;
    ui.click("queue-fix")?;
    ensure!(store.read()?.tasks.len() == 1);
    ui.reach("queue-fix")?;
    ensure!(ui.require("queue-fix")?.disabled() == Some(true));
    ui.shot("fix-provider-changed")?;
    // Recover from the changed destination and remove the private copy.
    ui.reach("edit-draft")?;
    ui.click("edit-draft")?;
    ui.reach("clear-screenshot")?;
    ui.click("clear-screenshot")?;
    ui.absent("clear-screenshot")?;
    ensure!(store.read()?.task(1)?.human.has_screenshot());
    ui.key("cmd-enter")?;
    let revised = store.read()?;
    let preview = revised.task(1)?.fix_preview()?;
    ensure!(revised.tasks.len() == 1 && !preview.has_screenshot);
    ensure!(preview.implementer == Provider::Codex && preview.failed_step == 2);
    ensure!(preview.prompt == draft.task(1)?.fix_preview()?.prompt);
    ui.absent("show-image")?;

    // Keep the confirmation check below meaningful with a local image present.
    ui.reach("edit-draft")?;
    ui.click("edit-draft")?;
    ui.reach("paste-screenshot")?;
    ui.click("paste-screenshot")?;
    ui.click("save")?;
    ensure!(store.read()?.task(1)?.human.has_screenshot());
    ui.reach("queue-fix")?;
    ui.click("queue-fix")?;
    let confirmed = store.read()?;
    ensure!(confirmed.task(2)?.implementer == Provider::Codex);
    ensure!(confirmed.tasks.len() == 2 && confirmed.paused && confirmed.task(2)?.after == Some(1));
    ensure!(confirmed.task(1)?.human.fix_id == Some(2));
    ensure!(!confirmed.task(2)?.human.has_screenshot());
    ui.shot("fix-queued")?;
    ui.key("cmd-n")?;
    ui.insert("Keep measurements visible")?;
    ui.reach("guide-options")?;
    ui.click("guide-options")?;
    ui.reach(("reuse-guide", 1_u64))?;
    ui.click(("reuse-guide", 1_u64))?;
    ui.shot("reuse-guide")?;
    ui.key("cmd-enter")?;
    ensure!(store.read()?.task(3)?.steps == trial_state.task(1)?.steps);
    // A process failure must leave approval pending with a local log.
    let mut failed = trial_state.clone();
    failed.projects[0].try_command = Some("false".into());
    fs::write(&path, serde_json::to_vec(&failed)?)?;
    let mut failure = Screen::new(&store, 1072., 736., out)?;
    failure.click("finished")?;
    failure.click(("task", 1_u64))?;
    failure.click("try")?;
    failure.wait_for("dismiss", true)?;
    failure.require("dismiss")?;
    failure.require("show-try-log")?;
    failure.shot("try-failure")?;
    ensure!(store.read()?.task(1)?.human.status() == HumanStatus::Pending);
    failure.reach("edit-try")?;
    failure.click("edit-try")?;
    failure.reach("example-rust")?;
    failure.click("example-rust")?;
    failure.key("cmd-z")?;
    failure.key("escape")?;
    ensure!(failure.require("edit-try")?.focused() == Some(true));
    ensure!(store.read()?.projects[0].try_command.as_deref() == Some("false"));
    // Stop a foreground process from another screen.
    failed.projects[0].try_command = Some("sleep 20".into());
    fs::write(&path, serde_json::to_vec(&failed)?)?;
    let mut serving = Screen::new(&store, 920., 666., out)?;
    serving.click("finished")?;
    serving.click(("task", 1_u64))?;
    serving.click("try")?;
    serving.key("cmd-2")?;
    serving.require("stop-try")?;
    serving.click("stop-try")?;
    serving.wait_for("stop-try", false)?;
    serving.absent("stop-try")?;
    ensure!(store.read()?.projects[0].try_command.as_deref() == Some("sleep 20"));
    for width in [320, 396, 920, 1280] {
        fs::write(&path, serde_json::to_vec(&trial_state)?)?;
        let mut small = Screen::new(
            &store,
            width as f32,
            if width < 600 { 454. } else { 790. },
            out,
        )?;
        small.reach("finished")?;
        small.click("finished")?;
        small.reach(("task", 1_u64))?;
        small.click(("task", 1_u64))?;
        small.shot(&format!("try-{width}"))?;
        small.require("try")?;
        if width <= 396 {
            small.click("edit-try")?;
            small.scroll(-2000.)?;
            small.click("example-rust")?;
            small.insert(" -- --preview fixtures/long-project-name/preview-document.txt")?;
            small.shot(&format!("try-setup-{width}"))?;
            small.require("clear-command")?;
            small.key("escape")?;
            small.key("cmd-enter")?;
            small.click("discard")?;
            small.click("edit-try")?;
            small.key("cmd-enter")?;
            ensure!(store.read()?.projects[0].try_command == trial_state.projects[0].try_command);
            small.absent("stop-try")?;
        }
        for n in 1..=2_u64 {
            small.reach(("guide-step", n))?;
            small.click(("guide-step", n))?;
        }
        small.reach("accept")?;
        small.click("accept")?;
        ensure!(store.read()?.task(1)?.human.status() == HumanStatus::Accepted);
        small.shot(&format!("accepted-{width}"))?;
        small.reach("restart")?;
        small.click("restart")?;
        small.reach("report")?;
        small.click("report")?;
        small.insert("The ruler slips.")?;
        if width >= 920 {
            let selected = small.require(("task", 1_u64))?;
            ensure!(selected.selected() == Some(true));
            ensure!(
                small.require("save")?.bounds().left() >= small.require("rack")?.bounds().right()
            );
            small.click(("task", 1_u64))?;
            small.click("stay")?;
            small.insert(" Keep it aligned.")?;
        } else {
            small.absent("rack")?;
        }
        small.shot(&format!("report-{width}"))?;
        small.click("save")?;
        let preview = store.read()?;
        let expected = if width >= 920 {
            "The ruler slips. Keep it aligned."
        } else {
            "The ruler slips."
        };
        ensure!(
            preview.tasks.len() == 1
                && preview
                    .task(1)?
                    .human
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.note == expected),
            "Feedback did not preserve the draft on the original task at {width}"
        );
        small.shot(&format!("fix-preview-{width}"))?;
        small.reach("edit-draft")?;
        small.click("edit-draft")?;
        small.key("escape")?;
        small.reach("edit-draft")?;
        ensure!(small.require("edit-draft")?.focused() == Some(true));
        small.reach("keep-private")?;
        small.click("keep-private")?;
        small.reach(("task", 1_u64))?;
        small.click(("task", 1_u64))?;
        ensure!(store.read()?.task(1)?.fix_preview()?.revision == preview.task(1)?.human.revision);
        small.reach("discard-fix")?;
        small.click("discard-fix")?;
        if width == 1280 {
            // A refresh during confirmation must not retarget Delete to a newer draft.
            let original = preview.task(1)?;
            store.record(
                original,
                shiftkiln::ReviewEdit::Draft {
                    step: 1,
                    note: "Replacement note".into(),
                    screenshot: shiftkiln::Screenshot::Keep,
                },
            )?;
            small.key("cmd-enter")?;
            small.absent("confirm-discard-fix")?;
            ensure!(
                store
                    .read()?
                    .task(1)?
                    .human
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.note == "Replacement note")
            );
            small.reach("discard-fix")?;
            small.click("discard-fix")?;
        }
        small.reach("confirm-discard-fix")?;
        small.click("confirm-discard-fix")?;
        ensure!(store.read()?.task(1)?.human.status() == HumanStatus::Pending);
    }
    Ok(())
}

fn verify_factory(root: &Path, repo: &Path, out: &Path) -> Result<()> {
    let store = Store::open(Some(root.join("factory-queue")))?;
    store.register(repo, "./scripts/check", None)?;
    store.set_implementer(Provider::Claude)?;
    let dir = repo.join(".shiftkiln");
    shiftkiln::Factory::init("demo/orchard", &dir)?;
    let yaml = dir.join("factory.yaml");
    let flow=fs::read_to_string(&yaml)?.replace("    to: implement","    to:\n      - {stage: edit, when: route is design}\n      - {stage: implement, when: otherwise}");
    fs::write(
        &yaml,
        format!(
            "{flow}{}",
            r#"    edit:
      worker: builder
      prompt: Check the composition at compact widths.
      to: examine
    examine:
      worker: reviewer
      prompt: Check the keyboard path and hit targets.
      gates:
        accept:
          prompt: Try this layout before other tasks use it.
          outputs: accepted
      to: end
"#
        ),
    )?;
    let sha = Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "HEAD"])
        .output()?;
    ensure!(sha.status.success());
    let suite = dir.join("benchmarks/layout");
    fs::create_dir_all(suite.join("tasks"))?;
    fs::write(
        suite.join("suite.yaml"),
        "name: Layout regressions\nscopeMode: task\ntasks: [filter]\n",
    )?;
    fs::write(
        suite.join("tasks/filter.yaml"),
        format!(
            "title: Keep filters reachable\nprompt: Test orchard filters.\nsuccessCriteria: Reopening keeps the selection.\nstartingRepoRefs:\n  - github.com:demo/orchard@{}\n",
            String::from_utf8(sha.stdout)?.trim()
        ),
    )?;
    let mut ui = Screen::new(&store, 1040., 950., out)?;
    ui.click("settings")?;
    ui.scroll(-1500.)?;
    ui.click(("factory", 0usize))?;
    ui.shot("factory-preview")?;
    ui.absent("queue-replay")?;
    ui.click(("inspect-route", 0usize))?;
    ui.key("escape")?;
    ui.absent("queue-replay")?;
    ensure!(store.read()?.factories.is_empty());
    let original = fs::read_to_string(&yaml)?;
    let edited = original.replace("Check the composition", "Check spacing");
    fs::write(&yaml, &edited)?;
    ui.reach("import-factory")?;
    ui.click("import-factory")?;
    ensure!(
        store.read()?.factories.is_empty(),
        "Applied unreviewed edits"
    );
    fs::write(&yaml, &original)?;
    ui.click("reload-factory")?;
    ui.reach("import-factory")?;
    ui.click("import-factory")?;
    ensure!(store.read()?.factories.len() == 1 && store.read()?.paused);
    ui.shot("factory")?;
    let active = store.factory(repo)?.fingerprint;
    fs::write(&yaml, &edited)?;
    ui.click("reload-factory")?;
    ui.shot("factory-local-edits")?;
    ui.absent("disable-factory")?;
    ui.click(("inspect-route", 1usize))?;
    ui.key("escape")?;
    ui.click("switch-factory")?;
    ui.reach(("plan-replay", 0usize))?;
    ui.click(("plan-replay", 0usize))?;
    ui.reach("cancel-replay")?;
    ui.click("cancel-replay")?;
    ui.absent("queue-replay")?;
    ensure!(store.read()?.tasks.is_empty() && store.factory(repo)?.fingerprint == active);
    ui.reach(("plan-replay", 0usize))?;
    ensure!(ui.require(("plan-replay", 0usize))?.focused() == Some(true));
    ui.reach("switch-factory")?;
    ui.click("switch-factory")?;
    fs::remove_file(&yaml)?;
    ui.click("reload-factory")?;
    ui.shot("factory-missing")?;
    ui.absent("import-factory")?;
    ui.absent("switch-factory")?;
    ensure!(store.factory(repo)?.fingerprint == active);
    fs::write(&yaml, &original)?;
    ui.click("reload-factory")?;
    ui.reach(("plan-replay", 0usize))?;
    ui.click(("plan-replay", 0usize))?;
    ensure!(store.read()?.tasks.is_empty());
    ui.shot("factory-replay")?;
    // A competing recipient change rejects submission and keeps the preview open.
    ui.reach("queue-replay")?;
    store.set_implementer(Provider::Codex)?;
    ui.click("queue-replay")?;
    ui.reach("queue-replay")?;
    ensure!(ui.require("queue-replay")?.disabled() == Some(true));
    ensure!(store.read()?.tasks.is_empty());
    store.set_implementer(Provider::Claude)?;
    ui.key("escape")?;
    ensure!(store.read()?.tasks.is_empty() && store.factory(repo)?.fingerprint == active);
    ui.reach(("plan-replay", 0usize))?;
    ui.click(("plan-replay", 0usize))?;
    ui.reach("queue-replay")?;
    ui.click("queue-replay")?;
    ensure!(store.read()?.task(1)?.benchmark.is_some() && store.read()?.paused);
    ui.key("cmd-n")?;
    ui.click(("route", 1usize))?;
    ui.shot("factory-new-task")?;
    ui.key("cmd-enter")?;
    ui.key("escape")?;
    ui.key("cmd-n")?;
    ui.insert("Check the filter controls")?;
    ui.click(("route", 1usize))?;
    ui.key("cmd-enter")?;
    ensure!(store.read()?.task(2)?.acceptance_gate().is_some());
    let mut compact = Screen::new(&store, 396., 454., out)?;
    compact.click("settings")?;
    compact.reach(("factory", 0usize))?;
    compact.click(("factory", 0usize))?;
    compact.reach(("plan-replay", 0usize))?;
    compact.click(("plan-replay", 0usize))?;
    compact.reach("cancel-replay")?;
    compact.shot("factory-consent-396")?;
    compact.click("cancel-replay")?;
    compact.absent("queue-replay")?;
    ensure!(store.read()?.tasks.len() == 2 && store.factory(repo)?.fingerprint == active);
    let mut narrow = Screen::new(&store, 320., 640., out)?;
    narrow.click("settings")?;
    narrow.scroll(-4000.)?;
    narrow.click(("factory", 0usize))?;
    narrow.shot("factory-320")?;
    narrow.scroll(-4000.)?;
    narrow.click(("open-replay", 0usize))?;
    narrow.shot("factory-trial-320")?;
    narrow.key("cmd-n")?;
    narrow.shot("factory-new-task-320")?;

    // Two folders with the same name. Rechecking the selected path must
    // preserve the design workflow and its acceptance gate.
    let mut fixture = store.read()?;
    let mut other = fixture.projects[0].clone();
    other.root = root.join("archive/orchard");
    fixture.projects.push(other);
    fs::write(
        store.home().join("queue.json"),
        serde_json::to_vec(&fixture)?,
    )?;
    let mut draft = Screen::new(&store, 1040., 760., out)?;
    draft.draw()?;
    draft.key("cmd-n")?;
    draft.insert("Review the filter layout")?;
    draft.click(("route", 1usize))?;
    draft.click("repositories")?;
    draft.click(("select", 0usize))?;
    draft.key("cmd-enter")?;
    ensure!(
        store.read()?.task(3)?.acceptance_gate().is_some(),
        "Reselecting the same repository reset the design workflow"
    );
    Ok(())
}

// A comparison is a read-only view of the current draft. Check the native
// controls and rendered notes, including options that start below the fold.
fn verify_settings_guide(tmp: &Path, repo: &Path, out: &Path) -> Result<()> {
    let workflow = shiftkiln::Factory::init("demo/orchard", &tmp.join("guide-roles"))?;
    for (width, height) in [(320, 454), (396, 690), (1072, 1020)] {
        let store = Store::open(Some(tmp.join(format!("guidance-{width}"))))?;
        store.register(repo, "cargo test", Some("cargo fmt --check"))?;
        store.set_factory(repo, Some(workflow.clone()), Some(""))?;
        store.set_implementer(Provider::Claude)?;
        store.set_provider_limit(Provider::Claude, 80)?;
        store.set_limit(85)?;
        let file = store.home().join("queue.json");
        let saved = fs::read(&file)?;
        let mut ui = Screen::new(&store, width as f32, height as f32, out)?;
        ui.key("cmd-,")?;
        ensure!(ui.require("compare-settings")?.expanded() == Some(false));
        ui.absent("guide-implement-codex")?;
        ui.absent("guide-implement-claude")?;
        ui.tab_to_setting("Compare all")?;
        for id in ["implement-claude", "implement-codex"] {
            ui.key("tab")?;
            let option = ui.require(id)?;
            ensure!(option.focused() == Some(true));
            let help = option.description().unwrap_or_default();
            ensure!(help.contains("Pro. ") && help.contains("Con. "));
        }
        ui.key("shift-tab")?;
        ui.key("shift-tab")?;
        ui.key("space")?;
        ensure!(ui.require("compare-settings")?.expanded() == Some(true));
        ui.shot(&format!("compare-{width}"))?;
        for choice in [
            "implement-claude",
            "implement-codex",
            "review-independent",
            "review-session",
            "review-risk",
            "workflow-off",
            "workflow-on",
            "research-off",
            "research-on",
            "foreman-local",
            "foreman-claude",
            "foreman-codex",
            "serial-tasks",
            "parallel-tasks",
            "lower-limits",
            "higher-limits",
            "always",
            "hours",
            "connect",
            "full-check",
            "quick-check",
            "try-command",
            "share-hints",
            "project-factory",
        ] {
            let id = format!("guide-{choice}");
            ui.reach(id.clone())?;
            let note = ui.require(id)?;
            let label = note.label().unwrap_or_default();
            ensure!(
                note.role() == Some(gpui::Role::Note)
                    && label.contains("Pro. ")
                    && label.contains("Con. "),
                "Missing tradeoff for {choice} at {width}"
            );
            let page = ui.require("main")?.bounds();
            let b = note.bounds();
            ensure!(
                b.left() >= page.left()
                    && b.right() <= page.right()
                    && b.top() >= page.top()
                    && b.bottom() <= page.bottom(),
                "Clipped comparison for {choice} at {width}: {b:?}"
            );
            if choice == "review-risk" && width < 1072 {
                ui.shot(&format!("compare-review-{width}"))?;
            }
        }
        ui.shot(&format!("compare-projects-{width}"))?;
        ui.reach("settings-repo")?;
        ui.click("settings-repo")?;
        ui.click("back")?;
        ui.require("settings-repo")?;
        ui.scroll(6000.)?;
        ui.reach("compare-settings")?;
        ui.click("compare-settings")?;
        ui.absent("guide-review-risk")?;
        ui.key("escape")?;
        ui.require("foreman")?;
        ensure!(
            fs::read(&file)? == saved,
            "Reading the comparison changed the queue"
        );

        ui.key("cmd-,")?;
        ui.reach("implement-codex")?;
        ui.click("implement-codex")?;
        ui.absent("guide-implement-claude")?;
        let choice = ui.require("implement-codex")?;
        let description = choice.description().unwrap_or_default();
        ensure!(description.contains("Pro. ") && description.contains("Con. "));
        ui.absent("guide-implement-codex")?;
        ui.reach("compare-settings")?;
        ui.click("compare-settings")?;
        ui.reach("guide-implement-codex")?;
        ensure!(
            ui.require("guide-implement-codex")?
                .label()
                .is_some_and(|s| s.contains(description) && s.contains("(selected)"))
        );
        ui.reach("review-session")?;
        ui.click("review-session")?;
        ui.reach("guide-workflow-off")?;
        ui.reach("include-workflows")?;
        ui.click("include-workflows")?;
        ui.reach("guide-workflow-off")?;
        ensure!(
            !ui.require("guide-workflow-off")?
                .label()
                .unwrap()
                .contains("(selected)")
        );
        ui.reach("guide-workflow-on")?;
        ensure!(
            ui.require("guide-workflow-on")?
                .label()
                .unwrap()
                .contains("(selected)")
        );
        ui.reach("research-on")?;
        ui.click("research-on")?;
        ui.reach("guide-research-on")?;
        ensure!(
            ui.require("guide-research-on")?
                .label()
                .unwrap()
                .contains(Provider::Codex.light_model())
        );
        ui.reach("foreman-claude")?;
        ui.click("foreman-claude")?;
        ui.reach("guide-foreman-claude")?;
        ensure!(
            ui.require("guide-foreman-claude")?
                .label()
                .unwrap()
                .contains("Anthropic")
        );
        ui.reach("compare-settings")?;
        ui.click("compare-settings")?;
        ui.click("compare-settings")?;
        ui.reach("implement-codex")?;
        ensure!(ui.require("implement-codex")?.checked() == Some(true));
        ui.reach("guide-limits")?;
        ensure!(
            ui.require("guide-limits")?
                .label()
                .unwrap()
                .contains("20% of Claude and 15% of Codex")
        );
        ui.shot(&format!("limit-guide-{width}"))?;
        ui.tab_to_setting("Claude usage limit (%)")?;
        ui.key("cmd-a")?;
        ui.insert("100")?;
        ui.reach("guide-limits")?;
        ensure!(
            ui.require("guide-limits")?
                .label()
                .unwrap()
                .contains("Claude has no quota set aside")
        );
        ui.tab_to_setting("Codex usage limit (%)")?;
        ui.key("cmd-a")?;
        ui.insert("100")?;
        ui.reach("guide-limits")?;
        ensure!(
            ui.require("guide-limits")?
                .label()
                .unwrap()
                .contains("no quota in reserve")
        );
        ui.key("shift-tab")?;
        ui.key("cmd-a")?;
        ui.insert("101")?;
        ui.absent("guide-limits")?;
        ui.reach("guide-lower-limits")?;
        ui.key("cmd-a")?;
        ui.insert("65")?;
        ui.reach("guide-limits")?;
        let corrected = ui.require("guide-limits")?;
        let text = corrected.label().unwrap_or_default();
        ensure!(text.contains("35% of Claude") && text.contains("Codex has no quota set aside"));
        ui.click("back")?;
        ui.click("discard")?;
        ensure!(
            fs::read(&file)? == saved,
            "Comparing changed the draft or saved settings"
        );

        let original = store.read()?.preferences();
        let mut preferences = original.clone();
        preferences.parallel = true;
        preferences.agents.review = shiftkiln::ReviewMode::SameSession;
        preferences.agents.include_workflows = true;
        store.configure(&original, preferences.clone())?;
        ui.key("cmd-,")?;
        ensure!(ui.require("compare-settings")?.expanded() == Some(false));
        ui.shot(&format!("settings-guide-{width}"))?;
        ui.absent("guide-workflow-on")?;
        ui.reach("compare-settings")?;
        ui.click("compare-settings")?;
        ui.reach("guide-workflow-on")?;
        ensure!(
            ui.require("guide-workflow-on")?
                .label()
                .unwrap_or_default()
                .contains("Anthropic")
        );
        ui.reach("compare-settings")?;
        ui.click("compare-settings")?;
        ui.click("save")?;
        ensure!(
            store.read()?.preferences() == preferences,
            "Comparing rewrote the saved choices"
        );
    }
    Ok(())
}

fn verify_agents(tmp: &Path, repo: &Path, out: &Path) -> Result<()> {
    use shiftkiln::{Foreman, ReviewMode};
    // A failed shortcut, a cancelled exit and adoption must keep the same draft.
    for (width, height) in [(1280, 790), (396, 454), (320, 454)] {
        let store = Store::open(Some(tmp.join(format!("recipient-recovery-{width}"))))?;
        store.register(repo, "cargo test", None)?;
        store.set_implementer(Provider::Codex)?;
        let mut ui = Screen::new(&store, width as f32, height as f32, out)?;
        ui.draw()?;
        ui.key("cmd-n")?;
        ui.absent("dependency")?;
        ui.insert("Keep the orchard map")?;
        store.set_implementer(Provider::Claude)?;
        ui.key("cmd-enter")?;
        ui.key("cmd-enter")?;
        let create = ui.require("save")?;
        ensure!(create.label() == Some("Create task") && create.disabled() == Some(true));
        let adopt = ui.require("adopt-implementer")?;
        ensure!(adopt.label() == Some("Use Claude"));
        ensure!(
            adopt
                .description()
                .is_some_and(|text| text.contains("Anthropic") && text.contains("planned call"))
        );
        let adopt = adopt.bounds();
        ensure!(
            adopt.top() >= ui.require("main")?.bounds().bottom()
                && adopt.bottom() <= create.bounds().top()
                && create.bounds().bottom() <= px(height as f32)
        );
        ui.click("back")?;
        ui.click("stay")?;
        ensure!(store.read()?.tasks.is_empty());
        ui.click("adopt-implementer")?;
        ui.absent("adopt-implementer")?;
        ui.key("cmd-enter")?;
        let saved = store.read()?;
        ensure!(
            saved.tasks.len() == 1
                && saved.task(1)?.title == "Keep the orchard map"
                && saved.task(1)?.implementer == Provider::Claude
        );
    }
    let workflow = shiftkiln::Factory::init("demo/orchard", &tmp.join("agent-roles"))?;
    for (width, height) in [(1072, 860), (396, 780), (320, 580)] {
        let store = Store::open(Some(tmp.join(format!("agents-{width}"))))?;
        store.register(repo, "cargo test", Some("cargo fmt --check"))?;
        store.set_implementer(Provider::Claude)?;
        if width != 396 {
            store.set_factory(repo, Some(workflow.clone()), Some(""))?;
        }
        let mut ui = Screen::new(&store, width as f32, height as f32, out)?;
        ui.click("foreman")?;
        ui.shot(&format!("brief-{width}"))?;
        ui.absent("ask-foreman")?;
        ui.key("escape")?;
        ui.click("settings")?;
        ui.reach("review-independent")?;
        ensure!(ui.require("review-independent")?.checked() == Some(true));
        ui.click("review-risk")?;
        ui.shot(&format!("risk-{width}"))?;
        ui.reach("fallback-wait")?;
        ensure!(ui.require("fallback-wait")?.checked() == Some(true));
        ui.reach("fallback-claude")?;
        ui.click("fallback-claude")?;
        ensure!(ui.require("fallback-claude")?.checked() == Some(true));
        ensure!(!store.read()?.claude_review_fallback);
        ui.shot(&format!("fallback-{width}"))?;
        ui.reach("review-session")?;
        ui.click("review-session")?;
        if width != 396 {
            ui.reach("include-workflows")?;
            ensure!(ui.require("include-workflows")?.checked() == Some(false));
            ui.click("include-workflows")?;
            ensure!(ui.require("include-workflows")?.checked() == Some(true));
            ui.shot(&format!("workflow-review-{width}"))?;
        }
        ui.reach("research-on")?;
        ui.click("research-on")?;
        ui.reach("foreman-codex")?;
        ui.click("foreman-codex")?;
        ensure!(ui.require("foreman-codex")?.checked() == Some(true));
        ui.shot(&format!("agents-{width}"))?;
        ui.click("save")?;
        let state = store.read()?;
        ensure!(state.agents.review == ReviewMode::SameSession && state.agents.research);
        ensure!(state.foreman == Foreman::Codex && state.paused);
        ensure!(state.claude_review_fallback);
        ensure!(state.agents.include_workflows == (width != 396));
        ui.click("foreman")?;
        ui.reach("ask-foreman")?;
        let ask = ui.require("ask-foreman")?;
        ensure!(ask.disabled() == Some(true));
        let disclosure = ask.description().unwrap_or_default();
        ensure!(disclosure.contains("OpenAI") && disclosure.contains("subscription call"));
        ui.shot(&format!("foreman-{width}"))?;
        ui.key("escape")?;
        ui.key("cmd-n")?;
        ui.insert("Find the plum tree")?;
        let save = ui.require("save")?.bounds();
        ensure!(
            ui.app.update_window(ui.window, |_, w, _| {
                test_support::snapshots(w).iter().any(|item| {
                    item.label() == Some("Task title")
                        && item.focused() == Some(true)
                        && item.visible()
                        && item.bounds().bottom() < save.top()
                })
            })?,
            "New task hides the focused title at {width}"
        );
        ui.shot(&format!("new-session-{width}"))?;
        let before = state.preferences();
        let mut changed = before.clone();
        changed.agents.review = ReviewMode::Independent;
        store.configure(&before, changed)?;
        ui.key("cmd-enter")?;
        ensure!(
            store.read()?.tasks.is_empty(),
            "Changed recipients were accepted"
        );
        ensure!(ui.require("save")?.disabled() == Some(true));
        ui.shot(&format!("review-changed-{width}"))?;
        ui.click("adopt-implementer")?;
        ui.reach("task-research")?;
        ui.click("task-research")?;
        ui.key("cmd-enter")?;
        let saved = store.read()?;
        let task = saved.task(1)?;
        ensure!(task.review_mode() == ReviewMode::Independent && !task.agents.research);
        ensure!(saved.agents.research, "A task edit changed global research");
        ui.click("foreman")?;
        ui.reach("brief-focus")?;
        ui.shot(&format!("brief-task-{width}"))?;
        ui.click("brief-focus")?;
        ui.key("escape")?;
        ui.reach("brief-back")?;
        ui.click("brief-back")?;
        ui.require("foreman")?;
    }
    Ok(())
}

fn verify_memory(tmp: &Path, repo: &Path, out: &Path) -> Result<()> {
    let store = Store::open(Some(tmp.join("memory-queue")))?;
    store.register(repo, "cargo test", None)?;
    let db = store.memory(None)?;
    let first = db.add(
        "Orchard interview",
        "We usually pick pears on Mondays.",
        "April planning meeting",
    )?;
    let old = db.set(
        "harvest",
        "Harvest days",
        "Plan for Monday.",
        &[first.hit.id],
        None,
    )?;
    let second = db.add(
        "Delivery change",
        "The bakery needs fresh fruit on Fridays.",
        "May planning meeting",
    )?;
    let new = db.set(
        "harvest",
        "Harvest days",
        "Pick pears on Friday morning, before the first delivery.",
        &[second.hit.id],
        Some(old.hit.id),
    )?;
    let mut ui = Screen::new(&store, 900., 760., out)?;
    ui.key("cmd-3")?;
    ui.shot("memory")?;
    ui.click(("memory-record", new.hit.id as usize))?;
    ui.shot("memory-spec")?;
    ui.click("memory-previous")?;
    ui.click(("memory-citation", first.hit.id as usize))?;
    ui.shot("memory-original")?;
    ui.key("escape")?;
    ui.key("escape")?;
    ui.key("escape")?;
    ui.insert("bakery")?;
    ui.key("enter")?;
    ui.shot("memory-search")?;
    ui.click(("memory-record", second.hit.id as usize))?;
    ui.key("cmd-n")?;
    ui.insert("Schedule the delivery")?;
    ui.click("pick-specs")?;
    ui.click(("attach-spec", new.hit.id as usize))?;
    ui.shot("memory-attach")?;
    let revised = db.set(
        "harvest",
        "Harvest days",
        "Pack the fruit before Friday's first collection.",
        &[second.hit.id],
        Some(new.hit.id),
    )?;
    ui.key("cmd-enter")?;
    ensure!(
        store.read()?.tasks.is_empty(),
        "An outdated draft was submitted"
    );
    ui.shot("memory-stale")?;
    ui.reach("reload-specs")?;
    ui.click("reload-specs")?;
    ui.absent(("attach-spec", new.hit.id as usize))?;
    ui.reach(("attach-spec", revised.hit.id as usize))?;
    ui.click(("attach-spec", revised.hit.id as usize))?;
    ui.key("cmd-enter")?;
    let queued = store.read()?.task(1)?.clone();
    ensure!(
        queued.title == "Schedule the delivery"
            && queued.specs.len() == 1
            && queued.specs[0].id == revised.hit.id,
        "Selected spec was lost"
    );
    drop(ui);
    let mut compact = Screen::new(&store, 320., 528., out)?;
    compact.key("cmd-3")?;
    compact.shot("memory-320")?;
    compact.reach("add-source")?;
    compact.click("add-source")?;
    compact.insert("Packaging")?;
    compact.key("escape")?;
    compact.shot("memory-discard")?;
    compact.key("escape")?;
    compact.key("tab")?;
    compact.insert("Warehouse tour")?;
    compact.key("tab")?;
    compact.insert("The trays fit six pears.")?;
    compact.shot("memory-new-source")?;
    compact.key("cmd-enter")?;
    let hit = db
        .search("trays", 1, 0)?
        .pop()
        .context("The source did not save")?;
    compact.reach("make-spec")?;
    compact.click("make-spec")?;
    compact.insert("Tray size")?;
    compact.key("tab")?;
    compact.insert("tray-size")?;
    compact.key("tab")?;
    compact.insert("Pack six pears per tray.")?;
    compact.shot("memory-new-spec")?;
    let viewport = compact.require("main")?.bounds();
    ensure!(
        compact.app.update_window(compact.window, |_, w, _| {
            test_support::snapshots(w).iter().any(|s| {
                s.label() == Some("Record text")
                    && s.focused() == Some(true)
                    && s.bounds().top() >= viewport.top()
                    && s.bounds().bottom() <= viewport.bottom()
            })
        })?,
        "The focused requirement field is outside the compact window"
    );
    compact.key("cmd-enter")?;
    let spec = db.current("tray-size")?;
    ensure!(
        spec.sources == [hit.id] && spec.text == "Pack six pears per tray.",
        "Lost source or changed requirement"
    );
    compact.reach("retire-spec")?;
    compact.click("retire-spec")?;
    compact.insert("New containers")?;
    compact.key("cmd-enter")?;
    ensure!(
        db.current("tray-size").is_err() && db.read(spec.hit.id)?.hit.replaced_by.is_some(),
        "Retired rule remained active"
    );
    drop(compact);

    // A real installation can hold multiple unrelated project histories.
    let other = tmp.join("market");
    ensure!(
        Command::new("git")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "clone",
                "--local",
                "--quiet"
            ])
            .arg(repo)
            .arg(&other)
            .status()?
            .success(),
        "Could not clone a second local fixture"
    );
    store.register(&other, "cargo test", None)?;
    let mut multi = Screen::new(&store, 900., 780., out)?;
    multi.key("cmd-3")?;
    multi.shot("memory-projects")?;
    multi.click(("choose-memory", 1usize))?;
    multi.absent(("memory-record", revised.hit.id as usize))?;
    multi.click("switch-memory")?;
    multi.click(("choose-memory", 0usize))?;
    multi.click(("memory-record", revised.hit.id as usize))?;
    multi.click(("memory-citation", second.hit.id as usize))?;
    multi.require(("memory-citation", revised.hit.id as usize))?;
    multi.click("queue")?;
    multi.reach(("task", 1_u64))?;
    multi.click(("task", 1_u64))?;
    multi.reach("remember-task")?;
    multi.click("remember-task")?;
    multi.require("make-spec")?;
    ensure!(
        db.search("Schedule", 5, 0)?
            .iter()
            .any(|h| h.source.as_deref() == Some("Shiftkiln task #1 at submission")),
        "Task brief was not captured"
    );
    ensure!(
        store
            .inspect_memory(Some(&other))?
            .search("Schedule", 5, 0)?
            .is_empty(),
        "Captured a brief into another project"
    );
    multi.click("settings")?;
    multi.reach(("memory", 1usize))?;
    multi.click(("memory", 1usize))?;
    multi.require("add-source")?;
    multi.absent(("memory-record", revised.hit.id as usize))?;
    multi.key("escape")?;
    multi.require(("memory", 1usize))?;
    Ok(())
}
