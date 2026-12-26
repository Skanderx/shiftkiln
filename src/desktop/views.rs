use super::*;
use std::io::{Read, Write};

// Only the three navigation tabs are addressable. An inspector shares its list.
const VIEWS: &[(Screen, Option<Filter>, &str)] = &[
    (
        Screen::Queue,
        Some(Filter::Current),
        "shiftkiln://view/queue?filter=current",
    ),
    (
        Screen::Queue,
        Some(Filter::Decisions),
        "shiftkiln://view/queue?filter=decisions",
    ),
    (
        Screen::Queue,
        Some(Filter::Finished),
        "shiftkiln://view/queue?filter=finished",
    ),
    (Screen::Activity, None, "shiftkiln://view/activity"),
    (Screen::Settings, None, "shiftkiln://view/settings"),
];

fn parse(url: &str) -> Option<(Screen, Option<Filter>)> {
    let &(screen, filter, _) = VIEWS.iter().find(|v| v.2 == url)?;
    Some((screen, filter))
}

impl Panel {
    pub(super) fn selected_tab(&self) -> Screen {
        match self.screen {
            Screen::Detail(_) | Screen::Feedback | Screen::Launcher => self.origin(),
            Screen::Repository | Screen::Factory | Screen::Memory => Screen::Settings,
            Screen::Add | Screen::Foreman => Screen::Queue,
            s => s,
        }
    }

    pub(super) fn view_url(&self) -> &'static str {
        let tab = self.selected_tab();
        VIEWS
            .iter()
            .find(|v| v.0 == tab && v.1.is_none_or(|f| f == self.filter))
            .unwrap_or(&VIEWS[0])
            .2
    }

    pub(super) fn copy_view_link(&self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.view_url().to_owned()));
    }

    pub(super) fn open_view_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.pending.is_some() {
            return;
        }
        let destination = cx
            .read_from_clipboard()
            .and_then(|item| match item.entries() {
                [gpui::ClipboardEntry::String(value)] => parse(value.text()),
                _ => None,
            });
        if let Some((tab, filter)) = destination {
            if tab != self.screen || filter.is_some() {
                self.act(filter.map_or(Act::Go(tab), Act::LinkedQueue), w, cx);
            }
        } else {
            self.notice = Some("Copy a Shiftkiln view link first.".into());
            cx.notify();
        }
    }

    pub(super) fn save_view(&self) -> Result<()> {
        let home = self.store.home();
        let mut file = tempfile::NamedTempFile::new_in(home)?;
        file.write_all(self.view_url().as_bytes())?;
        file.persist(home.join("view.url"))?;
        Ok(())
    }

    pub(super) fn restore_view(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut url = String::new();
        if self.error.is_none()
            && let Ok(file) = std::fs::File::open(self.store.home().join("view.url"))
            && file.take(128).read_to_string(&mut url).is_ok()
            && let Some((tab, filter)) = parse(&url)
        {
            // Startup already loaded the queue. Do not rewrite the preference.
            self.filter = filter.unwrap_or(Filter::Current);
            self.go(tab, w, cx);
        }
    }
}

