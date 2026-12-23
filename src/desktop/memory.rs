//! Local project records are loaded only on an explicit visit or selection.
//! No database work in render, background worker or usage refresh.
use super::forms::reveal_field;
use super::*;
use crate::memory::{Hit, Memory, Record};
use gpui::Div;

#[derive(Clone, Copy)]
pub(super) enum MemoryAct {
    Open(usize),
    Capture(u64),
    Projects,
    Read(i64),
    Browse(bool),
    More,
    Edit(Edit),
    Copy,
    Picker,
    Reload,
    Toggle(i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edit {
    Source,
    Spec,
    Retire,
}

#[derive(Default)]
pub(super) struct MemoryUi {
    root: Option<PathBuf>,
    query: Option<String>,
    hits: Vec<Hit>,
    more: bool,
    trail: Vec<i64>,
    record: Option<Record>,
    evidence: Vec<Hit>,
    edit: Option<Edit>,
    initial: [String; 4],
    picker_open: bool,
    options: Vec<Record>,
    pub selected: Vec<i64>,
}

impl MemoryUi {
    pub fn nested(&self) -> bool {
        self.edit.is_some() || self.record.is_some() || self.query.is_some()
    }

    fn load(&mut self, db: &Memory, query: Option<String>, more: bool) -> Result<()> {
        let offset = if more { self.hits.len() } else { 0 };
        let mut hits = match &query {
            Some(words) => db.search(words, 21, offset)?,
            None => db.specs(None)?,
        };
        self.more = query.is_some() && hits.len() > 20;
        if self.more {
            hits.truncate(20);
        }
        if !more {
            self.hits.clear();
        }
        self.hits.extend(hits);
        self.query = query;
        Ok(())
    }

    fn show(&mut self, db: &Memory, record: Record) -> Result<()> {
        self.evidence = record
            .sources
            .iter()
            .chain(&record.cited_by)
            .map(|id| db.read(*id).map(|r| r.hit))
            .collect::<Result<_>>()?;
        self.record = Some(record);
        Ok(())
    }
}

impl Panel {
    fn memory_values(&self, cx: &App) -> [String; 4] {
        let f = &self.form;
        [
            f.memory_title.read(cx).value().to_string(),
            f.reference.read(cx).value().to_string(),
            f.body.read(cx).value().to_string(),
            f.citations.read(cx).value().to_string(),
        ]
    }

    pub(super) fn memory_dirty(&self, cx: &App) -> bool {
        self.memory_ui.edit.is_some() && self.memory_values(cx) != self.memory_ui.initial
    }

    fn fill_memory(&mut self, values: [String; 4], w: &mut Window, cx: &mut Context<Self>) {
        self.memory_ui.initial = values.clone();
        let [title, reference, body, citations] = values;
        for (field, value) in [
            (&self.form.memory_title, title),
            (&self.form.reference, reference),
            (&self.form.citations, citations),
        ] {
            field.update(cx, |s, cx| s.set_value(value, w, cx));
        }
        self.form.body.update(cx, |s, cx| s.set_value(body, w, cx));
    }

    pub(super) fn clear_memory(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.memory_ui = MemoryUi::default();
        self.form.lookup.update(cx, |s, cx| s.set_value("", w, cx));
        self.fill_memory(Default::default(), w, cx);
    }

    fn focus_lookup(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.form.lookup.update(cx, |s, cx| s.focus(w, cx));
    }

    pub(super) fn open_memory(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let root = self
            .state
            .projects
            .get(index)
            .context("Choose a connected project")?
            .root
            .clone();
        let db = self.store.inspect_memory(Some(&root))?;
        let mut next = MemoryUi {
            root: Some(root),
            ..Default::default()
        };
        next.load(&db, None, false)?;
        self.clear_memory(w, cx);
        self.memory_ui = next;
        self.scroll = ScrollHandle::new();
        self.focus_lookup(w, cx);
        Ok(())
    }

    fn project_memory(&self) -> Result<Memory> {
        let root = self
            .memory_ui
            .root
            .as_deref()
            .context("Choose a project first")?;
        self.store.inspect_memory(Some(root))
    }

    pub(super) fn back_memory(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let db = self.project_memory()?;
        if self.memory_ui.edit.is_some() {
            self.memory_ui.edit = None;
            self.fill_memory(Default::default(), w, cx);
        } else if let Some(id) = self.memory_ui.trail.last().copied() {
            self.memory_ui.show(&db, db.read(id)?)?;
            self.memory_ui.trail.pop();
        } else {
            let query = if self.memory_ui.record.is_some() {
                self.memory_ui.query.clone()
            } else {
                None
            };
            self.memory_ui.load(&db, query.clone(), false)?;
            self.memory_ui.record = None;
            self.form
                .lookup
                .update(cx, |s, cx| s.set_value(query.unwrap_or_default(), w, cx));
        }
        self.scroll = ScrollHandle::new();
        if self.memory_ui.record.is_none() {
            self.focus_lookup(w, cx);
        } else {
            w.focus(&self.focus, cx);
        }
        Ok(())
    }

    pub(super) fn handle_memory(
        &mut self,
        action: MemoryAct,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match action {
            MemoryAct::Open(index) => {
                if self.screen != Screen::Memory {
                    self.go(Screen::Memory, w, cx);
                    if self.memory_ui.root.is_some() {
                        return Ok(());
                    }
                }
                self.open_memory(index, w, cx)?;
            }
            MemoryAct::Projects => {
                self.clear_memory(w, cx);
                self.scroll = ScrollHandle::new();
                w.focus(&self.focus, cx);
            }
            MemoryAct::Capture(id) => {
                let task = self.state.task(id)?;
                let root = task.project.root.clone();
                let db = self.store.memory(Some(&root))?;
                let entry = db.capture(task)?;
                self.go(Screen::Memory, w, cx);
                self.memory_ui.root = Some(root);
                self.memory_ui.show(&db, entry)?;
                w.focus(&self.focus, cx);
            }
            MemoryAct::Browse(all) => {
                self.memory_ui
                    .load(&self.project_memory()?, all.then(String::new), false)?;
                self.form.lookup.update(cx, |s, cx| s.set_value("", w, cx));
                self.focus_lookup(w, cx);
                self.scroll = ScrollHandle::new();
            }
            MemoryAct::More => {
                self.memory_ui
                    .load(&self.project_memory()?, self.memory_ui.query.clone(), true)?
            }
            MemoryAct::Read(id) => {
                let db = self.project_memory()?;
                let previous = self.memory_ui.record.as_ref().map(|r| r.hit.id);
                self.memory_ui.show(&db, db.read(id)?)?;
                if let Some(id) = previous {
                    self.memory_ui.trail.push(id);
                }
                self.scroll = ScrollHandle::new();
                w.focus(&self.focus, cx);
            }
            MemoryAct::Copy => {
                let entry = self
                    .memory_ui
                    .record
                    .as_ref()
                    .context("Open a record first")?;
                cx.write_to_clipboard(ClipboardItem::new_string(entry.text.clone()));
                self.notice = Some("Copied the text.".into());
            }
            MemoryAct::Edit(edit) => {
                let mut initial: [String; 4] = Default::default();
                if edit == Edit::Spec {
                    let entry = self
                        .memory_ui
                        .record
                        .as_ref()
                        .context("Open the source first")?;
                    if let Some(key) = &entry.hit.key {
                        initial = [
                            entry.hit.title.clone(),
                            key.clone(),
                            entry.text.clone(),
                            entry
                                .sources
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(", "),
                        ];
                    } else {
                        // Never prefill potentially shareable text from a private source.
                        initial[3] = entry.hit.id.to_string();
                    }
                }
                self.fill_memory(initial, w, cx);
                self.memory_ui.edit = Some(edit);
                self.scroll = ScrollHandle::new();
                if edit == Edit::Retire {
                    self.form.body.update(cx, |s, cx| s.focus(w, cx));
                } else {
                    self.form.memory_title.update(cx, |s, cx| s.focus(w, cx));
                }
            }
            MemoryAct::Picker if self.memory_ui.picker_open => self.memory_ui.picker_open = false,
            MemoryAct::Picker | MemoryAct::Reload => {
                let root = self.project.as_deref().context("Choose a project first")?;
                let db = self.store.inspect_memory(Some(root))?;
                let available = db.current_specs()?;
                let old = self.memory_ui.selected.len();
                self.memory_ui
                    .selected
                    .retain(|id| available.iter().any(|r| r.hit.id == *id));
                if old != self.memory_ui.selected.len() {
                    self.notice = Some(
                        "A selected spec changed. Review the new text and select it again.".into(),
                    );
                }
                self.memory_ui.options = available;
                self.memory_ui.picker_open = true;
            }
            MemoryAct::Toggle(id) => {
                let picked = &mut self.memory_ui.selected;
                if picked.contains(&id) {
                    picked.retain(|item| *item != id);
                } else {
                    ensure!(picked.len() < 8, "Choose up to eight specs");
                    picked.push(id);
                }
            }
        }
        Ok(())
    }

    pub(super) fn save_memory(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let db = if self.memory_ui.edit.is_some() {
            self.store.memory(Some(
                self.memory_ui.root.as_deref().context("Choose a project")?,
            ))?
        } else {
            self.project_memory()?
        };
        let [title, reference, text, cites] = self.memory_values(cx);
        let entry = match self.memory_ui.edit {
            None if self.memory_ui.record.is_none() => {
                let query = self.form.lookup.read(cx).value().trim().to_owned();
                self.memory_ui.load(&db, Some(query), false)?;
                self.scroll = ScrollHandle::new();
                return Ok(());
            }
            None => return Ok(()),
            Some(Edit::Source) => db.add(title.trim(), &text, reference.trim())?,
            Some(Edit::Spec) => {
                let sources = cites
                    .split(',')
                    .map(|id| id.trim().parse::<i64>())
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .context("Enter the source numbers separated by commas")?;
                let replaces = self
                    .memory_ui
                    .record
                    .as_ref()
                    .filter(|r| r.hit.key.is_some())
                    .map(|r| r.hit.id);
                db.set(reference.trim(), title.trim(), &text, &sources, replaces)?
            }
            Some(Edit::Retire) => {
                let record = self
                    .memory_ui
                    .record
                    .as_ref()
                    .context("Choose a spec first")?;
                db.retire(
                    record.hit.key.as_deref().context("Choose a spec first")?,
                    record.hit.id,
                    &text,
                )?
            }
        };
        self.memory_ui.edit = None;
        self.fill_memory(Default::default(), w, cx);
        self.memory_ui.trail.clear();
        self.memory_ui.show(&db, entry)?;
        self.scroll = ScrollHandle::new();
        w.focus(&self.focus, cx);
        self.notice = Some("Saved to this project on this Mac.".into());
        Ok(())
    }
}

impl Panel {
    pub(super) fn memory_page(&self, cx: &Context<Self>) -> Div {
        let ui = &self.memory_ui;
        let back = button("memory-back", "Back", Act::Home, cx)
            .text_color(rgb(TEAL))
            .px(px(0.))
            .child(icon(BACK, 15., TEAL))
            .child("Back");
        let mut page = col().gap(px(15.)).child(
            row()
                .gap(px(12.))
                .child(back)
                .when(
                    self.state.projects.len() > 1 && ui.root.is_some() && ui.edit.is_none(),
                    |s| {
                        s.child(
                            button(
                                "switch-memory",
                                "Switch project",
                                Act::Memory(MemoryAct::Projects),
                                cx,
                            )
                            .px(px(0.))
                            .text_color(rgb(TEAL))
                            .child("Switch project"),
                        )
                    },
                )
                .when_some(ui.root.as_ref(), |s, path| {
                    s.child(small(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    ))
                }),
        );
        if let Some(edit) = ui.edit {
            return page.child(self.memory_editor(edit, cx));
        }
        if let Some(record) = &ui.record {
            return page.child(self.memory_detail(record, cx));
        }
        page = page.child(heading("Project memory"));
        if ui.root.is_none() {
            return page
                .child(hint(
                    "Choose a project to read its specs and original sources.",
                ))
                .when(self.state.projects.is_empty(), |s| {
                    s.child(secondary(
                        "memory-connect",
                        "Connect repository",
                        Act::Go(Screen::Repository),
                        cx,
                    ))
                })
                .children(self.state.projects.iter().enumerate().map(|(i, p)| {
                    button(
                        ("choose-memory", i),
                        p.root.display().to_string(),
                        Act::Memory(MemoryAct::Open(i)),
                        cx,
                    )
                    .w_full()
                    .justify_start()
                    .text_color(rgb(TEAL))
                    .child(icon(FOLDER, 18., TEAL))
                    .child(
                        col()
                            .flex_1()
                            .child(bold(p.name(), 15., TEAL))
                            .child(small(p.root.display().to_string())),
                    )
                }));
        }
        let heading = match ui.query.as_deref() {
            None => "Current specs".to_owned(),
            Some("") => "All records, newest first".to_owned(),
            Some(q) => format!("Results for “{q}”"),
        };
        page = page
            .child(hint(
                "Sources stay on this Mac. Only specs you attach to a task go to its agents.",
            ))
            .child(reveal_field(
                &self.scroll,
                field("Search project memory", &self.form.lookup, cx),
                self.reveal_command.take() == Some(self.form.lookup.entity_id()),
            ))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(9.))
                    .child(
                        primary("search-memory", "Search", Act::Save, cx)
                            .aria_keyshortcuts("Meta+Enter"),
                    )
                    .child(secondary(
                        "browse-memory",
                        if ui.query.is_none() {
                            "All records"
                        } else {
                            "Current specs"
                        },
                        Act::Memory(MemoryAct::Browse(ui.query.is_none())),
                        cx,
                    ))
                    .child(secondary(
                        "add-source",
                        "Add source",
                        Act::Memory(MemoryAct::Edit(Edit::Source)),
                        cx,
                    )),
            )
            .child(section(heading));
        if ui.hits.is_empty() {
            return page.child(hint(if ui.query.is_none(){
                "Add an original decision or open one in All records. Choose Create spec to write a requirement that links back to it."
            } else {"No matches in this project. Try fewer words or add a source."}));
        }
        page.child(col().children(ui.hits.iter().map(|h| {
            let summary = format!("{}  #{}", h.label(), h.id);
            button(
                ("memory-record", h.id as usize),
                format!("Read {}. {summary}", h.title),
                Act::Memory(MemoryAct::Read(h.id)),
                cx,
            )
            .w_full()
            .px(px(6.))
            .py(px(10.))
            .justify_start()
            .child(
                col()
                    .gap(px(3.))
                    .flex_1()
                    .child(bold(h.title.clone(), 16., TEAL))
                    .child(label(h.snippet.replace(['\n', '\r'], " "), 14., INK))
                    .child(small(summary)),
            )
            .child(icon(NEXT, 16., TEAL))
        })))
        .when(ui.more, |s| {
            s.child(secondary(
                "more-records",
                "Show more",
                Act::Memory(MemoryAct::More),
                cx,
            ))
        })
    }

