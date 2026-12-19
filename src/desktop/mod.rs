//! The native interface issues the same operations as the CLI. Closing this
//! window stops only a worker it owns, and only at a step boundary.
mod controls;
mod panels;

use crate::{
    Mode, Preferences, Provider, Schedule, State, Status, Store, Submission, Worker, local_time,
    now,
};
use anyhow::{Context as _, Result, ensure};
use controls::*;
use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, KeyBinding, Menu, MenuItem, OsAction,
    PathPromptOptions, ScrollHandle, Window, actions, div, point, prelude::*, px, rgb,
};
use gpui_base::{
    Root,
    input::{self, InputAccessibility, InputState, TextareaState},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

actions!(
    shiftkiln,
    [
        Close, Quit, Hide, NewTask, Settings, Submit, Back, Refresh, Queue, Activity
    ]
);

pub fn init(cx: &mut App) {
    gpui_base::init(cx);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-w", Close, None),
        KeyBinding::new("cmd-n", NewTask, None),
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-enter", Submit, None),
        KeyBinding::new("escape", Back, None),
        KeyBinding::new("cmd-r", Refresh, None),
        KeyBinding::new("cmd-1", Queue, None),
        KeyBinding::new("cmd-2", Activity, None),
    ]);
}

pub fn menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("Shiftkiln").items([
            MenuItem::action("Settings…", Settings),
            MenuItem::separator(),
            MenuItem::action("Hide Shiftkiln", Hide),
            MenuItem::action("Quit Shiftkiln", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Task…", NewTask),
            MenuItem::action("Save", Submit),
            MenuItem::action("Close Window", Close),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
            MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Task Queue", Queue),
            MenuItem::action("Activity", Activity),
            MenuItem::action("Check Usage", Refresh),
        ]),
    ]);
}

pub fn mount(store: Store, live: bool, window: &mut Window, cx: &mut App) -> Entity<Root> {
    let panel = cx.new(|cx| Panel::new(store, live, window, cx));
    let weak = panel.downgrade();
    window.on_window_should_close(cx, move |_, cx| {
        weak.update(cx, |p, cx| p.close(cx)).unwrap_or(true)
    });
    cx.new(|cx| Root::new(panel, window, cx))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Queue,
    Activity,
    Settings,
    Repository,
    Add,
    Detail(u64),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    Current,
    Held,
    Finished,
}
#[derive(Clone, Copy)]
enum Act {
    Go(Screen),
    SetPaused(bool),
    RetryUsage(Provider),
    Implementer(Provider),
    Refresh(Option<Provider>),
    Save,
    Browse,
    Project(usize),
    Hours(bool),
    ShareHints(bool),
    Pick(Filter),
    Cancel(u64),
    Confirm(u64),
    Keep,
    Retry(u64),
    Reveal(u64, bool),
    Copy(u64),
    Dismiss,
    Start,
    More,
    Home,
}

struct Form {
    path: Entity<InputState>,
    check: Entity<InputState>,
    quick: Entity<InputState>,
    title: Entity<InputState>,
    instructions: Entity<TextareaState>,
    acceptance: Entity<TextareaState>,
    after: Entity<InputState>,
    retry: Entity<InputState>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    codex_limit: Entity<InputState>,
    claude_limit: Entity<InputState>,
}
impl Form {
    fn new(w: &mut Window, cx: &mut Context<Panel>) -> Self {
        let mut text = |name: &'static str, hint: &'static str, rows| {
            cx.new(|cx| {
                let mut input = TextareaState::new(w, cx).rows(rows).placeholder(hint);
                input
                    .set_accessibility(InputAccessibility::new(None).with_label(Some(name.into())));
                input
            })
        };
        let instructions = text("Task context", "What should change and why?", 3);
        let acceptance = text(
            "Acceptance criteria",
            "How will you know the change works?",
            2,
        );
        let mut single = |name: &'static str, hint: &'static str| {
            cx.new(|cx| {
                let mut input = InputState::new(w, cx).placeholder(hint);
                input
                    .set_accessibility(InputAccessibility::new(None).with_label(Some(name.into())));
                input
            })
        };
        Self {
            path: single("Repository folder", "/path/to/project"),
            check: single("Check command", "cargo test --locked"),
            quick: single("Quick check", "cargo fmt --check"),
            title: single("Task title", "Handle empty search results"),
            after: single("Build on task", "Task number"),
            instructions,
            acceptance,
            retry: single("Retry note", "Add context for the implementer and reviewer"),
            start: single("Start time", "22:00"),
            end: single("End time", "07:00"),
            codex_limit: single("Codex usage limit (%)", "85"),
            claude_limit: single("Claude usage limit (%)", "85"),
        }
    }
}

enum Measurement {
    Checking,
    Failed(String),
}

