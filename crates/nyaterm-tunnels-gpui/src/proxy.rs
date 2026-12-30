use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, SharedString, Window, div, px, rgb, rgba,
    svg,
};
use nyaterm_core::{ProxyConfig, ProxyGroup, truncate_preview};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;

use crate::common::{NetworkItemMenuConfig, network_item_overflow_menu};
use crate::models::{NetworkProxyEditorState, proxy_protocol_label};

#[derive(Debug, Clone)]
pub struct ProxySection {
    pub id: String,
    pub label: String,
    pub group: Option<ProxyGroup>,
    pub proxies: Vec<ProxyConfig>,
}

pub fn proxy_sections(
    proxies: &[ProxyConfig],
    groups: &[ProxyGroup],
    ungrouped_label: impl Into<SharedString>,
) -> Vec<ProxySection> {
    let ungrouped_label: SharedString = ungrouped_label.into();
    let valid_group_ids = groups
        .iter()
        .map(|group| group.id.as_str())
        .collect::<HashSet<_>>();
    let mut by_group = HashMap::<String, Vec<ProxyConfig>>::new();
    let mut ungrouped = Vec::<ProxyConfig>::new();

    for proxy in proxies {
        match proxy.group_id.as_deref() {
            Some(group_id) if valid_group_ids.contains(group_id) => {
                by_group
                    .entry(group_id.to_string())
                    .or_default()
                    .push(proxy.clone());
            }
            _ => ungrouped.push(proxy.clone()),
        }
    }

    let mut sections = groups
        .iter()
        .cloned()
        .map(|group| ProxySection {
            id: group.id.clone(),
            label: group.name.clone(),
            proxies: by_group.remove(&group.id).unwrap_or_default(),
            group: Some(group),
        })
        .collect::<Vec<_>>();

    if !ungrouped.is_empty() || sections.is_empty() {
        sections.push(ProxySection {
            id: "__ungrouped__".to_string(),
            label: ungrouped_label.to_string(),
            group: None,
            proxies: ungrouped,
        });
    }

    sections
}

pub fn render_proxy_row(
    proxy: &ProxyConfig,
    code_font_family: SharedString,
    menu: NetworkItemMenuConfig,
    on_edit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_delete: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = menu.palette;
    let is_command = proxy.protocol == "proxycommand";
    let address = if is_command {
        proxy
            .command
            .as_deref()
            .filter(|command| !command.trim().is_empty())
            .map(Cow::Borrowed)
            .unwrap_or_else(|| t!("network.proxyCommand"))
            .to_string()
    } else if let Some(username) = proxy.username.as_deref().filter(|value| !value.is_empty()) {
        format!("{username}@{}:{}", proxy.host, proxy.port)
    } else {
        format!("{}:{}", proxy.host, proxy.port)
    };
    div()
        .px_3()
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(12.))
        .hover(|this| this.bg(rgb(palette.hover)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .truncate()
                        .child(truncate_preview(&proxy.name, 52)),
                )
                .child(
                    div()
                        .mt(px(1.))
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(proxy_protocol_label(&proxy.protocol)),
                )
                .child(
                    div()
                        .mt(px(1.))
                        .font_family(code_font_family)
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .truncate()
                        .child(truncate_preview(&address, 92)),
                ),
        )
        .child(network_item_overflow_menu(menu, on_edit, on_delete))
        .into_any_element()
}

pub struct ProxySectionFrameProps {
    pub palette: ThemePalette,
    pub id: String,
    pub label: String,
    pub item_count: usize,
    pub collapsed: bool,
    pub group_menu: Option<AnyElement>,
    pub rows: Vec<AnyElement>,
    pub on_toggle: Rc<dyn Fn(&mut Window, &mut App)>,
}

pub fn render_proxy_section_frame(props: ProxySectionFrameProps) -> AnyElement {
    let palette = props.palette;
    let mut rows = div().flex().flex_col();
    if props.rows.is_empty() {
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
        let count = props.rows.len();
        for (index, row) in props.rows.into_iter().enumerate() {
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
    let on_toggle = props.on_toggle;

    div()
        .id(SharedString::from(format!("proxy-section-{}", props.id)))
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .child(
            div()
                .id(SharedString::from(format!(
                    "proxy-section-header-{}",
                    props.id
                )))
                .h(px(32.))
                .px_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .bg(rgba((palette.hover << 8) | 0x8c))
                .cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)))
                .on_click(move |_, window, cx| on_toggle(window, cx))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            svg()
                                .size(px(16.))
                                .flex_none()
                                .path(if props.collapsed {
                                    "icons/fe/forward.svg"
                                } else {
                                    "icons/chevron-down.svg"
                                })
                                .text_color(rgb(palette.text_muted)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .child(truncate_preview(&props.label, 48)),
                        )
                        .child(
                            div()
                                .rounded_full()
                                .px_1()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .bg(rgba((palette.text_muted << 8) | 0x1f))
                                .child(props.item_count.to_string()),
                        ),
                )
                .when_some(props.group_menu, |this, menu| this.child(menu)),
        )
        .when(!props.collapsed, |this| this.child(rows))
        .into_any_element()
}

pub struct ProxyEditorInputs {
    pub protocol_selector: AnyElement,
    pub name_input: AnyElement,
    pub group_selector: AnyElement,
    pub command_input: Option<AnyElement>,
    pub host_input: Option<AnyElement>,
    pub port_input: Option<AnyElement>,
    pub username_input: Option<AnyElement>,
    pub password_input: Option<AnyElement>,
}

pub fn render_proxy_editor(
    palette: ThemePalette,
    editor: &NetworkProxyEditorState,
    inputs: ProxyEditorInputs,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("network.proxyDialogDescription")),
        )
        .child(
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .w(px(144.))
                        .flex_none()
                        .child(inputs.protocol_selector),
                )
                .child(div().flex_1().min_w_0().child(inputs.name_input)),
        )
        .child(inputs.group_selector)
        .when(editor.is_proxy_command(), |this| {
            this.child(div().min_h(px(104.)).children(inputs.command_input))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("network.proxyCommandHint")),
                )
        })
        .when(!editor.is_proxy_command(), |this| {
            this.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_2()
                    .children(inputs.host_input)
                    .children(inputs.port_input),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_2()
                    .children(inputs.username_input)
                    .children(inputs.password_input),
            )
        })
        .when_some(editor.error.clone(), |this, error| {
            this.child(div().text_xs().text_color(rgb(palette.danger)).child(error))
        })
        .into_any_element()
}
