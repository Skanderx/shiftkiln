//! Offline native interaction smoke test. Only synthetic tasks are displayed.
use anyhow::{Result, ensure};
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
        self.draw()?;
        let hit = self
            .app
            .update_window(self.window, |_, w, _| test_support::find(w, &[], &id))?
            .unwrap_or_else(|| panic!("Missing control {id:?}"));
        ensure!(
            hit.visible() && hit.disabled() != Some(true),
            "Cannot click {id:?}"
        );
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
        ui.key("cmd-enter")?;
        ui.require("dismiss")?;
        ui.shot("repository-error")?;
        ui.click("dismiss")?;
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
        ui.click("hours")?;
        ui.shot("settings")?;
        ensure!(
            ui.require("implement-claude")?.checked() == Some(true)
                && ui.require("implement-codex")?.checked() == Some(false),
            "Implementer choice missing toggle state"
        );
        store.set_limit(72)?;
        ui.key("cmd-enter")?;
        ensure!(store.read()?.schedule.is_some(), "Schedule was not saved");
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
        ui.click("always")?;
        store.set_schedule(Some("09:00-13:00".parse()?))?;
        ui.key("cmd-enter")?;
        ensure!(
            store.read()?.schedule.unwrap().start == "09:00",
            "Conflicting settings were overwritten"
        );
        ui.shot("settings-conflict")?;
        ui.require("dismiss")?;
        ui.click("reload")?;
        ui.require("stay")?;
        ui.click("discard")?;
        ui.absent("reload")?;
        ui.key("escape")?;
        store.set_schedule(Some("22:00-07:00".parse()?))?;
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
    ui.require("retry")?;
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
    ui.click("held")?;
    ui.shot("held")?;
    ui.click(("task", 4_u64))?;
    ui.shot("detail")?;
    for k in ["h", "o", "m", "e"] {
        ui.key(k)?;
    }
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
    ui.click("adopt-implementer")?;
    ui.key("cmd-enter")?;
    if store.read()?.tasks.len() != 7 {
        ui.shot("failed-submit")?;
    }
    ensure!(
        store.read()?.task(7)?.implementer == Provider::Codex
            && store.read()?.task(7)?.acceptance.is_none(),
        "Could not confirm provider change"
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

// Opt-in because capturing every Metal frame is more expensive than dispatch.
// 320 and 390 exercise smaller layouts than the Mac window manager permits.
fn sweep(store: &Store, fixture: &serde_json::Value, out: &Path) -> Result<()> {
    let file = store.home().join("queue.json");
    verify_states(store, fixture, out)?;
    fs::write(&file, serde_json::to_vec(fixture)?)?;
    for width in [320, 390, 396, 675, 768, 919, 920, 1024, 1100, 1280, 1440] {
        let height = match width {
            320..=396 => 454.,
            675..=768 => 620.,
            _ => 790.,
        };
        let mut ui = Screen::new(store, width as f32, height, out)?;
        ui.shot(&format!("queue-{width}"))?;
        let first = ui.require("question")?.bounds();
        ensure!(
            first.bottom() <= px(height),
            "Answer clipped at width {width}: {first:?}"
        );
        ui.require("pause")?;
        ui.require("new-task")?;
        ui.key("down")?;
        ui.key("enter")?;
        ui.shot(&format!("detail-{width}"))?;
        ui.require("back")?;
        ui.key("escape")?;
        ui.require("question")?;
        if [320, 396, 768, 920, 1280].contains(&width) {
            ui.key("cmd-2")?;
            ui.shot(&format!("activity-{width}"))?;
            ui.key("cmd-,")?;
            ui.shot(&format!("settings-{width}"))?;
            ui.require("save")?;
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
    render(&sample, Mode::Running, "preflight")?;
    sample["active"]["probing"] = false.into();
    sample["active"]["deadline_at"] = (now() + 170).into();
    render(&sample, Mode::Running, "deadline")?;
    sample["active"] = serde_json::Value::Null;
    sample["claude"]["usage"]["windows"][0] = json!({"name":"5h","used":95,"resets_at":null});
    render(&sample, Mode::Blocked, "missing-reset")?.require("remeasure")?;
    sample["tasks"] = json!([fixture["tasks"][3]]);
    render(&sample, Mode::Attention, "needs-input")?.require("question")?;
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
    sample["tasks"] = json!([]);
    sample["events"] = json!([]);
    render(&sample, Mode::Idle, "idle")?;
    Ok(())
}
