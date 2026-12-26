//! Transient owner inputs. Only Store::record can change a saved review.
use super::*;
use crate::{Project, ReviewEdit, Screenshot, Task};
use anyhow::bail;

#[derive(Clone, Copy)]
pub(super) enum ReviewAct {
    Configure(usize),
    Example(usize),
    ClearCommand,
    Launch(u64),
    Stop,
    ShowLog(u64),
    Toggle(usize),
    Pin,
    Accept,
    Restart,
    Defer,
    Edit,
    Step(usize),
    PickImage,
    PasteImage,
    ClearImage,
    RevealImage,
    Confirm(u64, u64),
    DiscardDraft,
    RemoveDraft(u64, u64),
    CancelDiscard,
    Options,
    Reuse(Option<u64>),
}

pub(super) struct Editor {
    pub task: Task,
    pub step: usize,
    initial_step: usize,
    pub screenshot: Screenshot,
    picker: Option<Arc<()>>,
}

impl Editor {
    pub fn note(&self) -> &str {
        self.task.human.draft.as_ref().map_or("", |d| &d.note)
    }
}

#[derive(Default)]
pub(super) struct ReviewUi {
    pub editor: Option<Editor>,
    pub launcher: Option<Project>,
    launcher_changes: Option<gpui::Subscription>,
    pub examples: Vec<(&'static str, &'static str, String)>,
    pub guide_open: bool,
    pub guide_from: Option<u64>,
    pub discarding: bool,
    pub failed_launch: Option<u64>,
    job: Option<(u64, Arc<AtomicBool>)>,
}

// Suggest a scheme only on an explicit setup request. No project code
// runs here. The suggestion is editable and never saved automatically.
fn ios_example(root: &Path) -> String {
    let mut projects = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "xcodeproj"));
    let path = projects.next();
    let scheme = path
        .as_deref()
        .filter(|_| projects.next().is_none())
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .filter(|s| !s.starts_with('-') && !s.chars().any(char::is_control))
        .unwrap_or("MyApp");
    let scheme = shlex::try_quote(scheme).unwrap_or_else(|_| "MyApp".into());
    format!("try-ios {scheme} \"iPhone 17\"")
}

impl ReviewUi {
    pub fn stop(&self) {
        if let Some((_, flag)) = &self.job {
            flag.store(true, Ordering::Release);
        }
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    pub fn running_task(&self) -> Option<u64> {
        self.job.as_ref().map(|(id, _)| *id)
    }
}

impl Panel {
    pub(super) fn review_dirty(&self, cx: &App) -> bool {
        let flow = &self.review_ui;
        flow.launcher.as_ref().is_some_and(|p| {
            self.form.launcher.read(cx).value().as_str()
                != p.try_command.as_deref().unwrap_or_default()
        }) || flow.editor.as_ref().is_some_and(|e| {
            self.form.problem.read(cx).value().as_str() != e.note()
                || e.step != e.initial_step
                || !matches!(e.screenshot, Screenshot::Keep)
        })
    }

    pub(super) fn focus_review(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = &self.review_ui.launcher {
            self.form.launcher.update(cx, |s, cx| {
                s.set_value(project.try_command.clone().unwrap_or_default(), w, cx);
                s.focus(w, cx);
            });
        } else if let Some(editor) = &self.review_ui.editor {
            self.form.problem.update(cx, |s, cx| {
                s.set_value(editor.note().to_owned(), w, cx);
                s.focus(w, cx);
            });
        }
    }

