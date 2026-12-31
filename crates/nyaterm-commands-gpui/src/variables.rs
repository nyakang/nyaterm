//! Quick command variable presentation. The owner supplies retained controls.
use gpui::{AnyElement, Entity, SharedString, div, prelude::*, px, rgb};
use nyaterm_core::quick_command_script::variables::QuickCommandVariableDef;
use nyaterm_ui::{
    NyaInputShell, NyaInputState, NyaSelect, NyaSelectOption, NyaSelectState, ThemePalette,
    sizing::UiMetrics,
};

pub struct QuickCommandVariablePromptState {
    pub command_id: String,
    pub label: String,
    pub command: String,
    pub execute: bool,
    pub send_to_all: bool,
    pub segmented_send: Option<nyaterm_core::QuickCommandSegmentedSend>,
    pub variables: Vec<QuickCommandVariableDef>,
}

impl QuickCommandVariablePromptState {
    /// Different raw placeholders can refer to the same named parameter.
    pub fn set_value(&mut self, index: usize, value: &str) -> bool {
        let Some(variable) = self.variables.get(index) else {
            return false;
        };
        if variable.value == value {
            return false;
        }
        let (before, rest) = self.variables.split_at_mut(index);
        let (current, after) = rest.split_first_mut().expect("checked index");
        value.clone_into(&mut current.value);
        for other in before.iter_mut().chain(after) {
            if other.name == current.name {
                value.clone_into(&mut other.value);
            }
        }
        true
    }

    /// The preview shows the text as entered. Escaping for the terminal
    /// planner belongs to core and is only applied at submission.
    pub fn preview(&self) -> SharedString {
        let mut result = self.command.clone();
        for variable in &self.variables {
            result = result.replace(&variable.raw, &variable.value);
        }
        result.into()
    }
}

pub enum VariableControl {
    Text(Entity<NyaInputState>),
    Choice(Entity<NyaSelectState>),
}

pub fn variable_options(variable: &QuickCommandVariableDef) -> Vec<NyaSelectOption> {
    variable
        .options
        .iter()
        .map(|option| {
            let label = if option.is_empty() {
                "-"
            } else {
                option.as_str()
            };
            NyaSelectOption::new(option.clone(), label.to_owned())
        })
        .collect()
}

pub struct VariableRow {
    pub id: SharedString,
    pub name: SharedString,
    pub control: VariableControl,
}

pub fn variable_rows(
    rows: &[VariableRow],
    palette: ThemePalette,
    metrics: UiMetrics,
) -> AnyElement {
    div()
        .id("quick-command-variable-fields")
        .flex()
        .flex_col()
        .gap_4()
        .children(rows.iter().enumerate().map(|(index, row)| {
            let field = match &row.control {
                VariableControl::Text(input) => NyaInputShell::new(row.id.clone(), input)
                    .metrics(metrics)
                    .into_any_element(),
                VariableControl::Choice(select) => div()
                    .id(row.id.clone())
                    .w_full()
                    .h(px(metrics.form_control_height()))
                    .child(NyaSelect::new(select))
                    .into_any_element(),
            };
            div()
                .id(SharedString::from(format!(
                    "quick-command-variable-{index}"
                )))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .truncate()
                        .child(row.name.clone()),
                )
                .child(field)
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::QuickCommandVariablePromptState;
    use nyaterm_core::quick_command_script::variables::QuickCommandVariableDef;
    #[test]
    fn variable_values_are_synchronized_by_name_at_the_owner_boundary() {
        let mut prompt = QuickCommandVariablePromptState {
            command_id: "command-1".into(),
            label: "Command".into(),
            command: "{{host}} {{host}}".into(),
            execute: true,
            send_to_all: false,
            segmented_send: None,
            variables: (0..2)
                .map(|_| QuickCommandVariableDef {
                    raw: "{{host}}".into(),
                    name: "host".into(),
                    options: Vec::new(),
                    value: String::new(),
                })
                .collect(),
        };
        assert!(prompt.set_value(1, "prod"));
        assert_eq!(prompt.variables[0].value, "prod");
        assert_eq!(prompt.variables[1].value, "prod");
        assert!(!prompt.set_value(1, "prod"));
        assert!(!prompt.set_value(2, "invalid"));
        assert_eq!(prompt.preview().as_ref(), "prod prod");
        assert!(prompt.set_value(0, r"C:\temp"));
        assert_eq!(prompt.preview().as_ref(), r"C:\temp C:\temp");
    }
}
