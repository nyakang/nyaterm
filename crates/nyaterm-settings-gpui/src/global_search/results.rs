use std::rc::Rc;

use gpui::{
    AnyElement, App, Entity, IntoElement, ScrollAnchor, Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaInputState, NyaSearchInput, ThemePalette};

use crate::global_search::catalog::SearchEntry;

pub type GlobalSearchAction = Rc<dyn Fn(&mut Window, &mut App)>;
pub type GlobalSearchNavigation = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type GlobalSearchSelection = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub struct GlobalSearchControlCallbacks {
    pub on_clear: GlobalSearchAction,
    pub on_vertical_navigation: GlobalSearchNavigation,
    pub on_plain_enter: GlobalSearchAction,
    pub on_escape: GlobalSearchAction,
}

pub fn render_global_search_control(
    input: &Entity<NyaInputState>,
    query_non_empty: bool,
    control_height: f32,
    callbacks: GlobalSearchControlCallbacks,
) -> impl IntoElement + use<> {
    let on_clear = callbacks.on_clear;
    let on_vertical = callbacks.on_vertical_navigation;
    let on_enter = callbacks.on_plain_enter;
    let on_escape = callbacks.on_escape;
    let clear = NyaButton::new("settings-search-clear", "×")
        .variant(NyaButtonVariant::Ghost)
        .tooltip(t!("settings.globalSearch.clear"))
        .on_click(move |_, window, cx| on_clear(window, cx));
    div()
        .w_full()
        .min_w_0()
        .h(px(control_height))
        .debug_selector(|| "settings-global-search-control".into())
        .child(
            NyaSearchInput::new("settings-global-search", input)
                .when(query_non_empty, |input| input.trailing(clear))
                .on_vertical_navigation(move |down, window, cx| on_vertical(*down, window, cx))
                .on_plain_enter(move |window, cx| on_enter(window, cx))
                .on_escape(move |window, cx| on_escape(window, cx)),
        )
}

pub struct GlobalSearchResultsCallbacks {
    pub on_clear: GlobalSearchAction,
    pub on_select: GlobalSearchSelection,
}

pub fn render_global_search_results(
    palette: ThemePalette,
    entries: &[SearchEntry],
    results: &[usize],
    anchors: &[ScrollAnchor],
    selected: usize,
    callbacks: GlobalSearchResultsCallbacks,
) -> AnyElement {
    let mut rows = div().min_w_0().flex().flex_col();
    if results.is_empty() {
        let on_clear = callbacks.on_clear;
        return rows
            .child(
                div()
                    .py_6()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("settings.globalSearch.empty")),
            )
            .child(
                NyaButton::new(
                    "settings-search-empty-clear",
                    t!("settings.globalSearch.clear"),
                )
                .on_click(move |_, window, cx| on_clear(window, cx)),
            )
            .into_any_element();
    }
    for (position, &index) in results.iter().enumerate() {
        let entry = &entries[index];
        let on_select = callbacks.on_select.clone();
        let is_selected = position == selected;
        rows = rows.child(
            div()
                .id(("settings-search-result", position))
                .min_w_0()
                .mx_1p5()
                .my(px(2.))
                .px_3()
                .py_2p5()
                .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
                .anchor_scroll(Some(anchors[position].clone()))
                .border_1()
                .border_color(if is_selected {
                    rgba(palette.selection_border_rgba())
                } else {
                    rgba(0x00000000)
                })
                .cursor_pointer()
                .when(is_selected, |row| row.bg(rgba(palette.selection_bg_rgba())))
                .hover(move |row| {
                    row.bg(if is_selected {
                        rgba(palette.selection_hover_rgba())
                    } else {
                        rgb(palette.hover)
                    })
                })
                .on_click(move |_, window, cx| on_select(position, window, cx))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(entry.path.clone()),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                        .text_color(rgb(palette.text))
                        .child(entry.label.clone()),
                )
                .when(!entry.description.is_empty(), |row| {
                    row.child(
                        div()
                            .mt_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(entry.description.clone()),
                    )
                }),
        );
    }
    rows.into_any_element()
}

#[cfg(test)]
mod tests {
    use crate::global_search::catalog::{
        DEFINITIONS, ShortcutSearchDescriptor, build_index, fallback_chain, find,
    };

    #[test]
    fn skill_settings_resolve_to_the_rules_and_skills_page() {
        nyaterm_i18n::preload().unwrap();
        let entries = build_index("zh-CN", &[]);
        for (query, key) in [
            ("管理技能", "skills.local"),
            ("Automatically match Skills", "skills.autoMatch"),
            ("规则技能", "ai.rules"),
        ] {
            let entry = &entries[find(&entries, query)[0]];
            assert_eq!(entry.target.tab, crate::models::SettingsTab::AiRules);
            assert_eq!(entry.target.key, key);
            assert!(entry.path.ends_with("规则技能"));
        }
    }

    #[test]
    fn global_search_catalog_builds_and_ranks_matches() {
        nyaterm_i18n::preload().unwrap();
        let shortcuts = [ShortcutSearchDescriptor {
            label_key: "shortcuts.newTab",
            keys: "ctrl-t".into(),
            display_keys: "Ctrl+T".into(),
            disabled: false,
        }];
        let entries = build_index("en", &shortcuts);
        assert!(!entries.is_empty());
        assert!(DEFINITIONS.len() > 100);
        let hits = find(&entries, "Ctrl+T");
        assert!(!hits.is_empty());
        let chain = fallback_chain(&entries[hits[0]]);
        assert_eq!(chain.last().map(|id| id.key), Some("__page__"));
    }
}
