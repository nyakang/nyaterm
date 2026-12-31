use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_i18n::t;

use gpui::{Context, KeyDownEvent, Window};
use nyaterm_core::{QuickCommand, QuickCommandCategory, uuid};
use nyaterm_store::StoreDomain;

use crate::features::{NyaTermApp, formatting::non_empty_string};
use crate::models::QuickCommandEditorField;
use crate::shortcuts::{
    CommandShortcutTarget, ShortcutBinding, keystroke_to_hotkey_string, validate_command_shortcut,
};

use super::helpers::{unix_millis_now, validated_quick_command_text};

impl crate::models::QuickCommandEditorState {
    pub(in crate::features) fn command_placeholder(&self) -> std::borrow::Cow<'static, str> {
        match self.text_mode {
            QuickCommandTextMode::Literal => t!("quickCommands.rawCommandPlaceholder"),
            QuickCommandTextMode::Plain => t!("quickCommands.plainCommandPlaceholder"),
            QuickCommandTextMode::Script if self.execution_mode == "segmented" => {
                t!("quickCommands.segmentedCommandPlaceholder")
            }
            QuickCommandTextMode::Script => t!("quickCommands.commandPlaceholder"),
        }
    }
}

impl NyaTermApp {
    fn clear_quick_command_category_search_input(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = self.existing_text_input("quick-command.editor.category") {
            input.update(cx, |input, cx| input.set_content_silent("", cx));
        }
    }

