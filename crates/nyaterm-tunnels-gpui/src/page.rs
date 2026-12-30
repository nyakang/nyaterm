use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, Rgba, SharedString, Window, div, px, rgb,
    svg,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaScrollable, NyaTabItem, NyaTabs, ThemePalette};

use crate::models::NetworkTab;

pub enum TunnelsPageAction {
    SelectTab(NetworkTab),
    NewGroup(NetworkTab),
    NewTunnel,
    NewProxy,
}

pub type TunnelsPageHandler = Rc<dyn Fn(TunnelsPageAction, &mut Window, &mut App)>;

pub struct TunnelsPageProps {
    pub palette: ThemePalette,
    pub surface_bg: Rgba,
    pub active_tab: NetworkTab,
    pub has_connections: bool,
    pub list_content: AnyElement,
    pub on_action: TunnelsPageHandler,
}

pub fn render_tunnels_page(props: TunnelsPageProps) -> AnyElement {
    let palette = props.palette;
    let active_tab = props.active_tab;
    let config_label = match active_tab {
        NetworkTab::Tunnels => t!("network.tunnelConfig").to_string(),
        NetworkTab::Proxies => t!("network.proxyConfig").to_string(),
    };
    let on_select = props.on_action.clone();
    let on_group = props.on_action.clone();
    let on_tunnel = props.on_action.clone();
    let on_proxy = props.on_action;

    div()
        .flex()
        .flex_col()
        .size_full()
        .overflow_hidden()
        .bg(props.surface_bg)
        .child(
            div().flex_1().min_h_0().overflow_hidden().child(
                div()
                    .id("network-list-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .p_3()
                    .flex()
                    .flex_col()
                    .child(
                        NyaTabs::new("network-tabs")
                            .items([
                                NyaTabItem::new(t!("network.tunnels").to_string()),
                                NyaTabItem::new(t!("network.proxy").to_string()),
                            ])
                            .selected_index(if active_tab == NetworkTab::Tunnels {
                                0
                            } else {
                                1
                            })
                            .on_select(move |index, window, cx| {
                                let tab = match *index {
                                    0 => NetworkTab::Tunnels,
                                    _ => NetworkTab::Proxies,
                                };
                                on_select(TunnelsPageAction::SelectTab(tab), window, cx);
                            }),
                    )
                    .child(
                        div()
                            .mt_3()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .font_weight(FontWeight(600.))
                                    .text_color(rgb(palette.text))
                                    .child(config_label),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(icon_network_action(
                                        palette,
                                        "network-group-new",
                                        "icons/fe/new-folder.svg",
                                        move |_, window, cx| {
                                            on_group(
                                                TunnelsPageAction::NewGroup(active_tab),
                                                window,
                                                cx,
                                            )
                                        },
                                    ))
                                    .when(active_tab == NetworkTab::Tunnels, |this| {
                                        this.child(network_create_button(
                                            palette,
                                            "network-tunnel-new",
                                            t!("network.newTunnel").to_string(),
                                            props.has_connections,
                                            move |_, window, cx| {
                                                on_tunnel(TunnelsPageAction::NewTunnel, window, cx)
                                            },
                                        ))
                                    })
                                    .when(active_tab == NetworkTab::Proxies, |this| {
                                        this.child(network_create_button(
                                            palette,
                                            "network-proxy-new",
                                            t!("network.newProxy").to_string(),
                                            true,
                                            move |_, window, cx| {
                                                on_proxy(TunnelsPageAction::NewProxy, window, cx)
                                            },
                                        ))
                                    }),
                            ),
                    )
                    .child(div().mt_2().child(props.list_content)),
            ),
        )
        .into_any_element()
}

pub fn network_empty_state(
    palette: ThemePalette,
    icon_path: &'static str,
    title: String,
    description: String,
) -> AnyElement {
    div()
        .min_h(px(132.))
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .px_4()
        .py_5()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .text_center()
        .child(
            svg()
                .size(px(24.))
                .path(icon_path)
                .text_color(rgb(palette.text_dimmed)),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text))
                .child(title),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(description),
        )
        .into_any_element()
}

fn icon_network_action(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id.into()))
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(rgb(palette.text_muted))
        .cursor_pointer()
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(rgb(palette.text))
        })
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path(icon_path)
                .text_color(rgb(palette.text_muted)),
        )
        .on_click(on_click)
}

fn network_create_button(
    palette: ThemePalette,
    id: impl Into<String>,
    label: String,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id.into()))
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .rounded_md()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.link))
        .when(enabled, |this| {
            this.cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)).text_color(rgb(palette.text)))
                .on_click(on_click)
        })
        .when(!enabled, |this| this.opacity(0.4))
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path("icons/conn/add.svg")
                .text_color(rgb(palette.link)),
        )
        .child(label)
}
