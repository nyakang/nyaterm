use super::super::variable_panel::{
    QuickVariablePanel, VariableAction, VariableAppearance, VariableRequest,
};
use crate::features::NyaTermApp;
use gpui::{AppContext as _, Context, Entity};
use nyaterm_commands_gpui::variables::QuickCommandVariablePromptState;
use nyaterm_core::quick_command_script::variables::substitute_quick_command_variables;

impl NyaTermApp {
    fn variable_appearance(&self) -> VariableAppearance {
        let palette = self.theme_palette();
        VariableAppearance {
            palette,
            surface: self.shell_surface_color(palette.bg),
            metrics: self.effective_ui_metrics(),
            viewport: self.shell.viewport_size(),
        }
    }

    pub(in crate::features) fn open_quick_variables(
        &mut self,
        prompt: QuickCommandVariablePromptState,
        cx: &mut Context<Self>,
    ) {
        let appearance = self.variable_appearance();
        let panel = if let Some(panel) = self.commands.quick_variable_panel() {
            panel.clone()
        } else {
            let return_focus = self.terminal.input_focus().clone();
            let panel = cx.new(|cx| QuickVariablePanel::new(appearance, return_focus, cx));
            cx.subscribe(&panel, Self::handle_variable_request).detach();
            self.commands.install_variable_panel(panel.clone());
            panel
        };
        panel.update(cx, |panel, cx| panel.open(prompt, appearance, cx));
        cx.notify();
    }

    fn handle_variable_request(
        &mut self,
        panel: Entity<QuickVariablePanel>,
        request: &VariableRequest,
        cx: &mut Context<Self>,
    ) {
        if self.commands.quick_variable_panel() != Some(&panel)
            || panel.read(cx).generation() != request.generation
        {
            return;
        }
        let Some(prompt) = panel.update(cx, |panel, _| panel.take()) else {
            return;
        };
        match request.action {
            VariableAction::Cancel => self.shell.set_status("quick command variables cancelled"),
            VariableAction::Submit => {
                let command_text =
                    substitute_quick_command_variables(&prompt.command, &prompt.variables);
                self.send_resolved_quick_command_with_segmented(
                    prompt.command_id,
                    prompt.label,
                    command_text,
                    super::run::QuickCommandSendOptions {
                        text_mode: nyaterm_core::quick_command_script::QuickCommandTextMode::Script,
                        execute: prompt.execute,
                        send_to_all: prompt.send_to_all,
                        segmented_send: prompt.segmented_send,
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }

    pub(in crate::features) fn quick_command_variable_prompt_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> Entity<QuickVariablePanel> {
        let panel = self
            .commands
            .quick_variable_panel()
            .expect("visible variable prompt")
            .clone();
        let appearance = self.variable_appearance();
        panel.update(cx, |panel, cx| panel.sync_appearance(appearance, cx));
        panel
    }
}
