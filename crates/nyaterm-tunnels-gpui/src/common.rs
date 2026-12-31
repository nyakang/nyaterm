use std::borrow::Cow;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, IntoElement, Window, div, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem, ThemePalette};

pub type NetworkAction = Rc<dyn Fn(&mut Window, &mut App)>;
pub type NetworkGroupMoveAction = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

pub struct NetworkItemMenuConfig {
    pub palette: ThemePalette,
    pub id: String,
    pub more_label: Cow<'static, str>,
    pub edit_label: Cow<'static, str>,
    pub move_label: Cow<'static, str>,
    pub delete_label: Cow<'static, str>,
    pub move_items: Vec<NyaMenuItem>,
    pub extra_actions: Vec<NyaMenuItem>,
}

pub fn network_item_overflow_menu(
    config: NetworkItemMenuConfig,
    on_edit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_delete: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let NetworkItemMenuConfig {
        id,
        more_label,
        edit_label,
        move_label,
        delete_label,
        move_items,
        extra_actions,
        ..
    } = config;
    let mut items = vec![
        NyaMenuItem::action(edit_label)
            .icon("icons/net/edit.svg")
            .on_click(on_edit),
    ];
    items.extend(extra_actions);
    if !move_items.is_empty() {
        items.push(NyaMenuItem::submenu(move_label, move_items).icon("icons/net/move.svg"));
    }
    items.extend([
        NyaMenuItem::separator(),
        NyaMenuItem::action(delete_label)
            .icon("icons/net/delete.svg")
            .danger()
            .on_click(on_delete),
    ]);

    NyaDropdownMenu::new(id)
        .icon("icons/session/more.svg")
        .icon_size(px(14.))
        .tooltip(more_label)
        .min_width(px(164.))
        .items(items)
}

pub fn network_move_menu_items(
    current_group_id: Option<&str>,
    groups: impl IntoIterator<Item = (String, String)>,
    on_move: NetworkGroupMoveAction,
) -> Vec<NyaMenuItem> {
    let groups = groups.into_iter().collect::<Vec<_>>();
    let current_group_id =
        current_group_id.filter(|id| groups.iter().any(|(group_id, _)| group_id == id));
    let targets = std::iter::once((None, t!("network.ungrouped").to_string()))
        .chain(groups.into_iter().map(|(id, name)| (Some(id), name)));
    let mut items = Vec::new();
    for (group_id, name) in targets {
        if items.len() == 1 {
            items.push(NyaMenuItem::separator());
        }
        let is_current = group_id.as_deref() == current_group_id;
        let label = if is_current {
            format!("{name} · {}", t!("network.current"))
        } else {
            name
        };
        let on_move = on_move.clone();
        items.push(
            NyaMenuItem::action(label)
                .icon("icons/conn/folder.svg")
                .disabled(is_current)
                .on_click(move |_, window, cx| on_move(group_id.clone(), window, cx)),
        );
    }
    items
}

pub fn render_network_group_editor(
    palette: ThemePalette,
    input: AnyElement,
    error: Option<String>,
) -> AnyElement {
    let name_input = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("network.groupName")),
        )
        .child(input);
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(name_input)
        .when_some(error, |this, error| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(0xfda4af))
                    .child(error),
            )
        })
        .into_any_element()
}

pub(crate) fn section_rows(palette: ThemePalette, items: Vec<AnyElement>) -> impl IntoElement {
    let mut rows = div().flex().flex_col();
    if items.is_empty() {
        rows = rows.child(
            div()
                .border_t_1()
                .border_color(rgb(palette.border))
                .px_2()
                .py_2()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("network.groupEmpty")),
        );
    } else {
        let count = items.len();
        for (index, row) in items.into_iter().enumerate() {
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .when(index + 1 < count, |this| {
                        this.border_b_1().border_color(rgb(palette.border))
                    })
                    .child(row),
            );
        }
    }
    rows
}
