//! Offline native interaction smoke test. Only synthetic tasks are displayed.
use anyhow::{Result, ensure};
use gpui::{
    AnyWindowHandle, ElementId, HeadlessAppContext, InputEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseUpEvent, px, size,
};
use gpui_base::test_support;
use serde_json::json;
use shiftkiln::{Store, desktop, now};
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
        ui.key("escape")?;
        ui.click("settings")?;
        ui.click("hours")?;
        ui.shot("settings")?;
        store.set_limit(72)?;
        ui.key("cmd-enter")?;
        ensure!(store.read()?.schedule.is_some(), "Schedule was not saved");
        ensure!(
            store.read()?.limit == 72,
            "Settings lost a concurrent CLI edit"
        );
        store.set_limit(85)?;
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
    fixture["tasks"][3]["status"] = "held".into();
    fixture["tasks"][3]["note"] =
        "Quick check failed. The empty state still flashes on launch.".into();
    fixture["tasks"][4]["status"] = "done".into();
    fixture["events"] = json!([{"id":4,"at":now()-300,"phase":"quick_check","seconds":18,"message":"Snapshot mismatch on launch."}]);
    fs::write(&state, serde_json::to_vec(&fixture)?)?;
    let mut ui = Screen::new(&store, 1072., 736., &out)?;
    ui.shot("queue")?;
    ui.click("pause")?;
    ensure!(!store.read()?.paused, "Resume failed");
    ui.click("pause")?;
    ensure!(store.read()?.paused, "Pause failed");
    ui.click("held")?;
    ui.click(("task", 4_u64))?;
    ui.shot("detail")?;
    ui.click("retry")?;
    ensure!(
        store.read()?.task(4)?.status == shiftkiln::Status::Queued,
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
    for k in ["t", "e", "s", "t", "tab", "p", "a", "s", "s", "cmd-enter"] {
        ui.key(k)?;
    }
    ensure!(store.read()?.tasks.len() == 6, "Keyboard submission failed");
    let saved = store.read()?;
    ensure!(
        saved.task(6)?.title == "test" && saved.task(6)?.prompt == "pass",
        "Tab should focus the instruction field"
    );
    ui.click(("task", 1_u64))?;
    ui.click("cancel")?;
    ui.click("keep")?;
    ui.click("cancel")?;
    ui.click("confirm")?;
    ensure!(store.read()?.task(1)?.status == shiftkiln::Status::Cancelled);
    let mut small = Screen::new(&store, 396., 520., &out)?;
    small.shot("compact")?;
    small.click("settings")?;
    small.shot("compact-settings")?;
    let mut limited = serde_json::to_value(store.read()?)?;
    limited["paused"] = false.into();
    limited["tasks"][1]["phase"] = "review".into();
    limited["usage"]["windows"][0]["used"] = 86.into();
    fs::write(&state, serde_json::to_vec(&limited)?)?;
    let mut waiting = Screen::new(&store, 1072., 736., &out)?;
    waiting.shot("limited")?;
    waiting.click("pause")?;
    ensure!(store.read()?.paused, "Cannot pause a waiting queue");
    println!("Native task controls verified");
    Ok(())
}