    fn memory_detail(&self, entry: &Record, cx: &Context<Self>) -> Div {
        let h = &entry.hit;
        let heading_line = if h.source.is_some() {
            format!("Original source #{}", h.id)
        } else {
            format!("Spec #{}  {}", h.id, h.state)
        };
        let mut page = col()
            .gap(px(13.))
            .child(heading(h.title.clone()))
            .child(small(heading_line))
            .child(hint(
                h.source
                    .as_ref()
                    .or(h.key.as_ref())
                    .cloned()
                    .unwrap_or_default(),
            ))
            .when(h.state == "superseded", |s| {
                s.child(bold("A newer decision replaces this one.", 14., AMBER))
            })
            .when(h.state == "retired", |s| {
                s.child(bold(
                    "This spec is no longer in use. Reason for retiring it",
                    14.,
                    AMBER,
                ))
            })
            .child(label(entry.text.clone(), 16., INK))
            .child(small(format!("Saved {}", local_time(h.created_at))));
        let mut links = row().flex_wrap().gap(px(8.));
        if let Some(id) = h.previous {
            links = links.child(secondary(
                "memory-previous",
                "Previous version",
                Act::Memory(MemoryAct::Read(id)),
                cx,
            ));
        }
        if let Some(id) = h.replaced_by {
            links = links.child(secondary(
                "memory-next",
                "Newer version",
                Act::Memory(MemoryAct::Read(id)),
                cx,
            ));
        }
        if h.previous.is_some() || h.replaced_by.is_some() {
            page = page.child(links);
        }
        if !self.memory_ui.evidence.is_empty() {
            page = page
                .child(line())
                .child(section(if h.source.is_some() {
                    "Specs that cite this source"
                } else {
                    "Original sources"
                }))
                .children(self.memory_ui.evidence.iter().map(|source| {
                    let title = format!("#{}  {}", source.id, source.title);
                    button(
                        ("memory-citation", source.id as usize),
                        format!("Read {title}. {}", source.label()),
                        Act::Memory(MemoryAct::Read(source.id)),
                        cx,
                    )
                    .w_full()
                    .px(px(0.))
                    .justify_start()
                    .child(
                        col()
                            .flex_1()
                            .child(bold(title, 15., TEAL))
                            .child(small(source.label())),
                    )
                    .child(icon(NEXT, 16., TEAL))
                }));
        }
        let active = h.state == "current";
        page.child(line()).child(
            row()
                .gap(px(9.))
                .flex_wrap()
                .when(active || h.source.is_some(), |s| {
                    s.child(primary(
                        "make-spec",
                        if active { "Revise spec" } else { "Create spec" },
                        Act::Memory(MemoryAct::Edit(Edit::Spec)),
                        cx,
                    ))
                })
                .child(secondary(
                    "copy-memory",
                    "Copy text",
                    Act::Memory(MemoryAct::Copy),
                    cx,
                ))
                .when(active, |s| {
                    s.child(
                        button(
                            "retire-spec",
                            "Retire spec",
                            Act::Memory(MemoryAct::Edit(Edit::Retire)),
                            cx,
                        )
                        .text_color(rgb(RED))
                        .child("Retire spec"),
                    )
                }),
        )
    }

