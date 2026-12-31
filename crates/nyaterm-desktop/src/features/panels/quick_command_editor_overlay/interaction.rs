use super::{QuickCommandEditorPanel, QuickEditorRequest};
use crate::models::QuickCommandEditorField;
use crate::shortcuts::{ShortcutBinding, keystroke_to_hotkey_string};
use gpui::{Context, KeyDownEvent, Window};
use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_i18n::t;

impl QuickCommandEditorPanel {
    fn clear_quick_command_category_search_input(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = self.form.field("quick-command.editor.category") {
            input.update(cx, |input, cx| input.set_content_silent("", cx));
        }
    }

    pub(in crate::features) fn set_quick_command_editor_category_picker_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.set_quick_editor_category_picker_open(open) {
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
        if self.state.commit_quick_editor_category_choice(index) {
            self.clear_quick_command_category_search_input(cx);
            window.focus(self.state.quick_editor_category_trigger_focus(), cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn highlight_quick_command_editor_category(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.state.highlight_quick_editor_category(index) {
            cx.notify();
        }
    }

    fn quick_command_category_search_is_composing(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.form
            .field("quick-command.editor.category")
            .is_some_and(|input| input.update(cx, |input, cx| input.is_composing(window, cx)))
    }

    pub(in crate::features) fn handle_quick_command_category_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.quick_editor_category_picker_is_open() {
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
                    let index = self.state.quick_editor_category_highlight();
                    self.commit_quick_command_editor_category_choice(index, window, cx);
                }
            }
            "up" | "down" if plain => {
                cx.stop_propagation();
                if self
                    .state
                    .move_quick_editor_category_highlight(event.keystroke.key == "down")
                {
                    cx.notify();
                }
            }
            "escape" => {
                cx.stop_propagation();
                self.set_quick_command_editor_category_picker_open(false, cx);
                window.focus(self.state.quick_editor_category_trigger_focus(), cx);
            }
            _ => {}
        }
    }

    pub(in crate::features) fn set_quick_command_editor_color(
        &mut self,
        color_tag: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.state
            .set_quick_editor_color(color_tag.map(ToOwned::to_owned));
        cx.notify();
    }

    pub(in crate::features) fn set_quick_command_editor_icon(
        &mut self,
        icon_tag: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.state
            .set_quick_editor_icon(icon_tag.map(ToOwned::to_owned));
        cx.notify();
    }

    pub(in crate::features) fn set_quick_command_editor_icon_picker_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.set_quick_editor_icon_picker_open(open) {
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_quick_command_editor_pinned(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.state.toggle_quick_editor_pinned();
        cx.notify();
    }

    pub(in crate::features) fn set_quick_command_editor_execution_mode(
        &mut self,
        mode: &str,
        cx: &mut Context<Self>,
    ) {
        self.state.set_quick_editor_execution_mode(mode);
        cx.notify();
    }

    pub(in crate::features) fn set_quick_command_editor_segmented_mode(
        &mut self,
        mode: nyaterm_core::QuickCommandSegmentedSendMode,
        cx: &mut Context<Self>,
    ) {
        let interval = self.state.set_quick_editor_segmented_mode(mode);
        if let Some(field) = self.form.field("quick-command.editor.segmented-interval") {
            field.update(cx, |input, cx| input.set_content_silent(interval, cx));
        }
        cx.notify();
    }

    pub(in crate::features) fn set_quick_command_editor_text_mode(
        &mut self,
        mode: QuickCommandTextMode,
        cx: &mut Context<Self>,
    ) {
        self.state.draft.text_mode = mode;
        cx.notify();
    }

    pub(in crate::features) fn save_quick_command_editor(&mut self, cx: &mut Context<Self>) {
        if self.state.quick_editor_save_in_flight() {
            return;
        }
        match self.state.draft.prepare_quick_command() {
            Ok(command) => {
                let Some(generation) = self.state.begin_quick_editor_save() else {
                    return;
                };
                cx.emit(QuickEditorRequest::Save {
                    generation,
                    command: Box::new(command),
                    category_draft: self.state.draft.category_draft.clone(),
                });
            }
            Err((message, field)) => self.state.set_quick_editor_error(message, field),
        }
        cx.notify();
    }

    pub(in crate::features) fn record_quick_command_shortcut(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = &self.state.draft;
        if key.key == "escape" {
            window.focus(self.state.quick_editor_focus(), cx);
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
            Ok::<_, String>(combined)
        })();
        match binding {
            Ok(combined) => cx.emit(QuickEditorRequest::ValidateShortcut(combined)),
            Err(error) => self
                .state
                .set_quick_editor_error(error, Some(QuickCommandEditorField::Shortcut)),
        }
        window.focus(self.state.quick_editor_focus(), cx);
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
            "escape" => self.close(cx),
            "enter" => self.save_quick_command_editor(cx),
            _ => return false,
        }
        true
    }
}
