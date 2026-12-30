//! A single read-only window for the exact source used by a retained run.
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, Render, Subscription, Window,
    div, prelude::*, rgb,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDocumentEditor, NyaDocumentEditorState, NyaWindowHandle, nya_root};

use crate::features::{
    NyaTermApp,
    view_widgets::{
        ChildWindowChrome, ChildWindowCloseHandler, ChildWindowSpec, child_window_header,
        child_window_options, child_window_root, focus_child_window_shell_if_idle,
    },
};

struct RunSourceWindow {
    app: Entity<NyaTermApp>,
    source: Entity<NyaDocumentEditorState>,
    title: String,
    focus: FocusHandle,
    chrome: ChildWindowChrome,
    return_focus: SourceReturnFocus,
    _subscription: Subscription,
}

impl Render for RunSourceWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.app.read(cx).security.screen_locked() {
            let app = self.app.clone();
            let return_focus = self.return_focus.clone();
            window.defer(cx, move |window, cx| {
                close_window(&app, &return_focus, window, cx)
            });
            return div().into_any_element();
        }
        let palette = self.app.read(cx).theme_palette();
        let app = self.app.clone();
        let return_focus = self.return_focus.clone();
        let on_close: ChildWindowCloseHandler =
            Rc::new(move |window, cx| close_window(&app, &return_focus, window, cx));
        let header_close = on_close.clone();
        focus_child_window_shell_if_idle(&self.focus, window, cx);
        child_window_root(&self.focus, false, on_close)
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .child(child_window_header(
                palette,
                self.title.clone(),
                None,
                self.chrome,
                window,
                cx,
                move |_, window, cx| header_close(window, cx),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(NyaDocumentEditor::new(&self.source)),
            )
            .into_any_element()
    }
}

impl NyaTermApp {
    pub(super) fn open_script_run_source(
        &mut self,
        run: u64,
        line: usize,
        column: usize,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() {
            return;
        }
        let Some(run) = self
            .commands
            .scripts
            .runs
            .iter()
            .find(|entry| entry.id == run)
        else {
            return;
        };
        let source = run.source.clone();
        let title = format!("{} · {}", t!("script.viewSource"), run.document_name);
        let app = cx.entity();
        cx.defer(move |cx| {
            let previous = app.update(cx, |app, _| app.commands.scripts.source_window.take());
            if let Some(previous) = previous {
                let _ = cx.update_window(previous.into(), |_, window, _| window.remove_window());
            }
            if app.read(cx).security.screen_locked() {
                return;
            }
            let spec = ChildWindowSpec::document(title.clone(), 900., 660.).min_size(640., 420.);
            let chrome = spec.chrome();
            let parent = app
                .read(cx)
                .commands
                .automation
                .window
                .handle()
                .or(app.read(cx).shell.main_window());
            let focus = parent.and_then(|parent| {
                cx.update_window(parent.into(), |_, window, cx| window.focused(cx))
                    .ok()
                    .flatten()
            });
            let return_focus = SourceReturnFocus { parent, focus };
            let close_focus = return_focus.clone();
            let options = child_window_options(&spec, parent, cx);
            let view_app = app.clone();
            let close_app = app.clone();
            let result: anyhow::Result<NyaWindowHandle> =
                cx.open_window_sync(options, move |window, cx| {
                    if let Some(parent) = parent {
                        nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
                    }
                    window.on_window_should_close(cx, move |window, cx| {
                        if forget_window(&close_app, window, cx) {
                            restore_focus(&close_app, &close_focus, cx);
                        }
                        true
                    });
                    let editor = source_editor(&source, line, column, window, cx);
                    let view = cx.new(|cx| {
                        let subscription = cx.observe(&view_app, |_, _, cx| cx.notify());
                        RunSourceWindow {
                            app: view_app,
                            source: editor,
                            title,
                            focus: cx.focus_handle(),
                            chrome,
                            return_focus,
                            _subscription: subscription,
                        }
                    });
                    cx.new(|cx| nya_root(view, window, cx))
                });
            app.update(cx, |app, cx| {
                match result {
                    Ok(handle) => app.commands.scripts.source_window = Some(handle),
                    Err(_) => {
                        app.commands.scripts.ui.status = t!("automation.openFailed").into_owned()
                    }
                }
                cx.notify();
            });
        });
    }
}

