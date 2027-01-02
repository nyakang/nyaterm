use gpui::{AnyElement, App, IntoElement, MouseButton, Window, div, prelude::*, px, rgb, svg};
use nyaterm_files::sftp::SftpRemoteIdentity;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaIconButton, NyaInputShell, NyaPopover, NyaPopoverAlign, NyaPopoverGroup,
    NyaPopoverPlacement, NyaScrollable, ThemePalette, presentation::gpui_code_font_family,
};

#[derive(Clone, Copy)]
pub enum Field {
    Owner,
    Group,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Group => "group",
        }
    }
}

pub enum Action {
    Select(SftpRemoteIdentity),
    Dismiss,
}

pub struct Picker<'a> {
    pub field: Field,
    pub open: bool,
    pub filtering: bool,
    pub loading: bool,
    pub saving: bool,
    pub value: &'a str,
    pub candidates: &'a [SftpRemoteIdentity],
}

fn visible_identities<'a>(
    candidates: &'a [SftpRemoteIdentity],
    value: &str,
    filtering: bool,
) -> impl Iterator<Item = &'a SftpRemoteIdentity> {
    let query = if filtering {
        value.trim().to_ascii_lowercase()
    } else {
        String::new()
    };
    candidates
        .iter()
        .filter(move |identity| {
            query.is_empty()
                || identity.name.to_ascii_lowercase().contains(&query)
                || identity.id.to_string().contains(&query)
        })
        .take(200)
}

impl Picker<'_> {
    fn content(
        &self,
        palette: ThemePalette,
        row_height: f32,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> gpui::Div {
        let Self {
            field,
            value,
            candidates,
            filtering,
            loading,
            ..
        } = *self;
        let visible = visible_identities(candidates, value, filtering).collect::<Vec<_>>();
        let max_visible_rows = 8usize;
        let needs_scrollbar = visible.len() > max_visible_rows;

        let trimmed_value = value.trim();
        let rows = visible
            .into_iter()
            .map(|identity| {
                let id = format!(
                    "transfer-properties-identity-{}-{}",
                    field.name(),
                    identity.id
                );
                let selector = id.clone();
                let selected =
                    trimmed_value == identity.name || trimmed_value == identity.id.to_string();
                let select = action.clone();
                let identity = identity.clone();
                let name = identity.name.clone();
                let numeric_id = identity.id.to_string();
                div()
                    .id(id)
                    .debug_selector(move || selector.clone())
                    .w_full()
                    .h(px(row_height))
                    .flex_none()
                    .px(px(10.))
                    .rounded(radius::CONTROL)
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(selected, |row| row.bg(rgb(palette.surface_elevated)))
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        select(Action::Select(identity.clone()), cx);
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .text_color(rgb(if selected {
                                palette.accent
                            } else {
                                palette.text
                            }))
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(gpui_code_font_family())
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(numeric_id),
                    )
                    .child(
                        div()
                            .w(px(14.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |slot| {
                                slot.child(
                                    svg()
                                        .path("icons/check.svg")
                                        .size(px(14.))
                                        .text_color(rgb(palette.accent)),
                                )
                            }),
                    )
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty();
        let list = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pl(px(4.))
            .pr(px(if needs_scrollbar { 14. } else { 4. }))
            .when(loading, |this| {
                this.child(
                    div()
                        .px(px(10.))
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("fileExplorer.loading")),
                )
            })
            .when(!loading && empty, |this| {
                this.child(
                    div()
                        .px(px(10.))
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("credentialManager.noMatchingAccounts")),
                )
            })
            .children(rows)
            .max_h(px(row_height * max_visible_rows as f32 + 14.))
            .overflow_y_scrollbar();
        let menu_selector = format!("transfer-properties-{}-menu", field.name());
        div()
            .key_context("TransferPropertiesIdentityPicker")
            .debug_selector(move || menu_selector.clone())
            .w(px(328.))
            .py(px(4.))
            .rounded(radius::CARD)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .shadow_md()
            .child(list)
    }

    pub fn render(
        &self,
        input: NyaInputShell,
        palette: ThemePalette,
        row_height: f32,
        toggle: impl Fn(&mut Window, &mut App) + 'static,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let Self {
            field,
            open,
            saving,
            ..
        } = *self;
        let content = if open {
            self.content(palette, row_height, action.clone())
        } else {
            div()
        };
        let trigger_id = format!("transfer-properties-{}-picker", field.name());
        let trigger_selector = trigger_id.clone();
        let trigger_label = match field {
            Field::Owner => t!("fileExplorer.owner").to_string(),
            Field::Group => t!("fileExplorer.group").to_string(),
        };
        let trigger = div()
            .debug_selector(move || trigger_selector.clone())
            .flex()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                NyaIconButton::new(
                    trigger_id,
                    if open {
                        "icons/chevron-up.svg"
                    } else {
                        "icons/chevron-down.svg"
                    },
                )
                .size(px(22.))
                .icon_size(px(14.))
                .radius(px(4.))
                .color(rgb(if open {
                    palette.text
                } else {
                    palette.text_muted
                }))
                .toggled(open)
                .disabled(saving)
                .tab_stop(false)
                .tooltip(trigger_label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    toggle(window, cx);
                }),
            );
        let escape = action.clone();
        let combobox = input.trailing(trigger).when(open, |shell| {
            shell.on_escape(move |_, cx| {
                escape(Action::Dismiss, cx);
            })
        });
        let dismissal_group = NyaPopoverGroup::default();
        NyaPopover::new(
            format!("transfer-properties-{}-popover", field.name()),
            combobox,
            content,
        )
        .placement(NyaPopoverPlacement::Bottom)
        .align(NyaPopoverAlign::Start)
        .offset(px(4.))
        .appearance(false)
        .trigger_click(false)
        .dismissal_group_root(&dismissal_group)
        .open(open)
        .on_open_change(move |open, _, cx| {
            if !*open {
                action(Action::Dismiss, cx);
            }
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{SftpRemoteIdentity, visible_identities};

    #[test]
    fn matching_precedes_the_row_limit_and_returns_borrowed_identities() {
        let catalog = (0..10000)
            .map(|id| SftpRemoteIdentity {
                id,
                name: format!("account-{id}"),
            })
            .collect::<Vec<_>>();
        let all = visible_identities(&catalog, "account-9876", false).collect::<Vec<_>>();
        assert_eq!(all.len(), 200);
        assert!(std::ptr::eq(all[199], &catalog[199]));
        let matched = visible_identities(&catalog, " ACCOUNT-9876 ", true).collect::<Vec<_>>();
        assert_eq!(matched.len(), 1);
        assert!(std::ptr::eq(matched[0], &catalog[9876]));
        let numeric = [SftpRemoteIdentity {
            id: 1234,
            name: "other".into(),
        }];
        assert_eq!(visible_identities(&numeric, "234", true).count(), 1);
        assert_eq!(visible_identities(&numeric, "absent", true).count(), 0);
    }
}
