use crate::features::file_manager::pane::{PaneEndpoint, PaneId};
use crate::features::file_manager::workspace::FileManagerWorkspace;
use crate::theme::ThemePalette;
use gpui::{AnyElement, Context, IntoElement, rgb};
use nyaterm_file_browser_gpui::transfer_view::manager::{
    Navigation, NavigationAction, icon_button,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem, NyaSearchInput};

impl FileManagerWorkspace {
    pub(super) fn navigation_view(
        &self,
        palette: ThemePalette,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.pane(pane);
        let endpoint = state.endpoint.clone();
        let source = self.read_app(cx, |app| app.endpoint_label(&endpoint));
        let mut choices = self.read_app(cx, |app| app.file_manager_source_choices());
        if !choices.iter().any(|(choice, _)| choice == &endpoint) {
            choices.push((endpoint.clone(), source.clone()));
        }
        let items = choices
            .into_iter()
            .map(|(choice, label)| {
                NyaMenuItem::action(label)
                    .checked(choice == endpoint)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let id = this.id.clone();
                        let endpoint = choice.clone();
                        this.focus_pane(pane, window, cx);
                        this.dispatch_app(window, cx, move |app, _, cx| {
                            app.switch_file_manager_source(id, pane, endpoint, cx)
                        });
                    }))
            })
            .collect::<Vec<_>>();
        let source_menu = NyaDropdownMenu::new(format!("fm-source-{}-{}", self.id, pane.as_str()))
            .select_trigger()
            .tooltip(source.clone())
            .label(source)
            .items(items);
        let mut privilege = None;
        if let Some(session) = endpoint.session_id().map(str::to_owned) {
            let (available, status) = self.read_app(cx, |app| {
                (
                    app.file_sudo_available(&session),
                    app.file_sudo_status(&session),
                )
            });
            if available || status.is_sudo() {
                privilege = Some(
                    icon_button(
                        palette,
                        format!("fm-sudo-{}", pane.as_str()),
                        "icons/shield.svg",
                        crate::features::transfers::privilege_runtime::sudo_label(status),
                        cx.listener(move |this, _, window, cx| {
                            let session = session.clone();
                            this.dispatch_app(window, cx, move |app, window, cx| {
                                app.toggle_file_sudo(session, window, cx)
                            });
                        }),
                    )
                    .text_color(rgb(if status.is_sudo() {
                        palette.warning
                    } else {
                        palette.text_muted
                    }))
                    .disabled(status.is_busy())
                    .into_any_element(),
                );
            }
        }
        let search = (state.search_expanded || !state.search.is_empty()).then(|| {
            let close = icon_button(
                palette,
                format!("fm-search-close-{}", pane.as_str()),
                "icons/window/close.svg",
                t!("common.close"),
                cx.listener(move |this, _, window, cx| {
                    this.clear_or_close_search(pane, window, cx)
                }),
            );
            (nyaterm_ui::file_navigation::search_overlay(
                palette,
                NyaSearchInput::new(
                    format!("fm-search-input-{}", pane.as_str()),
                    &self.inputs(pane).search,
                )
                .compact()
                .bare()
                .trailing(close)
                .on_key_down(cx.listener(
                    move |this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            this.clear_or_close_search(pane, window, cx);
                        }
                    },
                )),
            ))
            .into_any_element()
        });
        Navigation {
            pane: pane.as_str(),
            width: self.pane_width(pane),
            index: state.history_index,
            len: state.history.len(),
            source_menu: source_menu.into_any_element(),
            path: self
                .path_navigation_view(palette, pane, cx)
                .into_any_element(),
            search,
            privilege,
            disconnected: state.disconnected
                || matches!(endpoint, PaneEndpoint::OfflineConnection(_)),
            waiting: state.waiting_for_backend
                && !state.loading
                && state.error.is_none()
                && state.entries.is_empty(),
            error: state.error.clone(),
        }
        .render(
            palette,
            cx.listener(move |this, action, window, cx| match *action {
                NavigationAction::History(delta) => {
                    this.focus_pane(pane, window, cx);
                    if let Some(path) = this.pane_mut(pane).history_path(delta) {
                        this.navigate_to(pane, path, window, cx);
                    }
                }
                NavigationAction::Up => this.navigate_parent(pane, window, cx),
                NavigationAction::Home => {
                    let id = this.id.clone();
                    this.focus_pane(pane, window, cx);
                    this.dispatch_app(window, cx, move |app, _, cx| {
                        app.navigate_file_manager_home(id, pane, cx)
                    });
                }
                NavigationAction::Refresh => {
                    let id = this.id.clone();
                    this.focus_pane(pane, window, cx);
                    this.dispatch_app(window, cx, move |app, _, cx| {
                        app.refresh_file_manager_pane(id, pane, cx)
                    });
                }
                NavigationAction::CopyPath => {
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        gpui::ClipboardItem::new_string(this.pane(pane).path.display_path.clone()),
                    );
                }
                NavigationAction::Swap => {
                    this.focus_pane(pane, window, cx);
                    this.swap_panes();
                    for pane in [PaneId::Left, PaneId::Right] {
                        let search = this.pane(pane).search.clone();
                        this.inputs(pane)
                            .search
                            .update(cx, |input, cx| input.set_content_silent(&search, cx));
                    }
                    let id = this.id.clone();
                    this.dispatch_app(window, cx, move |app, _, cx| {
                        app.refresh_file_manager_pane(id.clone(), PaneId::Left, cx);
                        app.refresh_file_manager_pane(id, PaneId::Right, cx);
                        app.persist_file_manager_settings(cx);
                    });
                    this.focus_pane(this.active, window, cx);
                }
                NavigationAction::Search => this.focus_search(pane, None, window, cx),
                NavigationAction::Reconnect => {
                    let endpoint = this.pane(pane).endpoint.clone();
                    this.dispatch_app(window, cx, move |app, window, cx| {
                        app.reconnect_file_manager_source(endpoint, window, cx)
                    });
                }
            }),
        )
    }
}
