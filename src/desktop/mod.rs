//! The native interface issues the same operations as the CLI. Closing this
//! window stops only a worker it owns, and only at a step boundary.
mod agents;
mod brick;
mod controls;
mod factory;
mod forms;
mod human;
mod inbox;
mod ledger;
mod memory;
mod panels;
mod preview;
mod print;
mod replies;
mod review;
mod settings;
mod shift;
mod views;

use crate::{
    AgentSettings, Foreman, Mode, Preferences, Provider, ReviewMode, Schedule, State, Status,
    Store, Submission, Worker, local_time, now,
};
use anyhow::{Context as _, Result, ensure};
use controls::*;
use factory::{FactoryAct, FactoryUi};
use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, KeyBinding, Menu, MenuItem, OsAction,
    PathPromptOptions, ScrollHandle, Window, actions, div, point, prelude::*, px, rgb,
};
use gpui_base::{
    Root,
    input::{self, InputAccessibility, InputState, TextareaState},
};
use human::{ReviewAct, ReviewUi};
use memory::{MemoryAct, MemoryUi};
use panels::{duration, grouped};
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
        Close,
        Quit,
        Hide,
        NewTask,
        Settings,
        Submit,
        Back,
        Refresh,
        Queue,
        Activity,
        ProjectMemory,
        CopyViewLink,
        OpenViewLink,
        TogglePause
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
        KeyBinding::new("cmd-shift-c", CopyViewLink, None),
        KeyBinding::new("cmd-shift-l", OpenViewLink, None),
        KeyBinding::new("cmd-1", Queue, None),
        KeyBinding::new("cmd-2", Activity, None),
        KeyBinding::new("cmd-3", ProjectMemory, None),
        KeyBinding::new("cmd-shift-p", TogglePause, None),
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
            MenuItem::action("Project Memory", ProjectMemory),
            MenuItem::action("Copy View Link", CopyViewLink),
            MenuItem::action("Open View Link from Clipboard", OpenViewLink),
            MenuItem::separator(),
            MenuItem::action("Check Usage", Refresh),
            MenuItem::action("Pause or Resume", TogglePause),
        ]),
    ]);
}

pub fn mount(store: Store, live: bool, window: &mut Window, cx: &mut App) -> Entity<Root> {
    let panel = cx.new(|cx| Panel::new(store, live, window, cx));
    let weak = panel.downgrade();
    window.on_window_should_close(cx, move |w, cx| {
        weak.update(cx, |p, cx| p.request_close(w, cx))
            .unwrap_or(true)
    });
    cx.new(|cx| Root::new(panel, window, cx))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Queue,
    Foreman,
    Factory,
    Memory,
    Activity,
    Settings,
    Repository,
    Add,
    Detail(u64),
    Launcher,
    Feedback,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    Current,
    Decisions,
    Finished,
}
#[derive(Clone, Copy)]
enum Act {
    Go(Screen),
    Review(ReviewAct),
    Factory(FactoryAct),
    Memory(MemoryAct),
    Inspect(u64, usize),
    SetPaused(bool),
    RetryUsage(Provider),
    Implementer(Provider),
    Refresh(Option<Provider>),
    Save,
    Browse,
    Project(usize),
    Hours(bool),
    ShareHints(bool),
    LinkedQueue(Filter),
    Pick(Filter),
    Cancel(u64),
    Confirm(u64),
    Retry(u64),
    CheckEdits(u64),
    RetryNote,
    Reveal(u64, bool),
    RevealProof(u64, usize, i64),
    Regression(u64),
    ToggleLater,
    ToggleBreakdown,
    Copy(u64),
    Dismiss,
    Start,
    More,
    MoreHistory(u64),
    Home,
    Usage(Provider),
    Repositories,
    Dependency,
    Parallel(bool),
    ReviewMode(ReviewMode),
    ReviewFallback(bool),
    ToggleDesign,
    ResizeDesign,
    IncludeWorkflows(bool),
    Research(bool),
    TaskResearch(bool),
    Foreman(Foreman),
    AskForeman(Provider),
    CopyBrief,
    CompareSettings,
    ReloadSettings,
    CancelForm,
    Close,
    Discard,
    Stay,
}

struct Form {
    path: Entity<InputState>,
    question: Entity<InputState>,
    lookup: Entity<InputState>,
    memory_title: Entity<InputState>,
    reference: Entity<InputState>,
    citations: Entity<InputState>,
    body: Entity<TextareaState>,
    check: Entity<InputState>,
    quick: Entity<InputState>,
    title: Entity<InputState>,
    instructions: Entity<TextareaState>,
    acceptance: Entity<TextareaState>,
    after: Entity<InputState>,
    retry: Entity<TextareaState>,
    steps: Entity<TextareaState>,
    problem: Entity<TextareaState>,
    launcher: Entity<InputState>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    codex_limit: Entity<InputState>,
    claude_limit: Entity<InputState>,
}
impl Form {
    fn repository_fields(&self) -> [&Entity<InputState>; 4] {
        [&self.path, &self.check, &self.quick, &self.launcher]
    }

    fn focused(&self, w: &Window, cx: &App) -> Option<FocusHandle> {
        use gpui::Focusable;
        [
            &self.title,
            &self.memory_title,
            &self.reference,
            &self.citations,
            &self.after,
            &self.check,
            &self.quick,
            &self.launcher,
            &self.path,
            &self.start,
            &self.end,
            &self.codex_limit,
            &self.claude_limit,
        ]
        .into_iter()
        .map(|f| f.focus_handle(cx))
        .chain(
            [
                &self.instructions,
                &self.body,
                &self.acceptance,
                &self.retry,
                &self.steps,
                &self.problem,
            ]
            .into_iter()
            .map(|f| f.focus_handle(cx)),
        )
        .find(|h| h.is_focused(w))
    }