#[derive(Clone)]
struct SourceReturnFocus {
    parent: Option<NyaWindowHandle>,
    focus: Option<FocusHandle>,
}

fn forget_window(app: &Entity<NyaTermApp>, window: &Window, cx: &mut App) -> bool {
    let id = window.window_handle().window_id();
    app.update(cx, |app, _| {
        if app
            .commands
            .scripts
            .source_window
            .is_some_and(|handle| handle.window_id() == id)
        {
            app.commands.scripts.source_window = None;
            true
        } else {
            false
        }
    })
}

fn restore_focus(app: &Entity<NyaTermApp>, target: &SourceReturnFocus, cx: &mut App) {
    let app = app.downgrade();
    let target = target.clone();
    cx.defer(move |cx| {
        let available = app
            .read_with(cx, |app, _| {
                !app.security.screen_locked() && app.commands.scripts.source_window.is_none()
            })
            .unwrap_or(false);
        if !available {
            return;
        }
        if let Some(parent) = target.parent {
            let _ = cx.update_window(parent.into(), |_, window, cx| {
                window.activate_window();
                // A newer page may already have its own focused field.
                if window.focused(cx).is_none()
                    && let Some(focus) = target.focus
                {
                    window.focus(&focus, cx);
                }
            });
        }
    });
}

fn close_window(
    app: &Entity<NyaTermApp>,
    target: &SourceReturnFocus,
    window: &mut Window,
    cx: &mut App,
) {
    if forget_window(app, window, cx) {
        restore_focus(app, target, cx);
    }
    window.remove_window();
}

fn source_editor(
    source: &str,
    line: usize,
    column: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<NyaDocumentEditorState> {
    cx.new(|cx| {
        let mut editor = NyaDocumentEditorState::new_source(window, cx, source.to_owned(), "plain");
        editor.set_read_only(true, cx);
        editor.set_language_support(
            "nyascript",
            super::editor_language::script_language_support(),
            cx,
        );
        editor.reveal_location(line.max(1), column.max(1), window, cx);
        editor
    })
}

#[cfg(test)]
mod tests {
    use super::source_editor;
    use crate::features::{
        commands::terminal_scripts::run_history::ScriptRunView,
        test_support::app_with_visible_local_session,
    };
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    use gpui::TestBackgroundExecutorExt as _;
    use nyaterm_core::terminal_macro::TerminalMacro;
    use nyaterm_ui::nya_root;
    use std::{sync::Arc, time::Instant};

    #[gpui::test]
    fn source_view_uses_the_run_snapshot_and_rejects_typing(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let _cleanup = TestAppCleanup::new(cx);
        let dir = TestConfigDir::new("nyaterm-script-source-snapshot");
        let app = app_with_visible_local_session(cx, dir.path(), "target");
        app.update(cx, |app, cx| app.sync_component_theme(cx));
        let mut document = TerminalMacro::new_script(
            "example".into(),
            "Example".into(),
            "// original\nlog(\"猫\");".into(),
        );
        let run = ScriptRunView::new(
            1,
            document.name.clone(),
            String::new(),
            Arc::from(document.script_source().unwrap().source),
            Instant::now(),
        );
        document
            .set_script_source("log(\"changed\");".into())
            .unwrap();
        let mut editor = None;
        let (_, ref mut visual) = cx.add_window_view(|window, cx| {
            let source = source_editor(&run.source, 2, 6, window, cx);
            editor = Some(source.clone());
            nya_root(source, window, cx)
        });
        let editor = editor.unwrap();
        visual.run_until_parked();
        visual.update(|window, cx| {
            let _ = window.draw(cx);
        });
        visual.simulate_keystrokes("x");
        visual.run_until_parked();
        visual.update(|_, cx| {
            assert_eq!(editor.read(cx).value(cx), run.source.as_ref());
            assert_eq!(editor.read(cx).cursor_position(cx), (2, 6));
        });
    }
}
