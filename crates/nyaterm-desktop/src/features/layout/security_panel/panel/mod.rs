use nyaterm_i18n::t;

use gpui::{Context, IntoElement, KeyDownEvent, MouseButton, div, prelude::*, px};
use nyaterm_ui::{NyaScrollable, NyaTabItem, NyaTabs};

use crate::features::NyaTermApp;
use crate::models::{NavItem, PanelSide, SecurityAuthTab};

mod credentials;
mod drag;
mod keys;
mod known_hosts;
mod otp;
mod passwords;
mod search;

const SECURITY_LIST_HORIZONTAL_PADDING: f32 = 24.;
const SECURITY_LIST_COMPACT_BREAKPOINT: f32 = 224.;
const SECURITY_AUTH_TABS: [SecurityAuthTab; 5] = [
    SecurityAuthTab::Keys,
    SecurityAuthTab::Passwords,
    SecurityAuthTab::Otp,
    SecurityAuthTab::Credentials,
    SecurityAuthTab::KnownHosts,
];

impl NyaTermApp {
    pub(in crate::features) fn security_auth_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_tab = self.security.auth_tab();
        let palette = self.theme_palette();

        let body = match active_tab {
            SecurityAuthTab::Keys => self.security_keys_body(palette, cx),
            SecurityAuthTab::Passwords => self.security_passwords_body(palette, cx),
            SecurityAuthTab::Credentials => self.security_credentials_body(palette, cx),
            SecurityAuthTab::Otp => self.security_otp_body(palette, cx),
            SecurityAuthTab::KnownHosts => self.security_known_hosts_body(palette, cx),
        }
        .overflow_y_scrollbar();

        let panel_width = self.security_panel_width();
        let tabs_width = (panel_width - SECURITY_LIST_HORIZONTAL_PADDING).max(1.);
        let tabs = NyaTabs::new("security-auth-tabs")
            .fit_width(px(tabs_width))
            .items(SECURITY_AUTH_TABS.map(|tab| {
                let label = t!(tab.i18n_key());
                NyaTabItem::new(label.clone())
                    .accessible_label(label)
                    .icon(tab.icon_path())
            }))
            .selected_index(
                SECURITY_AUTH_TABS
                    .iter()
                    .position(|tab| *tab == active_tab)
                    .unwrap_or(0),
            )
            .on_select(cx.listener(|this, index, window, cx| {
                if let Some(tab) = SECURITY_AUTH_TABS.get(*index) {
                    this.set_security_auth_tab(*tab, window, cx);
                }
            }));

        div()
            .track_focus(&self.security.panel_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.security.panel_focus.contains_focused(window, cx) {
                        window.focus(&this.security.panel_focus, cx);
                    }
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.try_focus_security_search(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(self.shell_transparent_color(palette.surface))
            .child(div().px_3().pt_3().pb_0().flex().flex_col().child(tabs))
            .child(self.security_toolbar(cx))
            .child(body)
            .when(
                matches!(
                    active_tab,
                    SecurityAuthTab::Keys
                        | SecurityAuthTab::Passwords
                        | SecurityAuthTab::Credentials
                ),
                |this| this.child(self.security_secret_footer(cx)),
            )
    }

    fn security_list_compact(&self) -> bool {
        security_list_compact_for_panel_width(self.security_panel_width())
    }

    fn security_panel_width(&self) -> f32 {
        let side = self
            .panel_side_for_item(NavItem::SecurityAuth)
            .unwrap_or(PanelSide::Left);
        let viewport_width = self.shell.viewport_size().0;
        match side {
            PanelSide::Left => {
                let width = self.shell.left_panel_width().clamp(160., 720.);
                if !cfg!(target_os = "macos") && viewport_width < 1024. {
                    width.min((viewport_width - 80.).max(120.))
                } else {
                    width
                }
            }
            PanelSide::Right => {
                let width = self.shell.right_panel_width().clamp(200., 720.);
                if !cfg!(target_os = "macos") && viewport_width < 768. {
                    width.min((viewport_width - 80.).max(120.))
                } else {
                    width
                }
            }
        }
    }
}

fn security_list_compact_for_panel_width(panel_width: f32) -> bool {
    (panel_width - SECURITY_LIST_HORIZONTAL_PADDING).max(0.) < SECURITY_LIST_COMPACT_BREAKPOINT
}

fn security_auth_body_base(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .pt_2()
        .pb_3()
}

#[cfg(test)]
mod tests {
    use super::security_list_compact_for_panel_width;

    #[test]
    fn security_list_layout_wraps_actions_only_below_available_width_breakpoint() {
        assert!(security_list_compact_for_panel_width(160.));
        assert!(security_list_compact_for_panel_width(240.));
        assert!(!security_list_compact_for_panel_width(320.));
    }
}
