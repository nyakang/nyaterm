use gpui::Context;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_core::terminal_macro::trigger::{
    TriggerAction, TriggerDocument, TriggerKey, TriggerMatchMode, TriggerScope,
};
use nyaterm_store::{StoreDomain, store_mutation};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::commands::automation::AutomationPage;
use crate::features::commands::terminal_triggers::TriggerEditorState;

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
        let Some(state) = TriggerEditorState::from_document(document, expected) else {
            return;
        };
        self.forget_text_inputs("trigger.");
        self.forget_send_command_selects("trigger.");
        self.commands.triggers.status.clear();
        self.commands.macros.status.clear();
        self.commands.scripts.ui.status.clear();
        self.activate_terminal_macro_sync(cx);
        self.commands.triggers.editor = Some(state);
        self.open_automation_page(AutomationPage::TriggerEditor, cx);
    }

    pub(in crate::features) fn trigger_editor_is_dirty(&self) -> bool {
        self.commands
            .triggers
            .editor
            .as_ref()
            .is_some_and(TriggerEditorState::is_dirty)
    }

    pub(in crate::features) fn save_terminal_trigger(&mut self, cx: &mut Context<Self>) {
        self.commands.triggers.status.clear();
        if self.commands.macros.busy {
            return;
        }
        let Some(editor) = self.commands.triggers.editor.as_mut() else {
            return;
        };
        if editor.document.name.trim().is_empty() {
            self.commands.triggers.status = t!("trigger.nameRequired").into_owned();
            cx.notify();
            return;
        }
        let Ok(cooldown_ms) = editor.cooldown_input.trim().parse::<u64>() else {
            self.commands.triggers.status = t!("trigger.cooldownInvalid").into_owned();
            cx.notify();
            return;
        };
        editor.draft.cooldown_ms = cooldown_ms;
        editor.sync_document_from_draft();
        if editor.validation_error.is_some() {
            self.commands.triggers.status = t!("trigger.invalid").into_owned();
            cx.notify();
            return;
        }
        let document = editor.document.clone();
        let expected = editor.expected.clone();
        let submitted = document.clone();
        self.commands.macros.busy = true;
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_terminal_macro(document, expected.as_ref())
            }),
            move |this, event, cx| {
                this.commands.macros.busy = false;
                match event.outcome {
                    Ok(catalog) => {
                        this.replace_terminal_macro_catalog(catalog);
                        if let Some(editor) = &mut this.commands.triggers.editor
                            && editor.document.id == submitted.id
                        {
                            editor.expected = Some(submitted.clone());
                            editor.baseline = submitted.clone();
                        }
                        this.commands.triggers.status = t!("macro.saved").into_owned();
                        this.automation_save_completed(&submitted, cx);
                    }
                    Err(_) => {
                        this.commands.triggers.status = t!("macro.saveFailed").into_owned();
                        this.automation_save_failed();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn apply_trigger_input(
        &mut self,
        field: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.commands.triggers.editor.as_mut() else {
            return;
        };
        self.commands.triggers.status.clear();
        match field {
            "name" => editor.document.name = text,
            "description" => editor.document.description = text,
            "pattern" => {
                editor.draft.pattern = text;
                editor.sync_document_from_draft();
            }
            "action.text" => {
                if let TriggerAction::SendText { text: value, .. } = &mut editor.draft.action {
                    *value = text;
                    editor.sync_document_from_draft();
                }
            }
            "cooldown" => {
                editor.cooldown_input = text.clone();
                if let Ok(ms) = text.trim().parse::<u64>() {
                    editor.draft.cooldown_ms = ms;
                    editor.sync_document_from_draft();
                }
            }
            "connection_query" => {
                editor.connection_query = text;
            }
            _ => {}
        }
        cx.notify();
    }

    pub(in crate::features) fn apply_trigger_select(
        &mut self,
        field: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.commands.triggers.editor.as_mut() else {
            return;
        };
        self.commands.triggers.status.clear();
        match field {
            "category" => {
                editor.document.category_id =
                    (value != "uncategorized").then(|| value.to_owned());
            }
            "match_mode" => {
                editor.draft.match_mode = match value {
                    "regex" => TriggerMatchMode::Regex,
                    _ => TriggerMatchMode::Text,
                };
                editor.sync_document_from_draft();
            }
            "action_kind" => {
                let next = match value {
                    "send_key" => TriggerAction::SendKey {
                        key: TriggerKey::Space,
                    },
                    _ => TriggerAction::SendText {
                        text: String::new(),
                        append_enter: true,
                        interpret_escapes: false,
                    },
                };
                if std::mem::discriminant(&editor.draft.action) != std::mem::discriminant(&next) {
                    editor.draft.action = next;
                    editor.sync_document_from_draft();
                    self.forget_text_inputs("trigger.action.");
                    self.forget_send_command_selects("trigger.action.");
                }
            }
            "action.key" => {
                if let Some(key) = TriggerKey::from_id(value)
                    && let TriggerAction::SendKey { key: current } = &mut editor.draft.action
                {
                    *current = key;
                    editor.sync_document_from_draft();
                }
            }
            "scope" => {
                let next = match value {
                    "connections" => match &editor.draft.scope {
                        TriggerScope::Connections { connection_ids } => TriggerScope::Connections {
                            connection_ids: connection_ids.clone(),
                        },
                        TriggerScope::Global => TriggerScope::Connections {
                            connection_ids: Vec::new(),
                        },
                    },
                    _ => TriggerScope::Global,
                };
                editor.draft.scope = next;
                editor.sync_document_from_draft();
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn set_trigger_bool_field(
        &mut self,
        field: &str,
        value: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.commands.triggers.editor.as_mut() else {
            return;
        };
        self.commands.triggers.status.clear();
        match field {
            "enabled" => editor.draft.enabled = value,
            "case_sensitive" => editor.draft.case_sensitive = value,
            "one_shot" => editor.draft.one_shot = value,
            "ignore_alternate_screen" => editor.draft.ignore_alternate_screen = value,
            "append_enter" => {
                if let TriggerAction::SendText { append_enter, .. } = &mut editor.draft.action {
                    *append_enter = value;
                }
            }
            "interpret_escapes" => {
                if let TriggerAction::SendText {
                    interpret_escapes, ..
                } = &mut editor.draft.action
                {
                    *interpret_escapes = value;
                }
            }
            _ => {}
        }
        editor.sync_document_from_draft();
        cx.notify();
    }

    pub(super) fn toggle_trigger_scope_connection(
        &mut self,
        connection_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.commands.triggers.editor.as_mut() else {
            return;
        };
        self.commands.triggers.status.clear();
        let TriggerScope::Connections { connection_ids } = &mut editor.draft.scope else {
            return;
        };
        if let Some(pos) = connection_ids.iter().position(|id| id == &connection_id) {
            connection_ids.remove(pos);
        } else {
            connection_ids.push(connection_id);
        }
        editor.sync_document_from_draft();
        cx.notify();
    }
}
