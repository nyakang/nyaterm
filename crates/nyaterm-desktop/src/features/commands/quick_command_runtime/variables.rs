use gpui::{App, Context, KeyDownEvent};

use crate::features::NyaTermApp;
use crate::features::commands::state::quick_command_variable_input_id;
use nyaterm_core::quick_command_script::variables::substitute_quick_command_variables;

impl NyaTermApp {
    /// Adopt text already shown by the prompt's retained input fields.
    ///
    /// The variable text inputs are keyed by position and outlive one prompt,
    /// so reopening a command displays the previous values. Preview and
    /// submission read `prompt.variables`, so copy those retained values into
    /// that state before the dialog renders; otherwise a visible parameter is
    /// substituted with nothing when the command is previewed and sent.
    pub(in crate::features) fn adopt_retained_quick_command_variable_values(&mut self, cx: &App) {
        let Some(prompt) = self.commands.quick_variable_prompt() else {
            return;
        };
        let retained = prompt
            .variables
            .iter()
            .enumerate()
            .filter(|(_, variable)| variable.options.is_empty())
            .filter_map(|(index, _)| {
                self.existing_text_input(quick_command_variable_input_id(index))
                    .map(|field| (index, field))
            })
            .collect::<Vec<_>>();
        for (index, field) in retained {
            self.commands
                .set_quick_variable_value(index, field.read(cx).value(cx));
        }
    }

    pub(in crate::features) fn cancel_quick_command_variable_prompt(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.commands.clear_quick_variable_prompt();
        self.shell
            .set_status("quick command variables cancelled".to_string());
        cx.notify();
    }

    pub(in crate::features) fn submit_quick_command_variable_prompt(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.commands.take_quick_variable_prompt() else {
            return;
        };
        let command_text = substitute_quick_command_variables(&prompt.command, &prompt.variables);
        self.send_resolved_quick_command_with_segmented(
            prompt.command_id,
            prompt.label,
            command_text,
            super::run::QuickCommandSendOptions {
                text_mode: nyaterm_core::quick_command_script::QuickCommandTextMode::Script,
                execute: prompt.execute,
                send_to_all: prompt.send_to_all,
                segmented_send: prompt.segmented_send.clone(),
            },
            cx,
        );
    }

    pub(in crate::features) fn handle_quick_command_variable_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        let primary = keystroke.modifiers.platform || keystroke.modifiers.control;
        if primary || keystroke.modifiers.alt || keystroke.modifiers.function {
            return false;
        }

        // Every field owns its own text, clipboard, and — for an option list — its
        // own arrow keys. What is left is the dialog's own two keys.
        match keystroke.key.as_str() {
            "escape" => self.cancel_quick_command_variable_prompt(cx),
            "enter" => self.submit_quick_command_variable_prompt(cx),
            _ => return false,
        }
        true
    }

    /// Apply an edit from one of the variable prompt's boxes.
    pub(in crate::features) fn apply_quick_command_variable(
        &mut self,
        index: usize,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if self.commands.set_quick_variable_value(index, text) {
            cx.notify();
        }
    }
}
