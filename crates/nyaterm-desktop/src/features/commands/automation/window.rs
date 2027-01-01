use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, Render, Subscription, Window,
    div, prelude::*, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDialogWindowExt as _, NyaWindowHandle, nya_root};

use super::AutomationPage;
use crate::features::NyaTermApp;
use crate::features::view_widgets::{
    ChildWindowChrome, ChildWindowCloseHandler, ChildWindowSpec, child_window_header,
    child_window_options, child_window_root, focus_child_window_shell_if_idle,
};

struct AutomationWindow {
    app: Entity<NyaTermApp>,
    focus: FocusHandle,
    chrome: ChildWindowChrome,
    rendered_page: Option<(AutomationPage, Option<gpui::EntityId>)>,
    _subscription: Subscription,
}

impl Render for AutomationWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self
            .app
            .read(cx)
            .commands
            .automation
            .window
            .is_open_or_pending()
        {
            return div().into_any_element();
        }
        let (palette, font, font_size, page) = self.app.read_with(cx, |app, _| {
            (
                app.theme_palette(),
                app.gpui_ui_font().font(),
                app.settings.summary().ui_font_size.clamp(12, 24) as f32,
                app.commands.automation.page,
            )
        });
        // Replacing a pending run can change the field while keeping the same page.
        let parameters = if page == AutomationPage::MacroVariables {
            self.app
                .read(cx)
                .commands
                .macros
                .pending_run
                .as_ref()
                .and_then(|run| run.panel())
                .cloned()
        } else {
            None
        };
        let trigger = self
            .app
            .read(cx)
            .commands
            .triggers
            .editor
            .as_ref()
            .filter(|_| page == AutomationPage::TriggerEditor)
            .map(|mount| mount.panel.clone());
        let script = self
            .app
            .read(cx)
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .filter(|_| page == AutomationPage::ScriptEditor)
            .map(|mount| mount.panel.clone());
        let bindings = self
            .app
            .read(cx)
            .commands
            .scripts
            .ui
            .pending
            .as_ref()
            .filter(|_| page == AutomationPage::ScriptBindings)
            .map(|mount| mount.panel.clone());
        let surface = (
            page,
            parameters
                .as_ref()
                .map(|panel| panel.entity_id())
                .or_else(|| trigger.as_ref().map(|panel| panel.entity_id()))
                .or_else(|| script.as_ref().map(|panel| panel.entity_id()))
                .or_else(|| bindings.as_ref().map(|panel| panel.entity_id())),
        );
        let changed_page = self.rendered_page != Some(surface);
        if changed_page {
            window.focus(&self.focus, cx);
            self.rendered_page = Some(surface);
        }
        let content = self.app.update(cx, |app, cx| match page {
            AutomationPage::Library => app.macro_library_view(cx),
            AutomationPage::MacroEditor if app.commands.macros.editor.is_some() => {
                app.macro_editor_view(cx)
            }
            AutomationPage::ScriptEditor if app.commands.scripts.ui.editor.is_some() => {
                let mount = app.commands.scripts.ui.editor.as_ref().unwrap();
                mount.sync(app, window, cx);
                mount.panel.clone().into_any_element()
            }
            AutomationPage::TriggerEditor if app.commands.triggers.editor.is_some() => {
                let mount = app.commands.triggers.editor.as_ref().unwrap();
                mount.sync(app, cx);
                mount.panel.clone().into_any_element()
            }
            AutomationPage::MacroVariables => {
                let Some(panel) = parameters.as_ref() else {
                    return app.macro_library_view(cx);
                };
                panel.update(cx, |panel, cx| {
                    panel.sync(
                        app.theme_palette(),
                        app.effective_ui_metrics(),
                        &app.commands.macros.status,
                        &app.settings.summary().language,
                        cx,
                    )
                });
                panel.clone().into_any_element()
            }
            AutomationPage::MacroInput if app.macro_prompt_identity().is_some() => {
                app.macro_input_view(cx)
            }
            AutomationPage::ScriptBindings if app.commands.scripts.ui.pending.is_some() => {
                let panel = bindings.as_ref().unwrap();
                let appearance = crate::features::local_form::FormAppearance::from_app(app);
                panel.update(cx, |panel, cx| {
                    panel.sync(appearance, &app.commands.scripts.ui.status, cx)
                });
                panel.clone().into_any_element()
            }
            AutomationPage::Runs => app.script_runs_view(cx),
            _ => app.macro_library_view(cx),
        });
        if changed_page {
            self.app.update(cx, |app, cx| {
                if let Some(panel) = &script {
                    panel.update(cx, |panel, cx| panel.focus(window, cx));
                } else if let Some(panel) = &trigger {
                    let field = panel.update(cx, |panel, cx| panel.mount_name(cx));
                    window.focus(&field.read(cx).focus_handle(), cx);
                } else if let Some(panel) = &parameters {
                    if let Some(field) = panel.read(cx).first_field() {
                        window.focus(&field.read(cx).focus_handle(), cx);
                    }
                } else {
                    let field = match page {
                        AutomationPage::MacroEditor => Some("macro.name"),
                        AutomationPage::MacroInput => Some("macro.input"),
                        AutomationPage::Library => Some("macro.search"),
                        _ => None,
                    }
                    .and_then(|id| app.existing_text_input(id));
                    if let Some(field) = field {
                        let focus = field.read(cx).focus_handle();
                        window.focus(&focus, cx);
                    }
                }
            });
        }
        let close_app = self.app.clone();
        let on_close: ChildWindowCloseHandler = Rc::new(move |window, cx| {
            if !window.has_active_nya_dialog(cx) {
                close_window(&close_app, window, cx);
                window.remove_window();
            }
        });
        let header_close = on_close.clone();
        let title = t!("automation.title").into_owned();
        window.set_window_title(&title);
        focus_child_window_shell_if_idle(&self.focus, window, cx);
        child_window_root(&self.focus, !page.is_editor(), on_close)
            .id("automation-window")
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .font(font)
            .text_size(px(font_size))
            .child(child_window_header(
                palette,
                title,
                None,
                self.chrome,
                window,
                cx,
                move |_, window, cx| header_close(window, cx),
            ))
            .child(
                div()
                    .id("automation-content")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(content),
            )
            .into_any_element()
    }
}

