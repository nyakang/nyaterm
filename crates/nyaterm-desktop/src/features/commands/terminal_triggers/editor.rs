use super::{
    TriggerMount,
    panel::{Request, TriggerEditorPanel},
};
use crate::features::commands::automation::AutomationPage;
use crate::features::{NyaTermApp, local_form::FormAppearance};
use gpui::{AppContext as _, Context};
use nyaterm_commands_gpui::trigger_editor::ConnectionChoice;
use nyaterm_core::{
    ConnectionType,
    terminal_macro::{
        TerminalMacro,
        trigger::{
            TriggerAction, TriggerDocument, TriggerKey,
            editor::{SaveError, TriggerEditor},
        },
    },
};
use nyaterm_i18n::t;
use nyaterm_store::{StoreDomain, store_mutation};
use std::{rc::Rc, sync::Arc};

fn terminal_choices(app: &NyaTermApp) -> Rc<[ConnectionChoice]> {
    app.connection_state
        .connections()
        .iter()
        .filter(|conn| {
            matches!(
                conn.config,
                ConnectionType::Ssh { .. }
                    | ConnectionType::Et { .. }
                    | ConnectionType::Mosh { .. }
                    | ConnectionType::Telnet { .. }
                    | ConnectionType::Serial { .. }
                    | ConnectionType::LocalTerminal { .. }
                    | ConnectionType::Adb { .. }
            )
        })
        .map(|conn| ConnectionChoice {
            id: conn.id.clone().into(),
            name: conn.name.clone().into(),
        })
        .collect()
}

impl TriggerMount {
    pub(in crate::features) fn sync(&self, app: &NyaTermApp, cx: &mut gpui::App) {
        let appearance = FormAppearance::from_app(app);
        let revision = app.connection_state.catalog_revisions().0;
        let categories = app.commands.quick_command_categories();
        let saving = app.commands.macros.busy;
        let panel = self.panel.read(cx);
        if panel.appearance == appearance
            && panel.revision == revision
            && panel.saving == saving
            && panel.categories == categories
        {
            return;
        }
        self.panel.update(cx, |panel, cx| {
            panel.appearance = appearance;
            panel.saving = saving;
            if panel.revision != revision {
                panel.choices = terminal_choices(app);
                panel.revision = revision;
            }
            if panel.categories != categories {
                panel.categories = categories.to_vec();
            }
            cx.notify();
        });
    }
}

impl NyaTermApp {
    pub(in crate::features) fn new_terminal_trigger(&mut self, cx: &mut Context<Self>) {
        let trigger = TriggerDocument::new(
            "--More--".into(),
            TriggerAction::SendKey {
                key: TriggerKey::Space,
            },
        );
        let document = TerminalMacro::new_trigger(
            nyaterm_core::uuid(),
            t!("trigger.untitled").into_owned(),
            trigger,
        );
        self.edit_terminal_trigger(document, None, cx);
    }

    pub(in crate::features) fn edit_terminal_trigger(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        self.request_automation_edit(document, expected, cx);
    }

    pub(in crate::features) fn edit_terminal_trigger_now(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = TriggerEditor::new(document, expected) else {
            return;
        };
        let panel = cx.new(|cx| {
            TriggerEditorPanel::new(
                editor,
                FormAppearance::from_app(self),
                self.commands.quick_command_categories().to_vec(),
                self.connection_state.catalog_revisions().0,
                terminal_choices(self),
                cx,
            )
        });
        let events = cx.subscribe(&panel, |app, origin, request, cx| {
            if app.security.screen_locked()
                || app.commands.automation.page != AutomationPage::TriggerEditor
                || !app.commands.automation.window.is_open()
                || app
                    .commands
                    .triggers
                    .editor
                    .as_ref()
                    .is_none_or(|mount| mount.panel != origin)
            {
                return;
            }
            match request {
                Request::Library => app.show_automation_library(cx),
                Request::Save => app.save_terminal_trigger(cx),
            }
        });
        self.commands.triggers.status.clear();
        self.commands.macros.status.clear();
        self.commands.scripts.ui.status.clear();
        self.activate_terminal_macro_sync(cx);
        self.commands.triggers.editor = Some(TriggerMount {
            panel,
            _events: events,
        });
        self.open_automation_page(AutomationPage::TriggerEditor, cx);
    }

    pub(in crate::features) fn save_terminal_trigger(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.busy || self.security.screen_locked() {
            return;
        }
        let Some(mount) = self.commands.triggers.editor.as_ref() else {
            return;
        };
        let panel = &mount.panel;
        let editor = &panel.read(cx).editor;
        let submitted = match editor.submission() {
            Ok(value) => Arc::new(value),
            Err(error) => {
                panel.update(cx, |panel, cx| {
                    panel.status = t!(match error {
                        SaveError::NameRequired => "trigger.nameRequired",
                        SaveError::InvalidCooldown => "trigger.cooldownInvalid",
                        SaveError::InvalidRule => "trigger.invalid",
                    })
                    .into_owned()
                    .into();
                    cx.notify();
                });
                return;
            }
        };
        let expected = editor.expected().cloned();
        let origin = panel.entity_id();
        self.commands.triggers.status.clear();
        self.commands.macros.busy = true;
        let document = submitted.clone();
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_terminal_macro((*document).clone(), expected.as_deref())
            }),
            move |this, event, cx| {
                this.commands.macros.busy = false;
                let current = this
                    .commands
                    .triggers
                    .editor
                    .as_ref()
                    .filter(|mount| mount.panel.entity_id() == origin)
                    .map(|mount| mount.panel.clone());
                match event.outcome {
                    Ok(catalog) => {
                        this.replace_terminal_macro_catalog(catalog);
                        if let Some(panel) = current {
                            panel.update(cx, |panel, cx| {
                                panel.editor.saved(submitted.clone());
                                panel.status = t!("macro.saved").into_owned().into();
                                cx.notify();
                            });
                            this.automation_save_completed(&submitted, cx);
                        } else {
                            this.automation_save_failed();
                        }
                    }
                    Err(_) => {
                        if let Some(panel) = current {
                            panel.update(cx, |panel, cx| {
                                panel.status = t!("macro.saveFailed").into_owned().into();
                                cx.notify();
                            });
                        }
                        this.automation_save_failed();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }
}
