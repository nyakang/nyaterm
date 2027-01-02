//! Batch target rows reference the unfiltered option catalog by index.
use gpui::{
    AnyElement, App, IntoElement, UniformListScrollHandle, div, prelude::*, px, rgb, uniform_list,
};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaCheckbox, NyaScrollable, NyaSelectOption, ThemePalette};
use std::{collections::BTreeSet, sync::Arc};

fn matching_indices(options: &[NyaSelectOption], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    options
        .iter()
        .enumerate()
        .filter_map(|(index, option)| option.matches_query(&query).then_some(index))
        .collect()
}

pub struct TargetList {
    pub row: usize,
    pub options: Arc<[NyaSelectOption]>,
    pub selected: BTreeSet<usize>,
    pub scroll: UniformListScrollHandle,
}

impl TargetList {
    pub fn render(
        self,
        palette: ThemePalette,
        query: &str,
        changed: impl Fn(usize, bool, &mut App) + 'static,
    ) -> AnyElement {
        let indices = matching_indices(&self.options, query);
        let shell = div()
            .w_full()
            .border_1()
            .border_color(rgb(palette.border))
            .rounded(radius::CONTROL);
        if indices.is_empty() {
            return shell
                .p_3()
                .text_color(rgb(palette.text_muted))
                .child(t!("automation.noTargets"))
                .into_any_element();
        }
        let height = (indices.len() * 32).min(210) as f32;
        let changed = std::rc::Rc::new(changed);
        let list = uniform_list(
            format!("script-targets-{}", self.row),
            indices.len(),
            move |range, _, _| {
                range
                    .map(|i| {
                        let index = indices[i];
                        let changed = changed.clone();
                        div()
                            .h(px(32.))
                            .w_full()
                            .px_2()
                            .flex()
                            .items_center()
                            .child(
                                NyaCheckbox::new(format!("script-batch-{}-{index}", self.row))
                                    .checked(self.selected.contains(&index))
                                    .label(self.options[index].label().clone())
                                    .on_click(move |checked, _, cx| changed(index, *checked, cx)),
                            )
                    })
                    .collect::<Vec<_>>()
            },
        )
        .size_full()
        .track_scroll(&self.scroll);
        shell
            .relative()
            .h(px(height + 2.))
            .child(list)
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::matching_indices;
    use nyaterm_ui::NyaSelectOption;

    #[test]
    fn search_preserves_original_indices_across_the_catalog() {
        let choices = (0..1000)
            .map(|i| NyaSelectOption::new(i.to_string(), format!("Session {i}")))
            .collect::<Vec<_>>();
        assert_eq!(
            matching_indices(&choices, "SESSION 99"),
            [99, 990, 991, 992, 993, 994, 995, 996, 997, 998, 999]
        );
        assert_eq!(matching_indices(&choices, "").len(), 1000);
        assert!(matching_indices(&choices, "not present").is_empty());
    }
}
