use gpui::{AnyElement, App, ClickEvent, IntoElement, Window, div, prelude::*, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, ThemePalette};

pub fn note_chip(
    id: &str,
    title: &str,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .child(
            NyaButton::new(
                format!("ai-note-open-{id}"),
                format!("#{}", nyaterm_core::truncate_preview(title, 22)),
            )
            .small()
            .tooltip(title.to_owned())
            .on_click(open),
        )
        .child(
            NyaButton::new(format!("ai-note-remove-{id}"), "×")
                .small()
                .compact()
                .variant(NyaButtonVariant::Ghost)
                .tooltip(t!("common.remove"))
                .on_click(remove),
        )
        .into_any_element()
}

pub struct SkillDiff(Vec<(similar::ChangeTag, String)>);

impl SkillDiff {
    pub fn between(old: &str, new: &str) -> Self {
        let diff = similar::TextDiff::configure()
            .timeout(std::time::Duration::from_millis(30))
            .diff_lines(old, new);
        let mut blocks: Vec<(similar::ChangeTag, String)> = vec![];
        for change in diff.iter_all_changes() {
            let tag = change.tag();
            if blocks.last().is_none_or(|(previous, _)| *previous != tag) {
                blocks.push((tag, String::new()));
            }
            let line = &mut blocks.last_mut().unwrap().1;
            line.push_str(match tag {
                similar::ChangeTag::Delete => "- ",
                similar::ChangeTag::Insert => "+ ",
                similar::ChangeTag::Equal => "  ",
            });
            line.push_str(change.value());
        }
        Self(blocks)
    }

    pub fn render(&self, palette: ThemePalette) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .text_sm()
            .children(self.0.iter().map(|(tag, text)| {
                let color = match tag {
                    similar::ChangeTag::Delete => palette.danger,
                    similar::ChangeTag::Insert => palette.success,
                    similar::ChangeTag::Equal => palette.text_muted,
                };
                div()
                    .w_full()
                    .text_color(rgb(color))
                    .child(text.trim_end_matches('\n').to_owned())
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::SkillDiff;
    #[test]
    fn skill_diff_marks_removed_and_added_lines() {
        let plan = SkillDiff::between("Title\nOld", "Title\nNew");
        assert_eq!(
            plan.0.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
            ["  Title\n", "- Old", "+ New"]
        );
    }
}