    fn memory_editor(&self, edit: Edit, cx: &Context<Self>) -> Div {
        let f = &self.form;
        let request = self.reveal_command.take();
        let single = |label: &'static str, input: &Entity<InputState>| {
            reveal_field(
                &self.scroll,
                field(label, input, cx),
                request == Some(input.entity_id()),
            )
        };
        let textarea = |label: &'static str| {
            reveal_field(
                &self.scroll,
                area(label, &f.body, cx),
                request == Some(f.body.entity_id()),
            )
        };
        let entry = self.memory_ui.record.as_ref();
        let mut page = col().gap(px(14.));
        let save = match edit {
            Edit::Source => {
                page=page.child(heading("Add a source"))
                    .child(hint("Keep the original wording here. Leave out credentials and sensitive details. Saved sources remain in local history."))
                    .child(single("Title",&f.memory_title))
                    .child(single("Unique source reference",&f.reference))
                    .child(small("Use a document and section, meeting date or message ID."))
                    .child(textarea("Original text"));
                "Save source"
            }
            Edit::Spec => {
                let key = entry.and_then(|e| e.hit.key.as_ref());
                page=page.child(heading(if key.is_some(){"Revise spec"}else{"Create spec"}))
                    .child(hint("Write a short requirement you are comfortable sharing with agents. Saving it leaves tasks already in the queue alone."))
                    .child(single("Title",&f.memory_title));
                page = match key {
                    Some(key) => page.child(small(format!("Spec key  {key}"))),
                    None => page.child(single("Spec key", &f.reference)).child(small(
                        "Use lowercase words joined by hyphens, such as delivery-days.",
                    )),
                };
                page = page
                    .child(textarea("Requirement"))
                    .child(single("Original source numbers", &f.citations))
                    .child(small(
                        "Separate multiple record numbers with commas. Source text stays private.",
                    ));
                "Save spec"
            }
            Edit::Retire => {
                page=page.child(heading("Retire this spec?"))
                    .when_some(entry,|s,e|s.child(section(e.hit.title.clone())))
                    .child(hint("It will leave the current list. The history and queued tasks will stay intact."))
                    .child(textarea("Reason for retiring this spec"));
                "Confirm retirement"
            }
        };
        page.child(
            row()
                .flex_wrap()
                .gap(px(10.))
                .child(primary("save-record", save, Act::Save, cx).aria_keyshortcuts("Meta+Enter"))
                .child(secondary("cancel-record", "Cancel", Act::Home, cx)),
        )
    }

    pub(super) fn spec_picker(&self, cx: &Context<Self>) -> Div {
        let ui = &self.memory_ui;
        let name = if ui.picker_open {
            "Hide specs".to_owned()
        } else if ui.selected.is_empty() {
            "Attach project specs".to_owned()
        } else {
            format!("Review attached specs ({})", ui.selected.len())
        };
        let mut list = col().gap(px(8.)).child(
            row()
                .gap(px(8.))
                .flex_wrap()
                .child(
                    button(
                        "pick-specs",
                        name.clone(),
                        Act::Memory(MemoryAct::Picker),
                        cx,
                    )
                    .text_color(rgb(TEAL))
                    .px(px(0.))
                    .aria_expanded(ui.picker_open)
                    .child(icon(if ui.picker_open { UP } else { DOWN }, 15., TEAL))
                    .child(name),
                )
                .when(ui.picker_open, |s| {
                    s.child(
                        button(
                            "reload-specs",
                            "Refresh specs",
                            Act::Memory(MemoryAct::Reload),
                            cx,
                        )
                        .text_color(rgb(TEAL))
                        .child(icon(REFRESH, 14., TEAL))
                        .child("Refresh"),
                    )
                }),
        );
        if ui.picker_open {
            list=list.child(hint(if ui.options.is_empty() {
                "No current specs. Open Project Memory with ⌘3 to create one."
            }else{
                "Only the versions you select go to this task’s agents. The original sources stay private."
            }));
        }
        list.children(
            ui.options
                .iter()
                .filter(|r| ui.picker_open || ui.selected.contains(&r.hit.id))
                .map(|r| {
                    let id = r.hit.id;
                    let selected = ui.selected.contains(&id);
                    let title = format!("{}  #{}", r.hit.title, id);
                    let action = if selected { "Remove" } else { "Attach" };
                    button(
                        ("attach-spec", id as usize),
                        format!("{action} {title}. {}", r.text),
                        Act::Memory(MemoryAct::Toggle(id)),
                        cx,
                    )
                    .w_full()
                    .selected(selected)
                    .aria_toggled(selected.into())
                    .when(selected, |s| s.bg(rgb(TINT)))
                    .child(icon(if selected { CHECK } else { ADD }, 16., TEAL))
                    .child(
                        col()
                            .gap(px(4.))
                            .flex_1()
                            .child(bold(title, 15., TEAL))
                            .child(label(r.text.clone(), 14., INK))
                            .child(small(format!(
                                "{}   {}",
                                r.hit.label(),
                                if selected { "Attached" } else { "Attach" }
                            ))),
                    )
                }),
        )
    }
}
