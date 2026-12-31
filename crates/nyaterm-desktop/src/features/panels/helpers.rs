pub(in crate::features::panels) use nyaterm_commands_gpui::components::{
    QuickCommandCategoryOption, quick_command_category_options,
};
pub(in crate::features::panels) use nyaterm_core::quick_command_list::filtered_quick_commands;

pub(in crate::features::panels) fn terminal_action_prompt_text(
    text: &str,
    max_chars: usize,
) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let tail = trimmed
        .chars()
        .rev()
        .take(max_chars)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    format!("[truncated to last {max_chars} chars]\n{tail}")
}