struct Panel {
    store: Store,
    state: State,
    online: bool,
    screen: Screen,
    filter: Filter,
    project: Option<PathBuf>,
    focus: FocusHandle,
    form: Form,
    custom: bool,
    share_hints: bool,
    settings_start: Preferences,
    implementer: Provider,
    measurements: HashMap<Provider, Measurement>,
    confirming: Option<u64>,
    error: Option<String>,
    notice: Option<String>,
    scroll: ScrollHandle,
    per_page: usize,
    quit: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<Result<()>>>,
    closing: bool,
    live: bool,
    stamp: Option<SystemTime>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

impl Panel {
    fn new(store: Store, live: bool, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let mut app = Self {
            store,
            state: State::default(),
            online: false,
            screen: Screen::Queue,
            filter: Filter::Current,
            project: None,
            focus,
            form: Form::new(w, cx),
            custom: false,
            share_hints: false,
            settings_start: State::default().preferences(),
            implementer: Provider::Codex,
            measurements: HashMap::new(),
            confirming: None,
            error: None,
            notice: None,
            scroll: ScrollHandle::new(),
            per_page: 30,
            quit: Arc::new(AtomicBool::new(false)),
            worker: None,
            closing: false,
            live,
            stamp: None,
        };
        app.read();
        if live {
            app.start();
            cx.spawn_in(w, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update_in(cx, |p, w, cx| p.tick(w, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        app
    }

    fn start(&mut self) {
        if !self.live || self.worker.is_some() || self.store.online().unwrap_or(false) {
            return;
        }
        let store = self.store.clone();
        let stop = self.quit.clone();
        self.worker = Some(thread::spawn(move || Worker::acquire(store)?.serve(&stop)));
    }

    fn close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.worker.is_none() {
            return true;
        }
        self.quit.store(true, Ordering::Release);
        self.closing = true;
        cx.notify();
        false
    }

    fn modified(&self) -> Option<SystemTime> {
        self.store
            .home()
            .join("queue.json")
            .metadata()
            .and_then(|m| m.modified())
            .ok()
    }
    fn read(&mut self) {
        self.stamp = self.modified();
        match self.store.read() {
            Ok(s) => {
                self.measurements.retain(|provider, result| {
                    matches!(result, Measurement::Checking)
                        || self.state.quota(*provider).usage == s.quota(*provider).usage
                });
                self.state = s;
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        self.online = self.store.online().unwrap_or(false);
    }
    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.worker.as_ref().is_some_and(|j| j.is_finished()) {
            let result = self.worker.take().unwrap().join();
            if self.closing {
                w.remove_window();
                return;
            }
            match result {
                Ok(Err(e)) => self.error = Some(format!("{e:#}")),
                Err(_) => {
                    self.error = Some(
                        "The worker stopped. Inspect the latest task before restarting.".into(),
                    )
                }
                Ok(Ok(())) => {}
            }
            self.read();
            cx.notify();
        }
        let changed =
            self.modified() != self.stamp || self.online != self.store.online().unwrap_or(false);
        if changed {
            self.read()
        }
        if changed || self.state.active.is_some() || now() % 60 == 0 {
            cx.notify()
        }
    }

    fn go(&mut self, screen: Screen, w: &mut Window, cx: &mut Context<Self>) {
        let screen = if screen == Screen::Add && self.state.projects.is_empty() {
            Screen::Repository
        } else {
            screen
        };
        self.error = None;
        self.notice = None;
        self.confirming = None;
        if self.screen != screen {
            if screen == Screen::Add {
                self.implementer = self.state.implementer;
            }
            if self.screen == Screen::Add {
                self.clear_task_form(w, cx);
            }
            if self.screen == Screen::Repository {
                self.share_hints = false;
                for f in [&self.form.path, &self.form.check, &self.form.quick] {
                    f.update(cx, |s, cx| s.set_value("", w, cx));
                }
            }
        }
        self.screen = screen;
        self.per_page = 30;
        self.scroll.set_offset(point(px(0.), px(0.)));
        w.focus(&self.focus, cx);
        let mut set =
            |f: &Entity<InputState>, value: String| f.update(cx, |s, cx| s.set_value(value, w, cx));
        match screen {
            Screen::Settings => {
                self.settings_start = self.state.preferences();
                self.implementer = self.state.implementer;
                self.custom = self.state.schedule.is_some();
                let schedule = self.state.schedule.clone().unwrap_or(Schedule {
                    start: "22:00".into(),
                    end: "07:00".into(),
                });
                set(&self.form.start, schedule.start);
                set(&self.form.end, schedule.end);
                set(&self.form.codex_limit, self.state.codex.limit.to_string());
                set(&self.form.claude_limit, self.state.claude.limit.to_string());
            }
            Screen::Repository => self.form.path.update(cx, |s, cx| s.focus(w, cx)),
            Screen::Add => {
                if self.project.is_none() {
                    self.project = self.state.projects.first().map(|p| p.root.clone());
                }
                self.form.title.update(cx, |s, cx| s.focus(w, cx));
            }
            Screen::Detail(id) => {
                set(&self.form.retry, String::new());
                if self.state.task(id).is_ok_and(|t| t.blocker.is_some()) {
                    self.form.retry.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn clear_task_form(&self, w: &mut Window, cx: &mut Context<Self>) {
        for f in [&self.form.title, &self.form.after] {
            f.update(cx, |s, cx| s.set_value("", w, cx));
        }
        for f in [&self.form.instructions, &self.form.acceptance] {
            f.update(cx, |s, cx| s.set_value("", w, cx));
        }
    }

    fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let choose = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose repository".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let path = choose.await;
            let _ = this.update_in(cx, |p, w, cx| {
                match path {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if p.screen != Screen::Repository {
                            return;
                        }
                        let folder = &paths[0];
                        let changed =
                            p.form.path.read(cx).value().as_str() != folder.to_string_lossy();
                        if changed {
                            p.form.quick.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                        p.form
                            .path
                            .update(cx, |s, cx| s.set_value(folder.display().to_string(), w, cx));
                        if changed || p.form.check.read(cx).value().is_empty() {
                            let guess = check_suggestion(folder);
                            p.form.check.update(cx, |s, cx| s.set_value(guess, w, cx));
                        }
                    }
                    Ok(Ok(_)) => {}
                    _ => {
                        p.error =
                            Some("Could not open the folder picker. Enter the path instead.".into())
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }

    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let value = |f: &Entity<InputState>| f.read(cx).value().trim().to_string();
        match self.screen {
            Screen::Settings => {
                let percent = |field| {
                    value(field)
                        .parse::<u8>()
                        .context("Use a whole percentage from 1 to 100.")
                };
                let times = if self.custom {
                    Some(format!("{}-{}", value(&self.form.start), value(&self.form.end)).parse()?)
                } else {
                    None
                };
                self.store.configure(
                    &self.settings_start,
                    Preferences {
                        implementer: self.implementer,
                        codex_limit: percent(&self.form.codex_limit)?,
                        claude_limit: percent(&self.form.claude_limit)?,
                        schedule: times,
                    },
                )?;
                self.go(Screen::Queue, w, cx);
                self.notice = Some("Settings saved. Queued tasks keep their implementer.".into());
            }
            Screen::Repository => {
                let path = value(&self.form.path);
                ensure!(!path.is_empty(), "Choose a local Git repository.");
                let quick = value(&self.form.quick);
                let project = self.store.register_with_hints(
                    Path::new(&path),
                    &value(&self.form.check),
                    (!quick.is_empty()).then_some(&quick),
                    self.share_hints,
                )?;
                self.project = Some(project.root);
                self.read();
                self.go(Screen::Add, w, cx);
                self.notice = Some(if !quick.is_empty() && project.quick.is_none() {
                    "Quick and full checks match. Running the full check once.".into()
                } else {
                    "Repository connected. Add a task.".into()
                });
            }
            Screen::Add => {
                let title = value(&self.form.title);
                let prompt = self.form.instructions.read(cx).value().to_string();
                let parent = value(&self.form.after);
                let after = if parent.is_empty() {
                    None
                } else {
                    Some(
                        parent
                            .trim_start_matches('#')
                            .parse()
                            .context("Enter an existing task number or leave it empty.")?,
                    )
                };
                let criteria = self.form.acceptance.read(cx).value().trim().to_string();
                let t = self.store.submit(Submission {
                    repo: self.project.as_deref(),
                    title: &title,
                    prompt: if prompt.trim().is_empty() {
                        &title
                    } else {
                        &prompt
                    },
                    acceptance: (!criteria.is_empty()).then_some(&criteria),
                    after,
                    expected: Some(self.implementer),
                    ..Default::default()
                })?;
                self.filter = Filter::Current;
                self.go(Screen::Queue, w, cx);
                self.notice = Some(format!("Task #{} added to the queue.", t.id));
            }
            _ => {}
        }
        Ok(())
    }

    fn retry(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.store
            .retry(id, self.form.retry.read(cx).value().as_str())?;
        self.filter = Filter::Current;
        self.go(Screen::Queue, w, cx);
        self.notice = Some(format!("Task #{id} queued for retry."));
        Ok(())
    }

    fn act(&mut self, cmd: Act, w: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.notice = None;
        if let Err(e) = self.handle(cmd, w, cx) {
            self.error = Some(format!("{e:#}"));
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.read();
        cx.notify();
    }

    fn show_claude(&self) -> bool {
        self.state.uses_claude()
            || (matches!(self.screen, Screen::Settings | Screen::Add)
                && self.implementer == Provider::Claude)
    }

    fn measuring(&self, provider: Provider) -> bool {
        matches!(
            self.measurements.get(&provider),
            Some(Measurement::Checking)
        ) || self.state.active.as_ref().is_some_and(|a| {
            a.probing
                && self
                    .state
                    .task(a.id)
                    .is_ok_and(|t| t.provider() == Some(provider))
        })
    }

    fn refresh(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.measuring(provider) {
            return;
        }
        self.measurements.insert(provider, Measurement::Checking);
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = blocking::unblock(move || store.refresh(provider)).await;
            let _ = this.update(cx, |panel, cx| {
                panel.measurements.remove(&provider);
                if let Err(e) = result {
                    panel
                        .measurements
                        .insert(provider, Measurement::Failed(format!("{e:#}.")));
                }
                panel.read();
                cx.notify()
            });
        })
        .detach()
    }

    fn handle(&mut self, cmd: Act, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if self.closing {
            return Ok(());
        }
        match cmd {
            Act::Go(screen) => self.go(screen, w, cx),
            Act::Home => {
                if self.confirming.is_some() {
                    self.confirming = None
                } else {
                    self.go(Screen::Queue, w, cx)
                }
            }
            Act::SetPaused(paused) => {
                self.store.set_paused(paused)?;
                if !paused {
                    self.start()
                }
            }
            Act::RetryUsage(provider) => {
                self.store.retry_usage(provider)?;
                self.measurements.remove(&provider);
                self.start()
            }
            Act::Start => self.start(),
            Act::Implementer(provider) => {
                self.implementer = provider;
                if self.screen == Screen::Add {
                    // The confirmation button disappears. Return keyboard
                    // focus to the draft so Command-Return still submits it.
                    self.form.title.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            Act::Refresh(Some(provider)) if self.live => self.refresh(provider, cx),
            Act::Refresh(None) if self.live => {
                self.refresh(Provider::Codex, cx);
                if self.show_claude() {
                    self.refresh(Provider::Claude, cx);
                }
            }
            Act::Save => {
                if let Screen::Detail(id) = self.screen
                    && self.confirming.is_none()
                    && self.state.task(id)?.status == Status::Held
                    && !self.form.retry.read(cx).value().trim().is_empty()
                {
                    self.retry(id, w, cx)?;
                } else {
                    self.save(w, cx)?;
                }
            }
            Act::Browse => self.browse(w, cx),
            Act::Project(i) => {
                let selected = &self
                    .state
                    .projects
                    .get(i)
                    .context("Select the project again.")?
                    .root;
                if self.project.as_ref() != Some(selected) && self.screen == Screen::Add {
                    ensure!(
                        self.form.title.read(cx).value().is_empty()
                            && self.form.instructions.read(cx).value().is_empty()
                            && self.form.acceptance.read(cx).value().is_empty()
                            && self.form.after.read(cx).value().is_empty(),
                        "To switch repositories, cancel this draft first or clear its fields."
                    );
                }
                self.project = Some(selected.clone());
                if self.screen != Screen::Add {
                    self.go(Screen::Add, w, cx)
                }
            }
            Act::Hours(custom) => self.custom = custom,
            Act::ShareHints(value) => self.share_hints = value,
            Act::Pick(filter) => {
                self.filter = filter;
                self.per_page = 30;
            }
            Act::Cancel(id) => self.confirming = Some(id),
            Act::Keep => self.confirming = None,
            Act::Confirm(id) if self.confirming == Some(id) => {
                self.store.cancel(id)?;
                self.go(Screen::Queue, w, cx);
                self.notice = Some(format!("Cancelled task #{id}. Its files stay on disk."));
            }
            Act::Retry(id) => self.retry(id, w, cx)?,
            Act::Copy(id) => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.state.task(id)?.branch()));
                self.notice = Some("Branch name copied.".into());
            }
            Act::Reveal(id, logs) => {
                let path = if logs {
                    self.store.logs(id)
                } else {
                    self.store.worktree(id)
                };
                ensure!(
                    path.exists(),
                    "Files are unavailable. Check the task history."
                );
                cx.reveal_path(&path);
            }
            Act::More => self.per_page += 30,
            _ => {}
        }
        Ok(())
    }
}

fn check_suggestion(path: &Path) -> &'static str {
    [
        ("scripts/test", "./scripts/test"),
        ("Cargo.toml", "cargo test"),
        ("Package.swift", "swift test"),
        ("package.json", "npm test"),
        ("go.mod", "go test ./..."),
        ("pyproject.toml", "python3 -m pytest"),
    ]
    .into_iter()
    .find_map(|(file, cmd)| path.join(file).is_file().then_some(cmd))
    .unwrap_or("")
}