    pub(in crate::features) fn set_quick_command_editor_category_picker_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.commands.set_quick_editor_category_picker_open(open) {
            if !open {
                self.clear_quick_command_category_search_input(cx);
            }
            cx.notify();
        }
    }

    pub(in crate::features) fn commit_quick_command_editor_category_choice(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quick_command_category_search_is_composing(window, cx) {
            return;
        }
        if self.commands.commit_quick_editor_category_choice(index) {
            self.clear_quick_command_category_search_input(cx);
            window.focus(self.commands.quick_editor_category_trigger_focus(), cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn highlight_quick_command_editor_category(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.commands.highlight_quick_editor_category(index) {
            cx.notify();
        }
    }

    fn quick_command_category_search_is_composing(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.existing_text_input("quick-command.editor.category")
            .is_some_and(|input| input.update(cx, |input, cx| input.is_composing(window, cx)))
    }

    pub(in crate::features) fn handle_quick_command_category_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.commands.quick_editor_category_picker_is_open() {
            return;
        }
        if self.quick_command_category_search_is_composing(window, cx) {
            // NyaInput owns IME confirmation; do not consume or submit marked text here.
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let plain = !modifiers.shift
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.function;
        match event.keystroke.key.as_str() {
            "enter" => {
                // Consume every Enter, even when no choice can be submitted. Closing
                // the picker must never let the same event save the whole command.
                cx.stop_propagation();
                if plain {
                    let index = self.commands.quick_editor_category_highlight();
                    self.commit_quick_command_editor_category_choice(index, window, cx);
                }
            }
            "up" | "down" if plain => {
                cx.stop_propagation();
                if self
                    .commands
                    .move_quick_editor_category_highlight(event.keystroke.key == "down")
                {
                    cx.notify();
                }
            }
            "escape" => {
                cx.stop_propagation();
                self.set_quick_command_editor_category_picker_open(false, cx);
                window.focus(self.commands.quick_editor_category_trigger_focus(), cx);
            }
            _ => {}
        }
    }

    pub(in crate::features) fn set_quick_command_editor_color(
        &mut self,
        color_tag: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        if self
            .commands
            .set_quick_editor_color(color_tag.map(ToOwned::to_owned))
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_quick_command_editor_icon(
        &mut self,
        icon_tag: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        if self
            .commands
            .set_quick_editor_icon(icon_tag.map(ToOwned::to_owned))
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_quick_command_editor_icon_picker_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.commands.set_quick_editor_icon_picker_open(open) {
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_quick_command_editor_pinned(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.commands.toggle_quick_editor_pinned() {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_quick_command_editor_execution_mode(
        &mut self,
        mode: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.commands.set_quick_editor_execution_mode(mode) {
            self.sync_quick_command_editor_command_placeholder(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_quick_command_editor_segmented_mode(
        &mut self,
        mode: nyaterm_core::QuickCommandSegmentedSendMode,
        cx: &mut Context<Self>,
    ) {
        if let Some(interval) = self.commands.set_quick_editor_segmented_mode(mode) {
            self.reset_text_input("quick-command.editor.segmented-interval", &interval, cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_quick_command_editor_text_mode(
        &mut self,
        mode: QuickCommandTextMode,
        cx: &mut Context<Self>,
    ) {
        if !self.commands.set_quick_editor_text_mode(mode) {
            return;
        }
        self.sync_quick_command_editor_command_placeholder(cx);
        cx.notify();
    }

    fn sync_quick_command_editor_command_placeholder(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.commands.quick_editor() else {
            return;
        };
        let placeholder = editor.command_placeholder();
        if let Some(input) = self.existing_text_input("quick-command.editor.command") {
            input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        }
    }

    pub(in crate::features) fn save_quick_command_editor(&mut self, cx: &mut Context<Self>) {
        let label_required = t!("quickCommands.errorLabelRequired").to_string();
        let command_required = t!("quickCommands.errorCommandRequired").to_string();
        let categories = self.commands.quick_command_categories().to_vec();
        let Some(editor) = self.commands.quick_editor_snapshot() else {
            return;
        };
        if let Some(send) = editor
            .original
            .as_ref()
            .and_then(|command| command.segmented_send.as_ref())
            && let Err(error) = send.validate()
        {
            self.commands.set_quick_editor_error(error, None);
            cx.notify();
            return;
        }
        let label = editor.label.trim().to_string();
        if label.is_empty() {
            self.commands
                .set_quick_editor_error(label_required, Some(QuickCommandEditorField::Label));
            cx.notify();
            return;
        }
        let Some(command_text) = validated_quick_command_text(&editor.command) else {
            self.commands
                .set_quick_editor_error(command_required, Some(QuickCommandEditorField::Command));
            cx.notify();
            return;
        };

        let shortcut = editor.shortcut.trim().to_string();
        if !shortcut.is_empty()
            && let Err(error) = self.validate_quick_shortcut(&editor, &shortcut)
        {
            self.commands
                .set_quick_editor_error(error, Some(QuickCommandEditorField::Shortcut));
            cx.notify();
            return;
        }
        let segmented_send = if editor.execution_mode == "segmented" {
            let Some(interval_ms) = super::helpers::parse_segmented_send_interval(
                &editor.segmented_send_interval_input,
            ) else {
                self.commands.set_quick_editor_error(
                    t!("quickCommands.errorSegmentedIntervalInvalid").to_string(),
                    Some(QuickCommandEditorField::SegmentedInterval),
                );
                cx.notify();
                return;
            };
            Some(nyaterm_core::QuickCommandSegmentedSend {
                mode: editor.segmented_send_mode,
                interval_ms,
                extra: editor
                    .original
                    .as_ref()
                    .and_then(|command| command.segmented_send.as_ref())
                    .map(|send| send.extra.clone())
                    .unwrap_or_default(),
                ..Default::default()
            })
        } else {
            None
        };

        let now = unix_millis_now();
        let original = editor.original.clone();
        let category_draft = editor.category_draft.trim().to_string();
        let (category_id, new_category) = if category_draft.is_empty() {
            (editor.category_id.clone(), None)
        } else if let Some(existing) = categories
            .iter()
            .find(|category| category.name.eq_ignore_ascii_case(&category_draft))
        {
            (Some(existing.id.clone()), None)
        } else {
            let category = QuickCommandCategory {
                id: format!("quick-category-{}", uuid()),
                name: category_draft,
                parent_id: None,
                sort_order: categories
                    .iter()
                    .filter(|category| category.parent_id.is_none())
                    .map(|category| category.sort_order)
                    .max()
                    .unwrap_or(-1)
                    .saturating_add(1),
            };
            (Some(category.id.clone()), Some(category))
        };
        let command = QuickCommand {
            id: original
                .as_ref()
                .map(|command| command.id.clone())
                .unwrap_or_else(|| format!("qc-{}", uuid())),
            label,
            command: command_text,
            shortcut: (!shortcut.is_empty()).then_some(shortcut),
            category_id,
            description: non_empty_string(editor.description.clone()),
            color_tag: editor.color_tag.clone(),
            icon_tag: editor.icon_tag.clone(),
            pinned: editor.pinned.then_some(true),
            execution_mode: Some(if segmented_send.is_some() {
                "append".to_string()
            } else {
                editor.execution_mode.clone()
            }),
            segmented_send,
            raw_send: (editor.text_mode != QuickCommandTextMode::Script).then_some(true),
            normalize_newlines: (editor.text_mode == QuickCommandTextMode::Plain).then_some(true),
            source: original.as_ref().and_then(|command| command.source.clone()),
            risk_level: original
                .as_ref()
                .and_then(|command| command.risk_level.clone()),
            updated_at: Some(now),
            created_at: original
                .as_ref()
                .and_then(|command| command.created_at)
                .or(Some(now)),
            use_count: original.as_ref().and_then(|command| command.use_count),
            sort_order: original.as_ref().and_then(|command| command.sort_order),
            extra: original
                .as_ref()
                .map(|command| command.extra.clone())
                .unwrap_or_default(),
        };

        let Some(save_generation) = self.commands.begin_quick_editor_save() else {
            return;
        };
        let label = command.label.clone();
        let saved_category_id = command.category_id.clone();
        let saved_pinned = command.pinned.unwrap_or_default();
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_quick_command(command, new_category)
            }),
            move |this, event, cx| {
                let current = this.commands.finish_quick_editor_save(save_generation);
                match event.outcome {
                    Ok(config) => {
                        this.replace_quick_command_catalog(config.commands, config.categories, cx);
                        if this.commands.quick_view_mode().is_sidebar() {
                            let target_group = saved_category_id
                                .as_deref()
                                .unwrap_or("uncategorized")
                                .to_string();
                            let mut expanded_changed =
                                this.commands.expand_quick_sidebar_category(target_group);
                            if saved_pinned {
                                expanded_changed |= this
                                    .commands
                                    .expand_quick_sidebar_category("__pinned__".to_string());
                            }
                            if expanded_changed {
                                this.save_quick_command_ui_settings(cx);
                            }
                        }
                        if current {
                            this.commands.close_quick_editor();
                        }
                        this.settings
                            .update_store_status(format!("quick command '{label}' saved"), true);
                    }
                    Err(error) => {
                        if current {
                            this.commands
                                .set_quick_editor_error(error.to_string(), None);
                        }
                        this.settings.update_store_status(
                            format!("quick command save failed: {error}"),
                            false,
                        );
                    }
                }
                this.shell
                    .set_status(this.settings.store_status().message.to_string());
                cx.notify();
            },
            cx,
        );
        if !submitted {
            self.commands.finish_quick_editor_save(save_generation);
        }
        cx.notify();
    }

    fn validate_quick_shortcut(
        &self,
        editor: &crate::models::QuickCommandEditorState,
        shortcut: &str,
    ) -> Result<ShortcutBinding, String> {
        validate_command_shortcut(
            shortcut,
            &CommandShortcutTarget::QuickCommand(
                editor
                    .original
                    .as_ref()
                    .map(|c| c.id.clone())
                    .unwrap_or_default(),
            ),
            self.commands.quick_commands(),
            &self.commands.macros.catalog,
            &self.settings.summary().keybindings,
        )
    }

    pub(in crate::features) fn record_quick_command_shortcut(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.commands.quick_editor() else {
            return;
        };
        if key.key == "escape" {
            window.focus(self.commands.quick_editor_focus(), cx);
            cx.notify();
            return;
        }
        let Some(keys) = keystroke_to_hotkey_string(key) else {
            return;
        };
        // Canonicalize legacy punctuation (e.g. Ctrl+,) before joining alternatives.
        let binding = (|| {
            let combined = if editor.shortcut.is_empty() {
                keys
            } else {
                let previous = ShortcutBinding::parse(&editor.shortcut)
                    .map_err(|_| t!("settings.keybindingsInvalid").into_owned())?;
                format!("{},{}", previous.canonical(), keys)
            };
            self.validate_quick_shortcut(editor, &combined)
        })();
        match binding {
            Ok(binding) => {
                self.commands.apply_quick_editor_input(
                    QuickCommandEditorField::Shortcut,
                    binding.canonical(),
                );
            }
            Err(error) => self
                .commands
                .set_quick_editor_error(error, Some(QuickCommandEditorField::Shortcut)),
        }
        window.focus(self.commands.quick_editor_focus(), cx);
        cx.notify();
    }

    pub(in crate::features) fn handle_quick_command_editor_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        let primary = keystroke.modifiers.platform || keystroke.modifiers.control;
        if primary && !keystroke.modifiers.alt && matches!(keystroke.key.as_str(), "s" | "S") {
            self.save_quick_command_editor(cx);
            return true;
        }
        if primary || keystroke.modifiers.alt || keystroke.modifiers.function {
            return false;
        }

        // The boxes own the text and the clipboard; the dialog owns the keys
        // that close or save it, which the boxes leave unconsumed. The script
        // box takes Enter itself, so an Enter arriving here is a save.
        match keystroke.key.as_str() {
            "escape" => self.close_quick_command_editor(cx),
            "enter" => self.save_quick_command_editor(cx),
            _ => return false,
        }
        true
    }

    /// Apply an edit from one of the quick command editor's inputs.
    pub(in crate::features) fn apply_quick_command_editor_input(
        &mut self,
        field: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let field = match field {
            "label" => QuickCommandEditorField::Label,
            "command" => QuickCommandEditorField::Command,
            "shortcut" => QuickCommandEditorField::Shortcut,
            "category" => QuickCommandEditorField::Category,
            "description" => QuickCommandEditorField::Description,
            "segmented-interval" => QuickCommandEditorField::SegmentedInterval,
            _ => return,
        };
        if self.commands.apply_quick_editor_input(field, text) {
            cx.notify();
        }
    }
}
