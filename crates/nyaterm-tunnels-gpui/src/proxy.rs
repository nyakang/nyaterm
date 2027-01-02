use crate::{editor::controls::Controls, models::NetworkProxyEditorField as Field};
use gpui::Entity;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaInputState, NyaNumberInputState, NyaSelectState, sizing::UiMetrics};
use std::borrow::Cow;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, SharedString, Window, div, px, rgb, rgba,
    svg,
};
use nyaterm_core::{ProxyConfig, truncate_preview};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;

use crate::common::{NetworkAction, NetworkItemMenuConfig, network_item_overflow_menu};
use crate::models::{NetworkProxyEditorState, proxy_protocol_label};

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
    pub on_toggle: NetworkAction,
}

pub fn render_proxy_section_frame(props: ProxySectionFrameProps) -> AnyElement {
    let palette = props.palette;
    let on_toggle = props.on_toggle;

    div()
        .id(SharedString::from(format!("proxy-section-{}", props.id)))
        .rounded(radius::CONTROL)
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
        .when(!props.collapsed, |this| {
            this.child(crate::common::section_rows(palette, props.rows))
        })
        .into_any_element()
}

pub struct ProxyEditorInputs {
    pub metrics: UiMetrics,
    pub protocol_selector: Entity<NyaSelectState>,
    pub name_input: Entity<NyaInputState>,
    pub group_selector: Entity<NyaSelectState>,
    pub command_input: Entity<NyaInputState>,
    pub host_input: Entity<NyaInputState>,
    pub port_input: Entity<NyaNumberInputState>,
    pub username_input: Entity<NyaInputState>,
    pub password_input: Entity<NyaInputState>,
}

pub fn render_proxy_editor(
    palette: ThemePalette,
    editor: &NetworkProxyEditorState,
    inputs: ProxyEditorInputs,
) -> AnyElement {
    let controls = Controls(palette, inputs.metrics);
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .gap_3()
                .child(div().w(px(144.)).flex_none().child(controls.select(
                    "network-proxy-editor-protocol",
                    t!("settings.proxyProtocol"),
                    &inputs.protocol_selector,
                )))
                .child(div().flex_1().min_w_0().child(controls.input(
                    Field::Name.id(),
                    t!("network.proxyName"),
                    &inputs.name_input,
                ))),
        )
        .child(controls.select(
            "network-proxy-editor-group",
            t!("network.group"),
            &inputs.group_selector,
        ))
        .child(
            nyaterm_ui::presentation::forms::section(palette)
                .when(editor.is_proxy_command(), |this| {
                    this.child(div().min_h(px(104.)).child(controls.input(
                        Field::Command.id(),
                        t!("network.proxyCommand"),
                        &inputs.command_input,
                    )))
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
                            .child(controls.input(
                                Field::Host.id(),
                                t!("settings.proxyHost"),
                                &inputs.host_input,
                            ))
                            .child(controls.port(
                                Field::Port.id(),
                                t!("settings.proxyPort"),
                                &inputs.port_input,
                            )),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_2()
                            .child(controls.input(
                                Field::Username.id(),
                                t!("network.proxyUsername"),
                                &inputs.username_input,
                            ))
                            .child(controls.input(
                                Field::Password.id(),
                                t!("network.proxyPassword"),
                                &inputs.password_input,
                            )),
                    )
                }),
        )
        .when_some(editor.error.clone(), |this, error| {
            this.child(nyaterm_ui::presentation::forms::validation_message(
                palette, error,
            ))
        })
        .into_any_element()
}
