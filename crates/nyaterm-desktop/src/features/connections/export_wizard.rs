use crate::features::{
    NyaTermApp,
    local_form::{AppearanceChanged, FormAppearance, FormPanel, FormWindow},
    view_widgets::ChildWindowSpec,
};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Render, Subscription, Window,
    div, prelude::*,
};
use nyaterm_connections_gpui::export_wizard::{ExportFormat, ExportNavigation, export_wizard};
use nyaterm_core::session_export::SessionExportScope;
use nyaterm_i18n::t;
use nyaterm_ui::{ChildWindowSlot, NyaDialogWindowExt as _, activate_child_window};

#[derive(Default)]
pub(super) struct ExportWizardState {
    window: ChildWindowSlot,
    active: Option<(Entity<ExportPanel>, Subscription)>,
}

struct ExportPanel {
    appearance: FormAppearance,
    focus: FocusHandle,
    selected: Option<ExportFormat>,
    closed: bool,
}

struct Finished(Option<ExportFormat>);
impl EventEmitter<Finished> for ExportPanel {}
impl EventEmitter<AppearanceChanged> for ExportPanel {}

impl ExportWizardState {
    fn panel(&self) -> Option<&Entity<ExportPanel>> {
        self.active.as_ref().map(|(panel, _)| panel)
    }
}

impl FormPanel for ExportPanel {
    fn appearance(&self) -> &FormAppearance {
        &self.appearance
    }

    fn title(&self) -> String {
        t!("settings.exportConfig").into_owned()
    }

    fn initial_focus(&self) -> Option<FocusHandle> {
        Some(self.focus.clone())
    }
}

impl ExportPanel {
    fn finish(&mut self, format: Option<ExportFormat>, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            cx.emit(Finished(format));
        }
    }

    fn navigate(&mut self, action: ExportNavigation, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            ExportNavigation::Select(format) => {
                self.selected = Some(format);
                window.focus(&self.focus, cx);
                cx.notify();
            }
            ExportNavigation::Next => {
                if let Some(format) = self.selected {
                    self.finish(Some(format), cx);
                    window.remove_window();
                }
            }
            ExportNavigation::Cancel => {
                self.finish(None, cx);
                window.remove_window();
            }
        }
    }
}

impl Render for ExportPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.weak_entity();
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                if !panel.focus.is_focused(window) {
                    return;
                }
                let action = match event.keystroke.key.as_str() {
                    "left" => ExportNavigation::Select(ExportFormat::Excel),
                    "right" => ExportNavigation::Select(ExportFormat::Backup),
                    "enter" => ExportNavigation::Next,
                    _ => return,
                };
                cx.stop_propagation();
                panel.navigate(action, window, cx);
            }))
            .child(export_wizard(
                self.appearance.palette,
                self.selected,
                move |action, window, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.navigate(action, window, cx));
                },
            ))
    }
}

impl NyaTermApp {
    pub(in crate::features) fn export_wizard_is_open_or_pending(&self) -> bool {
        self.connection_state
            .export_wizard
            .window
            .is_open_or_pending()
    }

