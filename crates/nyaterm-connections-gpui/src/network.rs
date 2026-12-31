//! Network route editor presentation.
use crate::forms::{EditorCalloutTone, editor_callout, select_field};
use crate::models::ConnectionKindTab;
use gpui::{AnyElement, App, Div, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_core::models::network::routes::RouteHop;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelect, NyaTabItem, NyaTabs, ThemePalette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteMode {
    Direct,
    Proxy,
    Jump,
}

pub struct NetworkPage {
    pub palette: ThemePalette,
    pub kind: ConnectionKindTab,
    pub mode: RouteMode,
    pub target: String,
    pub hops: Vec<RouteHop>,
    pub et_hops: Option<Vec<RouteHop>>,
    pub catalog: Option<NyaSelect>,
    pub et_proxy: Option<NyaSelect>,
    pub spice_field: Option<AnyElement>,
    pub spice_http: bool,
    pub incomplete: bool,
    pub ignored_proxy: bool,
    pub blocked: Option<SharedString>,
    pub width: f32,
    pub height: f32,
}

impl NetworkPage {
    pub fn render(self, switch: impl Fn(&RouteMode, &mut Window, &mut App) + 'static) -> Div {
        let palette = self.palette;
        let modes = [RouteMode::Direct, RouteMode::Proxy, RouteMode::Jump];
        let blocked = self.blocked.is_some();
        let tabs = NyaTabs::new("connection-route-mode")
            .items([
                NyaTabItem::new(t!("network.routeDirect")).icon("icons/conn/connect.svg"),
                NyaTabItem::new(t!("network.proxy"))
                    .icon("icons/network.svg")
                    .disabled(blocked),
                NyaTabItem::new(t!("network.routeJump"))
                    .icon("icons/conn/server.svg")
                    .disabled(blocked),
            ])
            .selected_index(
                modes
                    .iter()
                    .position(|mode| *mode == self.mode)
                    .unwrap_or_default(),
            )
            .fit_width(px(self.width))
            .on_select(move |index, window, cx| switch(&modes[*index], window, cx));
        let ssh_only = matches!(self.kind, ConnectionKindTab::Mosh | ConnectionKindTab::Et);
        let path_label = if ssh_only {
            "SSH".to_string()
        } else {
            t!("network.routePath").to_string()
        };
        let extra = if self.et_proxy.is_some() || self.spice_field.is_some() {
            95.
        } else if ssh_only || self.ignored_proxy || self.kind == ConnectionKindTab::Telnet {
            45.
        } else {
            0.
        };
        let list_height = (self.height - 338. - extra).clamp(200., 540.);
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .debug_selector(|| "connection-route-page".into())
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .debug_selector(|| "connection-route-tabs".into())
                    .child(tabs),
            );
        if let Some(reason) = self.blocked {
            return body.child(editor_callout(palette, EditorCalloutTone::Info, reason));
        }
        let pending = self.incomplete.then(|| match self.mode {
            RouteMode::Jump => t!("dialog.selectProxyJump").to_string(),
            _ => t!("network.routeRequired").to_string(),
        });
        body = body.child(path(
            palette,
            path_label,
            self.hops,
            &self.target,
            pending.clone(),
            self.spice_http,
        ));
        if let Some(hops) = self.et_hops {
            body = body.child(path(
                palette,
                "ET".into(),
                hops,
                &self.target,
                pending.filter(|_| self.mode == RouteMode::Proxy),
                false,
            ));
        }
        if self.kind == ConnectionKindTab::Mosh {
            body = body.child(path(
                palette,
                "UDP".into(),
                Vec::new(),
                &self.target,
                None,
                false,
            ));
        }
        if let Some(select) = self.et_proxy {
            body = body.child(select_field(
                palette,
                "connection-et-outbound",
                t!("network.routeEtProxy"),
                None,
                select,
            ));
        }
        if self.ignored_proxy {
            body = body.child(editor_callout(
                palette,
                EditorCalloutTone::Warning,
                t!("network.routeIgnored"),
            ));
        }
        if let Some(catalog) = self.catalog {
            body = body.child(
                div()
                    .w_full()
                    .h(px(list_height))
                    .flex_none()
                    .debug_selector(|| "connection-route-catalog".into())
                    .child(catalog),
            );
        }
        let hint = match self.kind {
            ConnectionKindTab::Telnet if self.mode == RouteMode::Jump => {
                Some(t!("dialog.telnetNetworkPlaintextDescription"))
            }
            ConnectionKindTab::Mosh => Some(t!("mosh.routing")),
            ConnectionKindTab::Et => Some(t!("et.routing")),
            _ => None,
        };
        body.when_some(hint, |el, text| {
            el.child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text_muted))
                    .child(text),
            )
        })
        .when_some(self.spice_field, |el, field| {
            el.child(field).child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("spice.proxyHint")),
            )
        })
    }
}

fn path(
    palette: ThemePalette,
    label: String,
    hops: Vec<RouteHop>,
    target: &str,
    pending: Option<String>,
    spice_http: bool,
) -> Div {
    let mut row = div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .text_sm()
        .text_color(rgb(palette.text_muted))
        .child(label)
        .child(
            div()
                .text_color(rgb(palette.text))
                .child(t!("assets.localMachine")),
        );
    if let Some(text) = pending {
        return row.child("→").child(text);
    }
    for hop in hops {
        let (name, color) = match hop {
            RouteHop::Jump(name) | RouteHop::Proxy(name) => (name, palette.primary),
            RouteHop::Cycle => (
                t!("savedConnections.jumpHostCycle").to_string(),
                palette.warning,
            ),
            RouteHop::MissingJump => (
                t!("savedConnections.jumpHostMissing").to_string(),
                palette.warning,
            ),
            RouteHop::MissingProxy => (t!("network.routeMissing").to_string(), palette.warning),
        };
        row = row.child("→").child(
            div()
                .max_w_full()
                .truncate()
                .text_color(rgb(color))
                .child(name),
        );
    }
    if spice_http {
        row = row.child("→").child("HTTP CONNECT");
    }
    row.child("→").child(
        div()
            .max_w_full()
            .truncate()
            .text_color(rgb(palette.text))
            .child(target.to_string()),
    )
}