    pub(super) fn save_review(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        if let Some(project) = &self.review_ui.launcher {
            let cmd = self.form.launcher.read(cx).value();
            let cmd = cmd.trim();
            if let Err(error) = self.store.set_launcher(
                &project.root,
                project.try_command.as_deref(),
                (!cmd.is_empty()).then_some(cmd),
            ) {
                self.form.launcher.update(cx, |s, cx| s.focus(w, cx));
                return Err(error);
            }
            self.read();
            self.pop(w, cx);
        } else if let Some(editor) = &self.review_ui.editor {
            let note = self.form.problem.read(cx).value().to_string();
            if note.trim().is_empty() {
                self.form.problem.update(cx, |s, cx| s.focus(w, cx));
                bail!("Describe what happened before previewing the fix.");
            }
            self.store.record(
                &editor.task,
                ReviewEdit::Draft {
                    step: editor.step,
                    note,
                    screenshot: editor.screenshot.clone(),
                },
            )?;
            self.read();
            self.pop(w, cx);
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        Ok(())
    }

    fn pick_image(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.review_ui.editor else {
            return;
        };
        // A new picker or a reopened editor supersedes this request, even on the same task.
        let request = Arc::new(());
        editor.picker = Some(request.clone());
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Attach local screenshot".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let paths = selection.await;
            let _ = this.update(cx, |p, cx| {
                if let Some(editor) = &mut p.review_ui.editor
                    && editor
                        .picker
                        .as_ref()
                        .is_some_and(|pending| Arc::ptr_eq(pending, &request))
                {
                    editor.picker = None;
                    match paths {
                        Ok(Ok(Some(files))) if !files.is_empty() => {
                            editor.screenshot = Screenshot::Select(files[0].clone())
                        }
                        Ok(Ok(_)) => {}
                        _ => {
                            p.error = Some(
                                "Could not open the picker. Try again or paste a PNG or JPEG."
                                    .into(),
                            )
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn launch(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            !self.review_ui.running(),
            "Stop the current Try command first"
        );
        let trial = self.store.trial(&self.state, id)?;
        let flag = Arc::new(AtomicBool::new(false));
        self.review_ui.job = Some((id, flag.clone()));
        let store = self.store.clone();
        cx.spawn_in(w, async move |this, cx| {
            let stop = flag.clone();
            let result = blocking::unblock(move || store.launch(&trial, &stop)).await;
            let _ = this.update_in(cx, |p, w, cx| {
                p.review_ui.job = None;
                if p.closing {
                    if p.work_finished() {
                        w.remove_window();
                    }
                    return;
                }
                if flag.load(Ordering::Acquire) {
                    p.notice = Some(format!("Stopped the Try command for #{id}."));
                } else if let Err(e) = result {
                    if let Some(failure) = e.downcast_ref::<crate::launch::LaunchExit>() {
                        p.review_ui.failed_launch = Some(id);
                        p.error = Some(format!("Try for #{id} exited with code {}.", failure.code));
                    } else {
                        p.error = Some(format!("Try failed for #{id}. {e:#}"));
                    }
                    p.scroll.set_offset(point(px(0.), px(0.)));
                } else {
                    p.notice = Some(format!("Try command finished for #{id}."));
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    pub(super) fn handle_review(
        &mut self,
        cmd: ReviewAct,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use ReviewAct::*;
        match cmd {
            Configure(index) => {
                let project = self
                    .state
                    .projects
                    .get(index)
                    .context("Select a connected project")?;
                self.review_ui.examples = vec![
                    ("example-ios", "iOS Simulator", ios_example(&project.root)),
                    ("example-web", "Static page", "open index.html".into()),
                    ("example-rust", "Rust app", "cargo run --locked".into()),
                ];
                self.review_ui.launcher = Some(project.clone());
                self.review_ui.launcher_changes = Some(cx.subscribe(
                    &self.form.launcher,
                    |panel, _, event: &input::InputEvent, cx| {
                        if panel.screen == Screen::Launcher
                            && matches!(event, input::InputEvent::Change)
                        {
                            cx.notify();
                        }
                    },
                ));
                self.go(Screen::Launcher, w, cx);
            }
            Example(_) | ClearCommand => {
                let value = if let Example(i) = cmd {
                    self.review_ui
                        .examples
                        .get(i)
                        .context("Choose a Try example")?
                        .2
                        .clone()
                } else {
                    String::new()
                };
                self.form.launcher.update(cx, |s, cx| {
                    // Keep the previous draft in the input’s undo history.
                    s.replace_all(value, w, cx);
                    s.focus(w, cx);
                });
                self.scroll.set_offset(point(px(0.), px(0.)));
            }
            Launch(id) => self.launch(id, w, cx)?,
            Stop => self.review_ui.stop(),
            ShowLog(id) => {
                let log = self.store.logs(id).join("try.log");
                ensure!(log.is_file(), "The Try log is no longer available.");
                cx.reveal_path(&log);
            }
            Options => {
                self.review_ui.guide_open = !self.review_ui.guide_open;
                if self.review_ui.guide_open && self.review_ui.guide_from.is_none() {
                    self.form.steps.update(cx, |s, cx| s.focus(w, cx));
                } else {
                    self.form.title.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            Reuse(id) => {
                ensure!(
                    self.form.steps.read(cx).value().trim().is_empty(),
                    "Clear the custom steps before choosing a saved guide."
                );
                self.review_ui.guide_from = id;
                if id.is_none() {
                    self.form.steps.update(cx, |s, cx| s.focus(w, cx));
                } else {
                    // The selected button leaves the tree. Keep the keyboard
                    // shortcut attached to the draft's focus scope.
                    self.form.title.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            Step(n) => {
                if let Some(editor) = &mut self.review_ui.editor {
                    editor.step = n;
                    self.form.problem.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            PickImage => self.pick_image(w, cx),
            PasteImage => {
                let editor = self
                    .review_ui
                    .editor
                    .as_mut()
                    .context("Open a feedback draft")?;
                let image = cx
                    .read_from_clipboard()
                    .and_then(|item| {
                        item.into_entries().find_map(|entry| match entry {
                            gpui::ClipboardEntry::Image(image)
                                if matches!(
                                    image.format,
                                    gpui::ImageFormat::Png | gpui::ImageFormat::Jpeg
                                ) =>
                            {
                                Some(image)
                            }
                            _ => None,
                        })
                    })
                    .context("Copy a PNG or JPEG, then use Paste image.")?;
                ensure!(
                    image.bytes.len() as u64 <= crate::capture::MAX_BYTES,
                    "Paste an image up to 12 MB."
                );
                editor.picker = None;
                editor.screenshot = Screenshot::Pasted(Arc::new(image.bytes));
                self.form.problem.update(cx, |s, cx| s.focus(w, cx));
            }
            ClearImage => {
                if let Some(editor) = &mut self.review_ui.editor {
                    editor.picker = None;
                    editor.screenshot = Screenshot::Remove;
                    self.form.problem.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            _ => {
                let Screen::Detail(id) = self.screen else {
                    bail!("Open the finished task first")
                };
                let task = self.state.task(id)?;
                task.finished_commit()?;
                let edit = match cmd {
                    Toggle(n) => ReviewEdit::Step(n, !task.human.passed.contains(&n)),
                    Pin => ReviewEdit::SaveGuide(!task.human.saved),
                    Accept => ReviewEdit::Accept,
                    Restart => ReviewEdit::Restart,
                    Defer => ReviewEdit::Defer(!task.human.deferred),
                    Confirm(parent, revision) if parent == id && !self.review_ui.discarding => {
                        ReviewEdit::QueueFix(revision)
                    }
                    RemoveDraft(parent, revision)
                        if parent == id
                            && revision == task.human.revision
                            && self.review_ui.discarding =>
                    {
                        ReviewEdit::Discard
                    }
                    Edit => {
                        let step = task
                            .human
                            .draft
                            .as_ref()
                            .map(|d| d.step)
                            .unwrap_or_else(|| {
                                (1..=task.guide().len())
                                    .find(|i| !task.human.passed.contains(i))
                                    .unwrap_or(1)
                            });
                        self.review_ui.editor = Some(Editor {
                            task: task.clone(),
                            step,
                            initial_step: step,
                            screenshot: Screenshot::Keep,
                            picker: None,
                        });
                        self.go(Screen::Feedback, w, cx);
                        return Ok(());
                    }
                    RevealImage => {
                        let path = self
                            .store
                            .screenshot(task)
                            .filter(|p| p.is_file())
                            .context("Screenshot unavailable. Check the local copy on this Mac.")?;
                        cx.reveal_path(&path);
                        return Ok(());
                    }
                    DiscardDraft | CancelDiscard => {
                        self.review_ui.discarding = matches!(cmd, DiscardDraft);
                        w.focus(
                            if self.review_ui.discarding {
                                &self.keep_focus
                            } else {
                                &self.discard_focus
                            },
                            cx,
                        );
                        return Ok(());
                    }
                    _ => bail!("Review changed. Open the task again."),
                };
                self.store.record(task, edit)?;
                self.review_ui.discarding = false;
                if !matches!(cmd, Toggle(_) | Pin) {
                    w.focus(&self.focus, cx);
                    self.scroll.set_offset(point(px(0.), px(0.)));
                }
            }
        }
        Ok(())
    }
}