    pub(in crate::features) fn close_export_wizard(&mut self, cx: &mut Context<Self>) {
        let wizard = std::mem::take(&mut self.connection_state.export_wizard);
        if let Some(handle) = wizard.window.handle() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    pub(in crate::features) fn sync_export_wizard_appearance(&self, cx: &mut App) {
        if let Some(panel) = self.connection_state.export_wizard.panel() {
            let appearance = FormAppearance::from_app(self);
            if panel.read(cx).appearance != appearance {
                panel.update(cx, |panel, cx| {
                    panel.appearance = appearance;
                    cx.emit(AppearanceChanged);
                    cx.notify();
                });
            }
        }
    }

    pub(in crate::features) fn open_export_wizard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() || window.has_active_nya_dialog(cx) {
            return;
        }
        if let Some(handle) = self.connection_state.export_wizard.window.handle() {
            activate_child_window(
                &cx.entity(),
                handle,
                |app| Some(&mut app.connection_state.export_wizard.window),
                cx,
            );
            return;
        }
        if self.settings.config_path_prompt_active() {
            self.shell.set_status(t!("settings.backupOrSyncPromptOpen"));
            cx.notify();
            return;
        }
        if !self.connection_state.export_wizard.window.begin_open() {
            return;
        }
        let origin = window.window_handle();
        let panel = cx.new(|cx| ExportPanel {
            appearance: FormAppearance::from_app(self),
            focus: cx.focus_handle(),
            selected: None,
            closed: false,
        });
        let events = cx.subscribe(&panel, move |app, panel, event: &Finished, cx| {
            if app.connection_state.export_wizard.panel() != Some(&panel) {
                return;
            }
            app.connection_state.export_wizard = Default::default();
            cx.notify();
            let Some(format) = event.0 else { return };
            // Resume in the originating workspace after the modal child releases its owner.
            let owner = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = cx.update_window(origin, |_, window, cx| {
                    let _ = owner.update(cx, |app, cx| match format {
                        ExportFormat::Excel => {
                            app.open_session_export(SessionExportScope::All, window, cx)
                        }
                        ExportFormat::Backup => {
                            app.prompt_encrypted_portable_snapshot_export(window, cx)
                        }
                    });
                });
            });
        });
        self.connection_state.export_wizard.active = Some((panel.clone(), events));
        cx.notify();
        let owner = cx.entity();
        cx.defer(move |cx| {
            let wizard = &owner.read(cx).connection_state.export_wizard;
            if wizard.panel() != Some(&panel) {
                return;
            }
            let spec = ChildWindowSpec::modal_editor(panel.read(cx).title(), 560., 336.)
                .min_size(480., 300.);
            let result =
                FormWindow::open(&owner, panel, spec, |panel, cx| panel.finish(None, cx), cx);
            owner.update(cx, |app, cx| {
                match result {
                    Ok(handle) => app
                        .connection_state
                        .export_wizard
                        .window
                        .finish_open(handle),
                    Err(error) => {
                        app.connection_state.export_wizard = Default::default();
                        app.shell
                            .set_status(format!("{}: {error}", t!("settings.exportFailed")));
                    }
                }
                cx.notify();
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::features::{
        layout::title_bar::definition::{TitleMenuCommand, TitleMenuKind},
        test_support::app_with_visible_local_session,
    };
    use crate::models::{SnapshotPasswordPromptKind, TitleMenu};
    use gpui::{
        AppContext as _, Context, IntoElement, Render, TestAppContext, VisualTestContext, Window,
        div,
    };
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn export_wizard_routes_both_formats_and_cancels_without_exporting(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-export-wizard");
        let app = app_with_visible_local_session(cx, &dir, "export");
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            nyaterm_ui::child_window::shell::init_key_bindings(cx);
        });
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let menu = app.title_menu_definitions(TitleMenu::File, cx);
            let import = menu
                .iter()
                .position(|entry| {
                    entry.kind == TitleMenuKind::Action(Some(TitleMenuCommand::ImportConfig))
                })
                .unwrap();
            let [export] = &menu[import + 1..] else {
                panic!("expected a single export item")
            };
            assert_eq!(
                export.kind,
                TitleMenuKind::Action(Some(TitleMenuCommand::ExportConfig))
            );
            assert_eq!(
                export.label.as_ref(),
                nyaterm_i18n::t!("settings.exportConfig").as_ref()
            );
        });
        let host = cx.new(|_| Host);
        let parent = cx.add_window(move |window, cx| nya_root(host, window, cx));
        app.update(cx, |app, _| app.shell.remember_main_window(parent));
        let open = |cx: &mut TestAppContext| {
            cx.update_window(parent.into(), |_, window, cx| {
                app.update(cx, |app, cx| {
                    app.execute_title_menu_command(&TitleMenuCommand::ExportConfig, window, cx);
                });
            })
            .unwrap();
            cx.run_until_parked();
            let handle = app.read_with(cx, |app, _| {
                app.connection_state.export_wizard.window.handle().unwrap()
            });
            cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
            handle
        };
        let chooser = open(cx);
        assert_eq!(open(cx), chooser);
        cx.simulate_keystrokes(chooser.into(), "enter");
        assert!(app.read_with(cx, |app, _| app.export_wizard_is_open_or_pending()));
        cx.simulate_keystrokes(chooser.into(), "right escape");
        app.read_with(cx, |app, _| {
            assert!(!app.export_wizard_is_open_or_pending());
            assert!(!app.settings.snapshot_password_prompt_active());
            assert!(app.connection_state.export.is_none());
        });

        let chooser = open(cx);
        cx.simulate_keystrokes(chooser.into(), "right left enter");
        cx.update_window(parent.into(), |_, window, cx| {
            assert!(window.has_active_nya_dialog(cx));
            assert!(app.read(cx).connection_state.export.is_some());
            window.close_nya_dialog(cx);
        })
        .unwrap();
        cx.run_until_parked();
        let chooser = open(cx);
        let mut visual = VisualTestContext::from_window(chooser.into(), cx);
        let excel = visual.debug_bounds("export-wizard-excel").unwrap();
        let backup = visual.debug_bounds("export-wizard-backup").unwrap();
        assert!(excel.right() < backup.left());
        visual.simulate_click(backup.center(), Default::default());
        visual.run_until_parked_with_frame();
        let next = visual.debug_bounds("export-wizard-next").unwrap();
        assert!(backup.bottom() < next.top());
        visual.simulate_click(next.center(), Default::default());
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(!app.export_wizard_is_open_or_pending());
            assert_eq!(
                app.settings.snapshot_password_prompt().unwrap().kind,
                SnapshotPasswordPromptKind::Export
            );
        });
        assert!(!cx.platform().did_prompt_for_new_path());
        cx.update_window(parent.into(), |_, window, cx| {
            window.close_nya_dialog(cx);
        })
        .unwrap();
        cx.run_until_parked();
        let chooser = open(cx);
        cx.simulate_keystrokes(chooser.into(), "left");
        cx.update_window(parent.into(), |_, window, cx| {
            app.update(cx, |app, cx| app.apply_shared_screen_lock(true, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
        assert!(!app.read_with(cx, |app, _| app.export_wizard_is_open_or_pending()));
    }
}