pub(super) fn close_window(app: &Entity<NyaTermApp>, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    app.update(cx, |app, cx| {
        if app
            .commands
            .automation
            .window
            .handle()
            .is_some_and(|handle| handle.window_id() == id)
        {
            app.finish_automation_window_close(false, cx);
        }
    });
}

pub(super) fn open_window(app: Entity<NyaTermApp>, cx: &mut App) {
    let spec = ChildWindowSpec::modal_editor(t!("automation.title").into_owned(), 1040., 720.)
        .min_size(760., 520.);
    let chrome = spec.chrome();
    let parent = app.read(cx).shell.main_window();
    let options = child_window_options(&spec, parent, cx);
    let close_app = app.clone();
    let view_app = app.clone();
    let result: anyhow::Result<NyaWindowHandle> =
        cx.open_window_sync(options, move |window, cx| {
            if let Some(parent) = parent {
                nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
            }
            window.on_window_should_close(cx, move |window, cx| {
                if window.has_active_nya_dialog(cx) {
                    return false;
                }
                close_window(&close_app, window, cx);
                true
            });
            let view = cx.new(|cx| {
                let subscription = cx.observe(&view_app, |_, _, cx| cx.notify());
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                AutomationWindow {
                    app: view_app,
                    focus,
                    chrome,
                    rendered_page: None,
                    _subscription: subscription,
                }
            });
            cx.new(|cx| nya_root(view, window, cx))
        });
    app.update(cx, |app, cx| {
        match result {
            Ok(handle) => app.commands.automation.window.finish_open(handle),
            Err(_) => {
                app.commands.automation.window.fail_open();
                app.commands.automation.failed_prompt = app.macro_prompt_identity();
                app.commands.macros.take_pending(cx);
                app.commands.scripts.ui.pending = None;
                app.commands.scripts.ui.generation += 1;
                app.commands.scripts.ui.busy = false;
                if let Some(input) = app.commands.automation.input.take() {
                    app.commands.automation.page =
                        input.return_page.unwrap_or(AutomationPage::Library);
                } else if matches!(
                    app.commands.automation.page,
                    AutomationPage::MacroVariables | AutomationPage::ScriptBindings
                ) {
                    app.commands.automation.page = app.commands.automation.return_page;
                }
                app.shell
                    .set_status(t!("automation.openFailed").into_owned());
            }
        }
        cx.notify();
    });
}
