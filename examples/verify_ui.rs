//! Offline native interaction smoke test. Only synthetic tasks are displayed.
use anyhow::{Result, ensure};
use gpui::{
    AnyWindowHandle, ElementId, HeadlessAppContext, InputEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseUpEvent, px, size,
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
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        app.update(desktop::init);
        let window = app
            .open_window(size(px(width), px(height)), |w, cx| {
                desktop::mount(store.clone(), false, w, cx)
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
            w.dispatch_keystroke(
                Keystroke::parse_with_os(k, cx.platform_info().os).unwrap(),
                cx,
            );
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
    {
        let mut ui = Screen::new(&store, 1072., 736., &out)?;
        ui.shot("welcome")?;
        ui.click("first-project")?;
        ui.shot("repository")?;
        ui.click("share-hints")?;
        ui.shot("repository-hints")?;
        ui.click("share-hints")?;
        ui.key("escape")?;
        ui.click("settings")?;
        ui.click("implement-claude")?;
        ui.click("implement-codex")?;
        ui.click("implement-claude")?;
        ui.click("hours")?;
        ui.shot("settings")?;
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
        store.set_provider_limit(Provider::Claude, 80)?;
    }
    store.register(&repository, "cargo test", Some("cargo fmt --check"))?;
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
    ui.click("refresh-claude")?;
    ui.click("refresh-codex")?;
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
    ui.key("cmd-n")?;
    ui.shot("add")?;
    for k in ["a", "b", "c", "escape", "cmd-n", "cmd-enter"] {
        ui.key(k)?;
    }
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
    println!("Native task controls verified");
    Ok(())
}