#[cfg(test)]
#[test]
fn only_canonical_tab_links_are_accepted() {
    for &(tab, filter, url) in VIEWS {
        assert_eq!(parse(url), Some((tab, filter)));
    }
    for url in [
        "",
        "file:///queue",
        "shiftkiln://view/queue?filter=obsolete",
        "shiftkiln://view/queue?filter=current&filter=finished",
        "shiftkiln://view/queue?filter=%63urrent",
        "shiftkiln://view/activity#run",
        "shiftkiln://view/settings?pause=true",
        "shiftkiln://view/activity\n",
        "shiftkiln://view/task/1",
    ] {
        assert!(parse(url).is_none());
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[gpui::test]
fn view_links_preserve_navigation_and_drafts(cx: &mut gpui::TestAppContext) {
    use gpui::Focusable;
    cx.update(init);
    for (width, height) in [(1280., 790.), (396., 454.), (320., 454.)] {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(Some(tmp.path().join("queue"))).unwrap();
        let mut editor = None;
        let (_root, window) = cx.add_window_view(|w, cx| {
            let panel = cx.new(|cx| Panel::new(store.clone(), false, w, cx));
            editor = Some(panel.clone());
            Root::new(panel, w, cx)
        });
        let panel = editor.unwrap();
        window.simulate_resize(gpui::size(px(width), px(height)));
        window.run_until_parked();
        // The memory view shares its parent tab, never a source or record.
        window.simulate_keystrokes("cmd-3");
        assert_eq!(panel.read_with(window, |p, _| p.screen), Screen::Memory);
        assert_eq!(
            panel.read_with(window, |p, _| p.view_url()),
            "shiftkiln://view/settings"
        );
        window.simulate_keystrokes("cmd-shift-c cmd-1 cmd-shift-l");
        assert_eq!(panel.read_with(window, |p, _| p.screen), Screen::Settings);
        window.simulate_keystrokes("cmd-1");
        for filter in [Filter::Current, Filter::Decisions, Filter::Finished] {
            window.update(|w, cx| panel.update(cx, |p, cx| p.act(Act::Pick(filter), w, cx)));
            window.simulate_keystrokes("cmd-shift-c");
            window.update(|w, cx| {
                panel.update(cx, |p, cx| {
                    let other = if filter == Filter::Current {
                        Filter::Finished
                    } else {
                        Filter::Current
                    };
                    p.act(Act::Pick(other), w, cx);
                })
            });
            window.simulate_keystrokes("cmd-2");
            assert_eq!(panel.read_with(window, |p, _| p.screen), Screen::Activity);
            window.simulate_keystrokes("cmd-shift-l cmd-r");
            window.update(|w, cx| {
                panel.update(cx, |p, cx| {
                    assert_eq!((p.screen, p.filter), (Screen::Queue, filter));
                    assert!(p.focus.is_focused(w));
                    p.save_view().unwrap();
                    let reopened = cx.new(|cx| Panel::new(store.clone(), false, w, cx));
                    reopened.update(cx, |p, cx| {
                        p.restore_view(w, cx);
                        assert_eq!((p.screen, p.filter), (Screen::Queue, filter));
                    });
                    w.focus(&p.focus, cx);
                })
            });
        }
        for (shortcut, tab) in [("cmd-2", Screen::Activity), ("cmd-,", Screen::Settings)] {
            window.simulate_keystrokes(shortcut);
            window.simulate_keystrokes("cmd-shift-c cmd-1");
            assert_eq!(panel.read_with(window, |p, _| p.screen), Screen::Queue);
            window.simulate_keystrokes("cmd-shift-l cmd-r");
            assert_eq!(panel.read_with(window, |p, _| p.screen), tab);
            if tab == Screen::Activity {
                window.simulate_keystrokes("cmd-1");
            }
        }
        window.simulate_keystrokes("escape");
        window.update(|w, cx| {
            panel.update(cx, |p, cx| {
                assert_eq!((p.screen, p.filter), (Screen::Queue, Filter::Finished));
                p.act(Act::Go(Screen::Repository), w, cx);
                p.form.path.update(cx, |s, cx| s.set_value("paper", w, cx));
                cx.write_to_clipboard(ClipboardItem::new_string(
                    "shiftkiln://view/settings?save".into(),
                ));
            })
        });
        window.update(|w, cx| w.simulate_next_frame(cx));
        window.simulate_keystrokes("cmd-shift-l");
        window.update(|_, cx| {
            panel.update(cx, |p, cx| {
                assert!(p.pending.is_none());
                assert_eq!(p.screen, Screen::Repository);
                assert_eq!(p.form.path.read(cx).value().as_str(), "paper");
                cx.write_to_clipboard(ClipboardItem::new_string(
                    "shiftkiln://view/activity".into(),
                ));
            })
        });
        window.simulate_keystrokes("cmd-shift-l");
        assert!(panel.read_with(window, |p, _| p.pending.is_some()));
        window.update(|w, cx| w.simulate_next_frame(cx));
        window.simulate_keystrokes("escape");
        window.update(|w, cx| {
            panel.update(cx, |p, cx| {
                assert!(p.pending.is_none());
                assert!(p.form.path.focus_handle(cx).is_focused(w));
                assert_eq!(p.form.path.read(cx).value().as_str(), "paper");
                assert!(p.state.tasks.is_empty());
                assert!(p.worker.is_none());
            })
        });
    }
}