    fn new(w: &mut Window, cx: &mut Context<Panel>) -> Self {
        let mut text = |name: &'static str, hint: &'static str, rows| {
            cx.new(|cx| {
                let mut input = TextareaState::new(w, cx).rows(rows).placeholder(hint);
                input
                    .set_accessibility(InputAccessibility::new(None).with_label(Some(name.into())));
                input
            })
        };
        let body = text("Record text", "Write or paste plain text", 5);
        let instructions = text("Task context", "What should change and why?", 3);
        let acceptance = text(
            "Acceptance criteria",
            "How will you know the change works?",
            2,
        );
        let steps = text("Review steps", "One action and expected result per line", 3);
        let problem = text(
            "What happened?",
            "The ruler slipped when I rotated the page.",
            4,
        );
        let retry = text(
            "Your answer or retry note",
            "Add context for the next attempt",
            3,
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
            lookup: single("Search project memory", "Find words in sources and specs"),
            memory_title: single("Record title", "What is this about?"),
            reference: single("Source reference or spec key", "Short unique name"),
            citations: single("Source numbers", "For example, 4, 7"),
            body,
            question: single("Foreman question", "What needs my attention?"),
            path: single("Repository folder", "/path/to/project"),
            check: single("Full check", "cargo test --locked"),
            quick: single("Quick check (optional)", "cargo fmt --check"),
            launcher: single("Try command", "open index.html"),
            steps,
            problem,
            title: single("Task title", "Handle empty search results"),
            after: single("Build on task", "Task numbers, e.g. 4, 7"),
            instructions,
            acceptance,
            retry,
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

// These entries live only in this window. A subordinate page must not
// change the scroll position or pagination of the list that opened it.
struct Location {
    screen: Screen,
    scroll: ScrollHandle,
    focus: Option<FocusHandle>,
}

struct Panel {
    store: Store,
    state: State,
    online: bool,
    screen: Screen,
    filter: Filter,
    inbox: inbox::Inbox,
    history: Vec<Location>,
    pending: Option<Act>,
    return_focus: Option<FocusHandle>,
    keep_focus: FocusHandle,
    feedback_focus: FocusHandle,
    discard_focus: FocusHandle,
    try_focus: FocusHandle,
    list_focus: Vec<FocusHandle>,
    left_scroll: ScrollHandle,
    reveal: Option<gpui::ScrollAnchor>,
    selected_row: Option<usize>,
    usage: Option<Provider>,
    repositories: bool,
    dependency: bool,
    parent_focus: FocusHandle,
    project: Option<PathBuf>,
    focus: FocusHandle,
    form: Form,
    review_ui: ReviewUi,
    factory_ui: FactoryUi,
    memory_ui: MemoryUi,
    custom: bool,
    folder_picker: Option<gpui::Task<()>>,
    suggested_check: bool,
    focused_repo_field: Option<gpui::EntityId>,
    reveal_input: std::cell::Cell<Option<gpui::EntityId>>,
    invalid_repo_field: Option<gpui::EntityId>,
    share_hints: bool,
    compare_settings: bool,
    settings_start: Preferences,
    settings_validation: Option<(Entity<InputState>, gpui::ScrollAnchor)>,
    implementer: Provider,
    agents: AgentSettings,
    claude_review_fallback: bool,
    task_research: Option<bool>,
    foreman: Foreman,
    asking: bool,
    answer: Option<String>,
    parallel: bool,
    measurements: HashMap<Provider, Measurement>,
    confirming: Option<u64>,
    retry_note: bool,
    comparison: Option<preview::Comparison>,
    preparing_checks: Option<u64>,
    error: Option<String>,
    notice: Option<String>,
    scroll: ScrollHandle,
    history_rows: HashMap<u64, usize>,
    per_page: usize,
    show_breakdown: bool,
    quit: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<Result<()>>>,
    closing: bool,
    live: bool,
    stamp: Option<SystemTime>,
    displayed_minute: i64,
    hours: shift::Hours,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.review_ui.stop();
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
            inbox: Default::default(),
            history: Vec::new(),
            pending: None,
            return_focus: None,
            keep_focus: cx.focus_handle(),
            feedback_focus: cx.focus_handle(),
            discard_focus: cx.focus_handle(),
            try_focus: cx.focus_handle(),
            list_focus: Vec::new(),
            left_scroll: ScrollHandle::new(),
            reveal: None,
            selected_row: None,
            usage: None,
            repositories: false,
            dependency: false,
            parent_focus: cx.focus_handle(),
            project: None,
            focus,
            form: Form::new(w, cx),
            review_ui: ReviewUi::default(),
            factory_ui: FactoryUi::default(),
            memory_ui: MemoryUi::default(),
            custom: false,
            folder_picker: None,
            suggested_check: false,
            focused_repo_field: None,
            reveal_input: Default::default(),
            invalid_repo_field: None,
            share_hints: false,
            compare_settings: false,
            settings_start: State::default().preferences(),
            settings_validation: None,
            implementer: Provider::Codex,
            agents: AgentSettings::default(),
            claude_review_fallback: false,
            task_research: None,
            foreman: Foreman::Local,
            asking: false,
            answer: None,
            parallel: false,
            measurements: HashMap::new(),
            confirming: None,
            retry_note: false,
            comparison: None,
            preparing_checks: None,
            error: None,
            notice: None,
            scroll: ScrollHandle::new(),
            history_rows: Default::default(),
            per_page: 30,
            show_breakdown: false,
            quit: Arc::new(AtomicBool::new(false)),
            worker: None,
            closing: false,
            live,
            stamp: None,
            displayed_minute: now().div_euclid(60),
            hours: Default::default(),
        };
        // Only user edits emit Change. A suggested full check belongs to one
        // folder, while an explicitly entered command belongs to the draft.
        cx.subscribe(&app.form.check, |p, _, event: &input::InputEvent, cx| {
            if matches!(event, input::InputEvent::Change) && p.suggested_check {
                p.suggested_check = false;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(
            &app.form.path,
            w,
            |p, _, event: &input::InputEvent, w, cx| {
                if matches!(event, input::InputEvent::Change) {
                    if p.suggested_check {
                        p.form.check.update(cx, |s, cx| s.set_value("", w, cx));
                        p.suggested_check = false;
                    }
                    cx.notify();
                }
            },
        )
        .detach();
        for field in app.form.repository_fields() {
            cx.subscribe(field, |p, field, event: &input::InputEvent, cx| {
                if p.screen != Screen::Repository {
                    return;
                }
                let id = field.entity_id();
                if matches!(event, input::InputEvent::Change) && p.invalid_repo_field == Some(id) {
                    p.invalid_repo_field = None;
                    p.error = None;
                    // Removing the banner also moves the field.
                    p.reveal_input.set(Some(id));
                    cx.notify();
                }
            })
            .detach();
        }
        cx.subscribe_in(
            &app.form.lookup,
            w,
            |panel, _, event: &input::InputEvent, w, cx| {
                if matches!(
                    event,
                    input::InputEvent::PressEnter {
                        secondary: false,
                        shift: false
                    }
                ) && panel.screen == Screen::Memory
                {
                    panel.act(Act::Save, w, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &app.form.question,
            w,
            |panel, field, event: &input::InputEvent, w, cx| {
                if matches!(
                    event,
                    input::InputEvent::PressEnter {
                        secondary: false,
                        shift: false
                    }
                ) && panel.screen == Screen::Foreman
                    && panel.live
                    && !panel.asking
                    && let Some(provider) = panel.foreman.provider()
                    && !field.read(cx).value().trim().is_empty()
                    && panel.state.can_ask(provider, now()).is_ok()
                {
                    panel.act(Act::AskForeman(provider), w, cx);
                }
            },
        )
        .detach();
        // Recompute live previews and actions on every edit.
        for field in [
            &app.form.question,
            &app.form.after,
            &app.form.start,
            &app.form.end,
            &app.form.claude_limit,
            &app.form.codex_limit,
        ] {
            cx.subscribe(field, |_, _, event: &input::InputEvent, cx| {
                if matches!(event, input::InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
        }
        cx.subscribe(&app.form.retry, |_, _, event: &input::InputEvent, cx| {
            if matches!(event, input::InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        app.read();
        if live {
            app.restore_view(w, cx);
            app.scan_main(cx);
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

    fn work_finished(&self) -> bool {
        self.worker.is_none() && !self.review_ui.running() && self.preparing_checks.is_none()
    }

    fn close(&mut self, cx: &mut Context<Self>) -> bool {
        self.review_ui.stop();
        if self.work_finished() {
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
                if self.origin() == Screen::Activity && self.state.events != s.events {
                    let retained = |row| ledger::retained_row(&self.state.events, &s.events, row);
                    if let Some(row) = self.selected_row {
                        self.selected_row = retained(row);
                        if let Some(index) = self.selected_row {
                            self.per_page = self.per_page.max(index + 1);
                            self.reveal =
                                Some(gpui::ScrollAnchor::for_handle(self.left_scroll.clone()));
                        } else if let Some(root) = self.history.first_mut() {
                            root.focus = None;
                        }
                    }
                    // The discard dialog points at a different attempt from the
                    // open detail. Both indices belong to the old event list.
                    if let Some(Act::Inspect(id, row)) = self.pending {
                        self.pending = retained(row).map(|index| Act::Inspect(id, index));
                        if self.pending.is_none() {
                            self.notice = Some(
                                "That step is no longer in Activity. Your draft is unchanged."
                                    .into(),
                            );
                        }
                    }
                }
                // The discard button must never retarget a newer private note.
                if self.review_ui.discarding
                    && let Screen::Detail(id) = self.screen
                    && self.state.task(id).ok().map(|t| t.human.revision)
                        != s.task(id).ok().map(|t| t.human.revision)
                {
                    self.review_ui.discarding = false;
                    self.return_focus = Some(self.focus.clone());
                    self.notice = Some(
                        "Feedback changed. Review the latest version before discarding.".into(),
                    );
                }
                self.inbox.update(&s);
                self.state = s;
            }
            Err(e) => {
                // Without a current history we cannot verify the destination.
                if matches!(self.pending, Some(Act::Inspect(..))) {
                    self.pending = None;
                }
                // A queue read failure does not belong to a form field. A
                // subsequent edit must not clear it as a validation message.
                self.invalid_repo_field = None;
                self.error = Some(format!("{e:#}"));
            }
        }
        self.online = self.store.online().unwrap_or(false);
    }
    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.worker.as_ref().is_some_and(|j| j.is_finished()) {
            let result = self.worker.take().unwrap().join();
            if self.closing {
                if self.work_finished() {
                    w.remove_window();
                }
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
            let done = |p: &Self| {
                let tasks = p.state.tasks.iter();
                tasks.filter(|t| t.status == Status::Done).count()
            };
            let before = done(self);
            self.read();
            if done(self) != before {
                self.scan_main(cx);
            }
        }
        let minute = now().div_euclid(60);
        if changed || self.state.active.is_some() || minute != self.displayed_minute {
            self.displayed_minute = minute;
            cx.notify()
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        let value = |f: &Entity<InputState>| f.read(cx).value();
        match self.screen {
            Screen::Memory => self.memory_dirty(cx),
            Screen::Add => {
                !self.memory_ui.selected.is_empty()
                    || !value(&self.form.title).is_empty()
                    || !value(&self.form.after).is_empty()
                    || !self.form.instructions.read(cx).value().is_empty()
                    || !self.form.acceptance.read(cx).value().is_empty()
                    || !self.form.steps.read(cx).value().is_empty()
                    || self.review_ui.guide_from.is_some()
                    || self
                        .task_research
                        .is_some_and(|on| on != self.agents.research)
            }
            Screen::Launcher | Screen::Feedback => self.review_dirty(cx),
            Screen::Settings => {
                let old = &self.settings_start;
                old.implementer != self.implementer
                    || old.parallel != self.parallel
                    || old.agents != self.agents
                    || old.claude_review_fallback != self.claude_review_fallback
                    || old.foreman != self.foreman
                    || value(&self.form.claude_limit).as_str() != old.claude_limit.to_string()
                    || value(&self.form.codex_limit).as_str() != old.codex_limit.to_string()
                    || old.schedule.is_some() != self.custom
                    || old.schedule.as_ref().is_some_and(|s| {
                        value(&self.form.start).as_str() != s.start
                            || value(&self.form.end).as_str() != s.end
                    })
            }
            Screen::Repository => {
                self.share_hints
                    || self
                        .form
                        .repository_fields()
                        .into_iter()
                        .any(|f| !value(f).is_empty())
            }
            Screen::Detail(_) => !self.form.retry.read(cx).value().is_empty(),
            _ => false,
        }
    }

    fn ask_discard(&mut self, cmd: Act, w: &mut Window, cx: &mut Context<Self>) {
        self.pending = Some(cmd);
        // Pointer navigation can take focus before the draft guard opens.
        use gpui::Focusable;
        self.return_focus = Some(if matches!(self.screen, Screen::Detail(_)) {
            self.form.retry.focus_handle(cx)
        } else {
            self.form
                .focused(w, cx)
                .unwrap_or_else(|| match self.screen {
                    Screen::Feedback => self.form.problem.focus_handle(cx),
                    Screen::Launcher => self.form.launcher.focus_handle(cx),
                    _ => self.focus.clone(),
                })
        });
        w.focus(&self.keep_focus, cx);
        cx.notify();
    }

    fn request_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing || self.pending.is_some() {
            return false;
        }
        if self.dirty(cx) {
            self.ask_discard(Act::Close, w, cx);
            return false;
        }
        self.close(cx)
    }

    fn origin(&self) -> Screen {
        self.history.first().map_or(self.screen, |h| h.screen)
    }

    fn pop(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // Escape can beat the next refresh. Remap before popping the Activity
        // origin and clearing the selected attempt in enter.
        if self.selected_row.is_some()
            && self
                .history
                .last()
                .is_some_and(|page| page.screen == Screen::Activity)
        {
            self.read();
        }
        if let Some(mut previous) = self.history.pop() {
            if previous.screen == Screen::Activity
                && let Some(row) = self.selected_row
            {
                // A burst of events can move the row beyond the last render.
                while self.list_focus.len() <= row {
                    self.list_focus.push(cx.focus_handle());
                }
                previous.focus = Some(self.list_focus[row].clone());
            }
            if matches!(previous.screen, Screen::Detail(_)) {
                match self.screen {
                    Screen::Feedback => previous.focus = Some(self.feedback_focus.clone()),
                    Screen::Launcher => previous.focus = Some(self.try_focus.clone()),
                    _ => {}
                }
            }
            self.enter(previous.screen, w, cx);
            self.scroll = previous.scroll;
            if let Some(focus) = previous.focus {
                w.focus(&focus, cx);
            }
        } else if self.screen != Screen::Queue {
            self.go(Screen::Queue, w, cx);
        }
    }

    fn go(&mut self, screen: Screen, w: &mut Window, cx: &mut Context<Self>) {
        let screen = if screen == Screen::Add && self.state.projects.is_empty() {
            Screen::Repository
        } else {
            screen
        };
        if self.screen == screen {
            return;
        }
        if screen == Screen::Settings && self.history.last().is_some_and(|h| h.screen == screen) {
            // The toolbar and Cancel should both return to the repository
            // section that opened the form, without stacking Settings twice.
            self.pop(w, cx);
            return;
        }
        if matches!(screen, Screen::Queue | Screen::Activity) {
            self.history.clear();
            self.per_page = 30;
        } else if matches!(
            self.screen,
            Screen::Queue
                | Screen::Activity
                | Screen::Detail(_)
                | Screen::Factory
                | Screen::Settings
                | Screen::Foreman
        ) {
            if matches!(self.screen, Screen::Queue | Screen::Activity) {
                self.left_scroll = ScrollHandle::new();
            }
            self.history.push(Location {
                screen: self.screen,
                scroll: self.scroll.clone(),
                focus: self
                    .list_focus
                    .iter()
                    .chain([&self.parent_focus])
                    .find(|h| h.is_focused(w))
                    .cloned(),
            });
        }
        if screen == Screen::Settings {
            self.compare_settings = false;
        }
        self.enter(screen, w, cx);
    }

    fn enter(&mut self, screen: Screen, w: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.review_ui.failed_launch = None;
        self.notice = None;
        self.confirming = None;
        self.retry_note = false;
        self.review_ui.discarding = false;
        if self.screen == Screen::Memory || self.screen == Screen::Add {
            self.clear_memory(w, cx);
        }
        if self.screen == Screen::Add {
            self.review_ui.guide_open = false;
            self.review_ui.guide_from = None;
            self.clear_task_form(w, cx);
        }
        if self.screen == Screen::Launcher {
            self.review_ui.launcher = None;
            self.form
                .launcher
                .update(cx, |s, cx| s.set_value("", w, cx));
        }
        if self.screen == Screen::Feedback {
            self.review_ui.editor = None;
            self.form.problem.update(cx, |s, cx| s.set_value("", w, cx));
        }
        if self.screen == Screen::Repository {
            self.folder_picker = None;
            self.reveal_input.set(None);
            self.invalid_repo_field = None;
            self.suggested_check = false;
            self.share_hints = false;
            for f in self.form.repository_fields() {
                f.update(cx, |s, cx| s.set_value("", w, cx));
            }
        }
        self.screen = screen;
        if matches!(screen, Screen::Queue | Screen::Activity) {
            self.selected_row = None;
            self.reveal = None;
        }
        self.repositories = false;
        self.dependency = false;
        self.scroll = ScrollHandle::new();
        w.focus(&self.focus, cx);
        let mut set =
            |f: &Entity<InputState>, value: String| f.update(cx, |s, cx| s.set_value(value, w, cx));
        match screen {
            Screen::Settings => {
                self.settings_start = self.state.preferences();
                self.claude_review_fallback = self.state.claude_review_fallback;
                self.agents = self.state.agents;
                self.foreman = self.state.foreman;
                self.settings_validation = None;
                self.parallel = self.state.parallel;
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
            Screen::Memory if self.state.projects.len() == 1 => {
                if let Err(error) = self.open_memory(0, w, cx) {
                    self.error = Some(error.to_string());
                }
            }
            Screen::Launcher | Screen::Feedback => self.focus_review(w, cx),
            Screen::Repository => self.form.path.update(cx, |s, cx| s.focus(w, cx)),
            Screen::Foreman => {
                self.foreman = self.state.foreman;
            }
            Screen::Add => {
                self.implementer = self.state.implementer;
                self.agents = self.state.agents;
                self.task_research = None;
                if self.project.is_none() {
                    self.project = self.state.projects.first().map(|p| p.root.clone());
                }
                self.reset_route();
                self.form.title.update(cx, |s, cx| s.focus(w, cx));
            }
            Screen::Detail(id) => {
                self.form.retry.update(cx, |s, cx| s.set_value("", w, cx));
                if self.state.task(id).is_ok_and(|t| {
                    t.needs_input()
                        && preview::question(t)
                            .and_then(crate::design::split)
                            .is_none()
                }) {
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
        for f in [
            &self.form.instructions,
            &self.form.acceptance,
            &self.form.steps,
        ] {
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
        // Drop the receiver on exit or another Browse to ignore late replies.
        self.folder_picker = Some(cx.spawn_in(w, async move |this, cx| {
            let path = choose.await;
            let _ = this.update_in(cx, |p, w, cx| {
                if p.screen != Screen::Repository || p.pending.is_some() || p.closing {
                    return;
                }
                match path {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        let folder = &paths[0];
                        p.form
                            .path
                            .update(cx, |s, cx| s.set_value(folder.display().to_string(), w, cx));
                        if p.suggested_check || p.form.check.read(cx).value().is_empty() {
                            let guess = check_suggestion(folder);
                            p.suggested_check = !guess.is_empty();
                            p.form.check.update(cx, |s, cx| s.set_value(guess, w, cx));
                        }
                        p.reveal_input.set(Some(p.form.check.entity_id()));
                        p.form.check.update(cx, |s, cx| s.focus(w, cx));
                    }
                    Ok(Ok(_)) => return,
                    _ => {
                        p.error = Some(
                            "Could not open the folder picker. Enter the path instead.".into(),
                        );
                        p.invalid_repo_field = Some(p.form.path.entity_id());
                        p.reveal_input.set(p.invalid_repo_field);
                        p.form.path.update(cx, |s, cx| s.focus(w, cx));
                    }
                }
                cx.notify()
            });
        }));
    }

    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let value = |f: &Entity<InputState>| f.read(cx).value().trim().to_string();
        match self.screen {
            Screen::Launcher | Screen::Feedback => self.save_review(w, cx)?,
            Screen::Settings => {
                let edited = match self.settings_draft(cx) {
                    Ok(edited) => edited,
                    Err(field) => {
                        // Reveal the inline correction after the field has been laid out.
                        field.update(cx, |s, cx| s.focus(w, cx));
                        let anchor = gpui::ScrollAnchor::for_handle(self.scroll.clone());
                        self.settings_validation = Some((field, anchor.clone()));
                        w.on_next_frame(move |w, cx| anchor.scroll_to(w, cx));
                        return Ok(());
                    }
                };
                self.store.configure(&self.settings_start, edited)?;
                self.pop(w, cx);
                self.notice = Some("Settings saved.".into());
            }
            Screen::Repository => {
                let path = value(&self.form.path);
                let check = value(&self.form.check);
                let quick = value(&self.form.quick);
                let cmd = value(&self.form.launcher);
                if path.is_empty() {
                    self.invalid_repo_field = Some(self.form.path.entity_id());
                    self.form.path.update(cx, |s, cx| s.focus(w, cx));
                    anyhow::bail!("Enter a folder path or choose Browse.");
                }
                if check.is_empty() {
                    self.invalid_repo_field = Some(self.form.check.entity_id());
                    self.form.check.update(cx, |s, cx| s.focus(w, cx));
                    anyhow::bail!("Enter a full check command, such as cargo test.");
                }
                // Use the registration validators to identify the field to correct.
                for (field, name, command) in [
                    (&self.form.check, "full check", &check),
                    (&self.form.quick, "quick check", &quick),
                ] {
                    if !command.is_empty()
                        && let Err(e) = crate::check::checked_args(command, None)
                    {
                        self.invalid_repo_field = Some(field.entity_id());
                        field.update(cx, |s, cx| s.focus(w, cx));
                        return Err(e.context(format!("Edit the {name} command")));
                    }
                }
                if !cmd.is_empty()
                    && let Err(e) = crate::launch::validate(&cmd)
                {
                    self.invalid_repo_field = Some(self.form.launcher.entity_id());
                    self.form.launcher.update(cx, |s, cx| s.focus(w, cx));
                    return Err(e.context("Edit the Try command"));
                }
                let project = self
                    .store
                    .register_project(
                        Path::new(&path),
                        &check,
                        (!quick.is_empty()).then_some(&quick),
                        self.share_hints,
                        (!cmd.is_empty()).then_some(&cmd),
                    )
                    .inspect_err(|_| {
                        self.invalid_repo_field = Some(self.form.path.entity_id());
                        self.form.path.update(cx, |s, cx| s.focus(w, cx));
                    })?;
                self.project = Some(project.root);
                self.read();
                self.go(Screen::Add, w, cx);
                self.notice = Some(if !quick.is_empty() && project.quick.is_none() {
                    "Checks match. Only the full check is configured.".into()
                } else {
                    "Repository connected. Create a task.".into()
                });
            }
            Screen::Add => {
                let title = value(&self.form.title);
                if title.is_empty() {
                    self.form.title.update(cx, |s, cx| s.focus(w, cx));
                    anyhow::bail!("Enter a task title.");
                }
                let prompt = self.form.instructions.read(cx).value().to_string();
                let parent = value(&self.form.after);
                let parents = forms::prerequisites(&parent).inspect_err(|_| {
                    self.dependency = true;
                    self.form.after.update(cx, |s, cx| s.focus(w, cx));
                })?;
                let criteria = self.form.acceptance.read(cx).value().trim().to_string();
                let steps = self
                    .form
                    .steps
                    .read(cx)
                    .value()
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let t = self.store.submit(Submission {
                    steps: &steps,
                    specs: &self.memory_ui.selected,
                    guide_from: self.review_ui.guide_from,
                    repo: self.project.as_deref(),
                    title: &title,
                    prompt: if prompt.trim().is_empty() {
                        &title
                    } else {
                        &prompt
                    },
                    acceptance: (!criteria.is_empty()).then_some(&criteria),
                    after: parents.first().copied(),
                    also_after: parents.get(1..).unwrap_or_default(),
                    route: (!self.factory_ui.expected.is_empty())
                        .then_some(self.factory_ui.route.as_str()),
                    expect_factory: Some(&self.factory_ui.expected),
                    expected: Some(self.implementer),
                    expect_review: Some(self.draft_review(cx)),
                    expect_research: Some(self.task_research.unwrap_or(self.agents.research)),
                    research: self.task_research,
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
        if self.closing {
            return;
        }
        // A click can beat the next refresh. Never discard the draft for a
        // destination that has already fallen out of the bounded history.
        if matches!(cmd, Act::Discard) && matches!(self.pending, Some(Act::Inspect(..))) {
            self.read();
            if self.pending.is_none() {
                cx.notify();
                return;
            }
        }
        let cmd = if let Some(target) = self.pending {
            match cmd {
                Act::Stay | Act::Home => {
                    self.pending = None;
                    let handle = self
                        .return_focus
                        .take()
                        .unwrap_or_else(|| self.focus.clone());
                    w.focus(&handle, cx);
                    cx.notify();
                    return;
                }
                Act::Discard => {
                    self.pending = None;
                    self.return_focus = None;
                    target
                }
                _ => return,
            }
        } else {
            let leaves = match cmd {
                Act::Home => {
                    self.confirming.is_none()
                        && !self.repositories
                        && !self.dependency
                        && !self.review_ui.guide_open
                        && !self.review_ui.discarding
                }
                Act::Review(ReviewAct::Configure(_))
                | Act::Factory(FactoryAct::Open(_))
                | Act::Memory(MemoryAct::Open(_) | MemoryAct::Projects | MemoryAct::Capture(_)) => {
                    true
                }
                Act::Go(target) => target != self.screen,
                Act::Inspect(id, _) => self.screen != Screen::Detail(id),
                Act::Pick(_)
                | Act::LinkedQueue(_)
                | Act::CancelForm
                | Act::ReloadSettings
                | Act::Close => true,
                _ => false,
            };
            if leaves && self.dirty(cx) {
                self.ask_discard(cmd, w, cx);
                return;
            }
            cmd
        };
        // Comparing choices is a view change. Keep any validation or save error visible.
        if !matches!(cmd, Act::CompareSettings) {
            self.error = None;
            self.invalid_repo_field = None;
            self.review_ui.failed_launch = None;
            self.notice = None;
        }
        let previous = self.view_url();
        if let Err(e) = self.handle(cmd, w, cx) {
            self.error = Some(format!("{e:#}"));
            if self.screen == Screen::Repository && self.invalid_repo_field.is_some() {
                self.reveal_input.set(self.invalid_repo_field);
            } else {
                self.scroll.set_offset(point(px(0.), px(0.)));
            }
        }
        if self.live && previous != self.view_url() && self.save_view().is_err() {
            self.notice = Some("Couldn’t save the selected view.".into());
        }
        self.read();
        cx.notify();
    }

    fn show_claude(&self) -> bool {
        self.state.uses_claude()
            || self.state.foreman == Foreman::Claude
            || (matches!(self.screen, Screen::Settings | Screen::Add)
                && self.implementer == Provider::Claude)
    }

    fn measuring(&self, provider: Provider) -> bool {
        matches!(
            self.measurements.get(&provider),
            Some(Measurement::Checking)
        ) || self.state.running().any(|a| {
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
        match cmd {
            Act::Go(screen) => {
                // A CLI edit can land just before a click, between refreshes.
                // Start a new draft from the current snapshot without replacing an open one.
                if screen != self.screen
                    && matches!(
                        screen,
                        Screen::Settings | Screen::Add | Screen::Foreman | Screen::Memory
                    )
                {
                    self.read();
                    if self.error.is_some() {
                        return Ok(());
                    }
                }
                self.go(screen, w, cx);
            }
            Act::Review(action) => self.handle_review(action, w, cx)?,
            Act::Factory(a) => self.handle_factory(a, w, cx)?,
            Act::Memory(a) => self.handle_memory(a, w, cx)?,
            Act::Home if self.screen == Screen::Memory && self.memory_ui.nested() => {
                self.back_memory(w, cx)?
            }
            Act::Save if self.screen == Screen::Memory => self.save_memory(w, cx)?,
            Act::Home if self.screen == Screen::Factory && self.factory_ui.nested() => {
                self.handle_factory(FactoryAct::Back, w, cx)?
            }
            Act::Home if self.review_ui.discarding => {
                self.handle_review(ReviewAct::CancelDiscard, w, cx)?
            }
            Act::Home if self.review_ui.guide_open => {
                self.review_ui.guide_open = false;
                self.form.title.update(cx, |s, cx| s.focus(w, cx));
            }
            Act::CompareSettings => self.compare_settings = !self.compare_settings,
            Act::ReloadSettings => {
                self.read();
                if self.error.is_none() {
                    self.enter(Screen::Settings, w, cx);
                }
            }
            Act::Inspect(id, index) => {
                let screen = Screen::Detail(id);
                let opening = !matches!(self.screen, Screen::Detail(_) | Screen::Feedback);
                let scrolled = self.scroll.offset().y < px(0.);
                self.selected_row = Some(index);
                self.per_page = self.per_page.max(index + 1);
                if opening {
                    self.go(screen, w, cx);
                    if scrolled || index > 3 {
                        // The wide list has taller rows than the original one.
                        // Let GPUI resolve the position after it has laid out.
                        self.reveal =
                            Some(gpui::ScrollAnchor::for_handle(self.left_scroll.clone()));
                    }
                } else if self.screen != screen {
                    // Selecting a sibling in the list is a new inspection.
                    self.history.truncate(1);
                    self.enter(screen, w, cx);
                }
                if let Some(root) = self.history.first_mut() {
                    root.focus = self.list_focus.get(index).cloned();
                }
            }
            Act::Home if self.confirming.is_some() => {
                self.confirming = None;
                w.focus(&self.focus, cx);
            }
            Act::Home if self.repositories => self.repositories = false,
            Act::Home if self.dependency => {
                self.dependency = false;
                self.form.title.update(cx, |s, cx| s.focus(w, cx));
            }
            Act::Home if self.screen == Screen::Queue && self.usage.is_some() => self.usage = None,
            Act::Home | Act::CancelForm => self.pop(w, cx),
            // Dismiss removes the focused button. Return keyboard actions to the panel.
            Act::Dismiss => w.focus(&self.focus, cx),
            Act::Usage(provider) => {
                self.usage = (self.usage != Some(provider)).then_some(provider);
            }
            Act::Repositories => self.repositories = !self.repositories,
            Act::Dependency => {
                self.dependency = !self.dependency;
                if self.dependency {
                    self.form.after.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            Act::Close => {
                if self.close(cx) {
                    w.remove_window();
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
            Act::Parallel(enabled) => self.parallel = enabled,
            Act::Research(enabled) => self.agents.research = enabled,
            Act::TaskResearch(enabled) => self.task_research = Some(enabled),
            Act::IncludeWorkflows(enabled) => self.agents.include_workflows = enabled,
            Act::ReviewMode(mode) => self.agents.review = mode,
            Act::ReviewFallback(on) => self.claude_review_fallback = on,
            Act::ToggleDesign | Act::ResizeDesign => {
                if let Some(preview) = &mut self.comparison {
                    if matches!(cmd, Act::ToggleDesign) {
                        preview.open = !preview.open;
                    } else {
                        preview.large = !preview.large;
                    }
                }
            }
            Act::Foreman(mode) => self.foreman = mode,
            Act::AskForeman(provider) => self.ask_foreman(provider, w, cx)?,
            Act::CopyBrief => {
                let snapshot = self.state.brief(self.online, None, now())?;
                cx.write_to_clipboard(ClipboardItem::new_string(snapshot.lines().join("\n")));
                self.notice = Some("Brief copied. Task text and logs stay private.".into());
            }
            Act::Implementer(provider) => {
                self.implementer = provider;
                if self.screen == Screen::Add {
                    self.agents = self.state.agents;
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
            Act::Save if self.screen == Screen::Add && self.changed_agents() => {
                // The visible confirmation is also mandatory for Command-Return.
                // A change between this check and submission is caught by Store.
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
                            && self.form.after.read(cx).value().is_empty()
                            && self.form.steps.read(cx).value().is_empty()
                            && self.review_ui.guide_from.is_none()
                            && self.memory_ui.selected.is_empty(),
                        "Clear the draft or cancel it before switching repositories."
                    );
                }
                if self.project.as_ref() != Some(selected) {
                    self.project = Some(selected.clone());
                    self.memory_ui = MemoryUi::default();
                    self.reset_route();
                }
                self.repositories = false;
                self.form.title.update(cx, |s, cx| s.focus(w, cx));
            }
            Act::Hours(custom) => self.custom = custom,
            Act::ShareHints(value) => self.share_hints = value,
            Act::Pick(filter) | Act::LinkedQueue(filter) => {
                if matches!(cmd, Act::LinkedQueue(_)) {
                    self.confirming = None;
                    self.usage = None;
                    self.scroll = ScrollHandle::new();
                    w.focus(&self.focus, cx);
                }
                if self.screen != Screen::Queue {
                    self.go(Screen::Queue, w, cx);
                }
                self.filter = filter;
                self.inbox.later = false;
                if matches!(cmd, Act::Pick(_)) && filter != Filter::Current && self.live {
                    self.scan_main(cx);
                }
                self.per_page = 30;
            }
            Act::Cancel(id) => {
                self.confirming = Some(id);
                w.focus(&self.keep_focus, cx);
            }
            Act::Confirm(id) if self.confirming == Some(id) => {
                self.store.cancel(id)?;
                self.go(Screen::Queue, w, cx);
                self.notice = Some(format!("Cancelled task #{id}. Its files stay on disk."));
            }
            Act::Retry(id) => self.retry(id, w, cx)?,
            Act::RetryNote => {
                self.retry_note = !self.retry_note;
                if self.retry_note {
                    self.form.retry.update(cx, |s, cx| s.focus(w, cx));
                } else {
                    w.focus(&self.focus, cx);
                }
            }
            Act::CheckEdits(id) => {
                ensure!(
                    self.form.retry.read(cx).value().trim().is_empty(),
                    "Finish your note first"
                );
                ensure!(
                    self.preparing_checks.is_none(),
                    "Wait for the current snapshot to finish"
                );
                self.prepare_checks(id, w, cx);
            }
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
            Act::ToggleBreakdown => self.show_breakdown = !self.show_breakdown,
            Act::ToggleLater => {
                self.inbox.later = !self.inbox.later;
            }
            Act::RevealProof(id, index, at) => {
                let task = self.state.task(id)?;
                let path = task
                    .verification
                    .recent
                    .get(index)
                    .filter(|r| r.at == at)
                    .and_then(|r| self.store.proof_dir(id, r))
                    .context("Check files unavailable. Inspect the check logs.")?;
                cx.reveal_path(&path);
            }
            Act::Regression(id) => self.create_regression(id, cx),
            Act::More => self.per_page += 30,
            Act::MoreHistory(id) => *self.history_rows.entry(id).or_insert(6) += 6,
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

#[cfg(all(test, feature = "ui-tests"))]
#[gpui::test]
fn connect_tracks_suggestions_across_folder_changes(cx: &mut gpui::TestAppContext) {
    use gpui::Focusable;
    let tmp = tempfile::tempdir().unwrap();
    let rust = tmp
        .path()
        .join("fictional workspace with a long repository folder name for rust");
    let node = tmp.path().join("node");
    for (folder, marker) in [(&rust, "Cargo.toml"), (&node, "package.json")] {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join(marker), "").unwrap();
    }
    let store = Store::open(Some(tmp.path().join("queue"))).unwrap();
    cx.update(init);
    let mut editor = None;
    let (_root, cx) = cx.add_window_view(|w, cx| {
        let panel = cx.new(|cx| Panel::new(store.clone(), false, w, cx));
        editor = Some(panel.clone());
        Root::new(panel, w, cx)
    });
    let panel = editor.unwrap();
    cx.simulate_resize(gpui::size(px(320.), px(454.)));
    let (path, check, quick, launcher) = panel.read_with(cx, |p, _| {
        (
            p.form.path.clone(),
            p.form.check.clone(),
            p.form.quick.clone(),
            p.form.launcher.clone(),
        )
    });
    let assert_visible =
        |cx: &mut gpui::VisualTestContext, field: &Entity<InputState>, error: bool| {
            cx.run_until_parked();
            cx.update(|w, cx| {
                w.simulate_next_frame(cx);
                assert!(field.focus_handle(cx).is_focused(w));
            });
            cx.run_until_parked();
            let viewport = panel.read_with(cx, |p, _| p.scroll.bounds());
            let visible = |bounds: gpui::Bounds<gpui::Pixels>| {
                assert!(
                    bounds.size.height > px(0.)
                        && bounds.top() >= viewport.top()
                        && bounds.bottom() <= viewport.bottom(),
                    "{bounds:?} outside {viewport:?}"
                );
            };
            visible(field.read_with(cx, |s, _| s.input_bounds()));
            if error && cfg!(debug_assertions) {
                visible(cx.debug_bounds("repository-error").unwrap());
            }
        };
    cx.update(|w, cx| panel.update(cx, |p, cx| p.go(Screen::Repository, w, cx)));
    assert_visible(cx, &path, false);
    let browse = |cx: &mut gpui::VisualTestContext, folder: Option<&Path>| {
        cx.update(|w, cx| panel.update(cx, |p, cx| p.act(Act::Browse, w, cx)));
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| folder.map(|path| vec![path.to_owned()]));
        cx.run_until_parked();
        panel.read_with(cx, |p, cx| p.form.check.read(cx).value())
    };
    assert_eq!(browse(cx, Some(&rust)), "cargo test");
    assert_visible(cx, &check, false);
    assert_eq!(browse(cx, None), "cargo test");
    assert_eq!(browse(cx, Some(&node)), "npm test");
    assert_eq!(browse(cx, Some(tmp.path())), "");
    assert_eq!(browse(cx, Some(&rust)), "cargo test");

    let edit = |cx: &mut gpui::VisualTestContext, field: &Entity<InputState>, value: &str| {
        cx.update(|w, cx| field.update(cx, |s, cx| s.replace_all(value.to_owned(), w, cx)));
        cx.run_until_parked();
    };
    edit(cx, &path, "");
    cx.simulate_keystrokes("cmd-enter");
    assert_visible(cx, &path, true);
    assert!(panel.read_with(cx, |p, _| p.error.is_some()));
    edit(cx, &path, node.to_str().unwrap());
    assert!(panel.read_with(cx, |p, _| p.error.is_none()));
    assert_visible(cx, &path, false);
    assert!(check.read_with(cx, |s, _| s.value().is_empty()));
    assert_eq!(browse(cx, Some(&rust)), "cargo test");
    edit(cx, &quick, "cargo fmt --check");
    edit(cx, &launcher, "open index.html");
    edit(cx, &check, "./verify");
    assert_eq!(browse(cx, Some(&node)), "./verify");
    // A typed value matching the original guess is still an explicit choice.
    edit(cx, &check, "npm test");
    assert_eq!(browse(cx, Some(&rust)), "npm test");
    assert_eq!(quick.read_with(cx, |s, _| s.value()), "cargo fmt --check");
    assert_eq!(launcher.read_with(cx, |s, _| s.value()), "open index.html");

    edit(cx, &check, "cargo test && cargo build");
    cx.simulate_keystrokes("tab tab");
    assert_visible(cx, &launcher, false);
    cx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.act(Act::ShareHints(true), w, cx);
            p.act(Act::Save, w, cx);
            assert!(p.error.as_deref().is_some_and(|e| e.contains("full check")));
        });
    });
    assert_visible(cx, &check, true);
    assert_eq!(browse(cx, None), "cargo test && cargo build");
    assert_eq!(path.read_with(cx, |s, _| s.value()), rust.to_str().unwrap());
    assert!(panel.read_with(cx, |p, _| p.share_hints));
    assert!(store.read().unwrap().projects.is_empty());

    edit(cx, &check, "cargo test");
    assert_eq!(path.read_with(cx, |s, _| s.value()), rust.to_str().unwrap());
    assert!(panel.read_with(cx, |p, _| p.share_hints));
    cx.update(|w, cx| panel.update(cx, |p, cx| p.act(Act::ShareHints(false), w, cx)));
    assert!(!panel.read_with(cx, |p, _| p.share_hints));

    cx.simulate_resize(gpui::size(px(396.), px(454.)));
    for (field, correction) in [
        (&quick, "cargo fmt --check"),
        (&launcher, "open index.html"),
    ] {
        edit(cx, field, "unclosed '");
        cx.simulate_keystrokes("cmd-enter");
        assert_visible(cx, field, true);
        edit(cx, field, correction);
        assert_visible(cx, field, false);
        assert!(panel.read_with(cx, |p, _| p.error.is_none()));
    }
    // A nonempty folder can still fail Git validation. The correction must
    // follow the folder, even after submitting from the bottom of the form.
    cx.simulate_keystrokes("cmd-enter");
    assert_visible(cx, &path, true);
    assert!(panel.read_with(cx, |p, _| p.error.as_deref().unwrap().contains("Git")));
    edit(cx, &path, node.to_str().unwrap());
    assert!(panel.read_with(cx, |p, _| p.error.is_none()));
    assert_visible(cx, &path, false);
    cx.update(|w, cx| panel.update(cx, |p, cx| p.act(Act::ShareHints(true), w, cx)));

    // A late reply from an abandoned draft must not populate its replacement.
    cx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.act(Act::Browse, w, cx);
            p.act(Act::CancelForm, w, cx);
            p.act(Act::Discard, w, cx);
            p.go(Screen::Repository, w, cx);
        });
    });
    cx.simulate_path_prompt_response(|_| Some(vec![node.clone()]));
    cx.run_until_parked();
    assert!(!panel.read_with(cx, |p, _| p.share_hints));
    assert!(path.read_with(cx, |s, _| s.value().is_empty()));
    assert!(check.read_with(cx, |s, _| s.value().is_empty()));
    assert_eq!(browse(cx, Some(&rust)), "cargo test");
    assert!(store.read().unwrap().projects.is_empty());
}
