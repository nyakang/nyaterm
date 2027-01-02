use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use std::borrow::Cow;

use super::{
    TAB_ACTIONS_MENU_WIDTH, TabActionMenuGroup, TabActionPolicy, clamp_tab_actions_position,
};
use crate::features::NyaTermApp;
use crate::features::view_widgets::{tab_menu_icon, tab_menu_separator};
use crate::models::{StartupCommandAction, TabActionsSubmenu, WorkspaceSplitDirection};
use crate::theme::ThemePalette;
use gpui::{
    AnyElement, App, ClickEvent, Context, IntoElement, KeyDownEvent, MouseButton, SharedString,
    Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_core::WorkspaceId;
use nyaterm_ui::presentation::FittedMenuRows;
use nyaterm_ui::{NyaPopover, NyaPopoverAlign, NyaPopoverPlacement, NyaScrollable, NyaSubmenuAim};

use super::super::TAB_PRESET_COLORS;
use crate::features::layout::title_bar::session_toolbar::SessionToolbarAction;

pub(super) struct CompactTabActionsMenuState {
    pub session_id: String,
    pub tab_root_id: String,
    pub active_color: Option<u32>,
    pub locked: bool,
    pub policy: TabActionPolicy,
    pub rdp_fullscreen_active: bool,
    pub visible_for_ai: String,
    pub buffer_for_ai: String,
}

struct TabActionsSubmenuItem {
    id: &'static str,
    icon_path: &'static str,
    label: Cow<'static, str>,
    enabled: bool,
    active: bool,
}

struct TabActionsSubmenuHandlers<OnHover, OnClick> {
    on_hover: OnHover,
    on_click: OnClick,
}

struct SessionMenuRows<'a> {
    fitted: FittedMenuRows<'a>,
    close_on_hover: Option<(NyaSubmenuAim, gpui::WeakEntity<NyaTermApp>)>,
}

impl SessionMenuRows<'_> {
    fn item(
        &mut self,
        id: &'static str,
        label: Cow<'static, str>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.enabled_item(id, label, true, on_click)
    }

    fn enabled_item(
        &mut self,
        id: &'static str,
        label: Cow<'static, str>,
        enabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.enabled_item_with_icon(id, label, tab_menu_icon(id), enabled, on_click)
    }

    fn enabled_item_with_icon(
        &mut self,
        id: &'static str,
        label: Cow<'static, str>,
        icon_path: Option<&'static str>,
        enabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.fitted
            .item(id, label, icon_path, enabled, on_click)
            .when_some(self.close_on_hover.as_ref(), |row, (aim, app)| {
                let app = app.clone();
                row.on_hover(aim.on_hover(id, move |hovered, _, cx| {
                    if *hovered {
                        _ = app.update(cx, |this, cx| {
                            if this.session.dialog_clear_tab_actions_submenu() {
                                cx.notify();
                            }
                        });
                    }
                }))
            })
            .into_any_element()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveWindowMenuDestination {
    NewWindow,
    Workspace {
        workspace_id: WorkspaceId,
        ordinal: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MoveWindowMenuItemSpec {
    id: String,
    icon_path: &'static str,
    separator_before: bool,
    destination: MoveWindowMenuDestination,
}

fn move_window_menu_items(
    targets: impl IntoIterator<Item = (WorkspaceId, usize)>,
) -> Vec<MoveWindowMenuItemSpec> {
    let mut items = vec![MoveWindowMenuItemSpec {
        id: "tab-ctx-move-new-window".to_string(),
        icon_path: "icons/menu/external.svg",
        separator_before: false,
        destination: MoveWindowMenuDestination::NewWindow,
    }];
    items.extend(
        targets
            .into_iter()
            .map(|(workspace_id, ordinal)| MoveWindowMenuItemSpec {
                id: format!("tab-ctx-move-window-{workspace_id:?}"),
                icon_path: "icons/workspace.svg",
                separator_before: false,
                destination: MoveWindowMenuDestination::Workspace {
                    workspace_id,
                    ordinal,
                },
            }),
    );
    if items.len() > 1 {
        items[1].separator_before = true;
    }
    items
}

impl NyaTermApp {
    pub(super) fn compact_tab_actions_menu(
        &mut self,
        palette: ThemePalette,
        state: CompactTabActionsMenuState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let CompactTabActionsMenuState {
            session_id,
            tab_root_id,
            active_color,
            locked,
            policy,
            rdp_fullscreen_active,
            visible_for_ai,
            buffer_for_ai,
        } = state;
        let support = policy.support;
        let availability = policy.availability;
        let menu_groups = policy.menu_groups();
        let show_session_group = menu_groups.contains(&TabActionMenuGroup::Session);
        let show_split_group = menu_groups.contains(&TabActionMenuGroup::Split);
        let (viewport_w, viewport_h) = self.shell.viewport_size();
        let targets = self
            .desktop_controller
            .as_ref()
            .and_then(gpui::WeakEntity::upgrade)
            .map(|controller| controller.read(cx).workspace_targets(self.workspace_id))
            .unwrap_or_default();
        let move_window_items = move_window_menu_items(
            targets
                .iter()
                .map(|target| (target.workspace_id, target.ordinal)),
        );
        let max_height = px((viewport_h - 16.).max(0.));
        let font = self.gpui_ui_font().font();
        let active_submenu = self.session.dialog_tab_actions_submenu();
        let aim = active_submenu
            .map(|submenu| {
                NyaSubmenuAim::new(
                    SharedString::from(format!("tab-aim-{tab_root_id}-{submenu:?}")),
                    window,
                    cx,
                )
            })
            .unwrap_or_default();
        let menu_rows = |min_width| SessionMenuRows {
            close_on_hover: None,
            fitted: FittedMenuRows::new(
                window,
                font.clone(),
                palette,
                px(min_width),
                px(viewport_w - 16.),
            ),
        };
        let mut rows = menu_rows(TAB_ACTIONS_MENU_WIDTH);
        rows.close_on_hover = active_submenu.map(|_| (aim.clone(), cx.weak_entity()));

        let mut color_row = div().flex_none().p_2().grid().grid_cols(6).gap_1();
        for (name, color) in TAB_PRESET_COLORS {
            let selected = active_color == Some(color);
            let color_session_id = tab_root_id.clone();
            let color_group = SharedString::from(format!("tab-ctx-color-group-{name}"));
            color_row = color_row.child(
                div()
                    .id(SharedString::from(format!("tab-ctx-color-{name}")))
                    .group(color_group.clone())
                    .relative()
                    .size(px(20.))
                    .rounded_full()
                    .cursor_pointer()
                    .when(selected, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top(px(-4.))
                                .left(px(-4.))
                                .size(px(28.))
                                .rounded_full()
                                .border_2()
                                .border_color(rgb(color)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(-2.))
                                .left(px(-2.))
                                .size(px(24.))
                                .rounded_full()
                                .border_2()
                                .border_color(rgb(palette.surface)),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size(px(20.))
                            .rounded_full()
                            .bg(rgb(color))
                            .when(!selected, |this| {
                                this.group_hover(color_group, |style| {
                                    style.top(px(-2.)).left(px(-2.)).size(px(24.))
                                })
                            }),
                    )
                    .tooltip({
                        let label = name.to_string();
                        move |window, cx| {
                            nyaterm_ui::NyaTooltip::new(label.clone()).build(window, cx)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.select_session(color_session_id.clone(), cx);
                        this.close_tab_actions(cx);
                        this.set_active_session_tab_color(Some(color), cx);
                    })),
            );
        }
        let rename_session_id = tab_root_id.clone();
        let copy_name_session_id = tab_root_id.clone();
        let copy_host_session_id = session_id.clone();
        let duplicate_session_id = session_id.clone();
        let multiplex_session_id = session_id.clone();
        let startup_session_id = session_id.clone();
        let multiplex_startup_session_id = session_id.clone();
        let split_horizontal_session_id = session_id.clone();
        let split_vertical_session_id = session_id.clone();
        let reconnect_session_id = session_id.clone();
        let disconnect_session_id = session_id.clone();
        let rdp_fullscreen_session_id = session_id.clone();
        let rdp_refit_session_id = session_id.clone();
        let info_session_id = session_id.clone();
        let inactive_anchor = tab_root_id.clone();
        let right_anchor = tab_root_id.clone();
        let lock_session_id = tab_root_id.clone();
        let explain_session_id = session_id.clone();
        let analyze_session_id = session_id.clone();
        let submenu_panel = active_submenu
            .filter(|submenu| policy.supports_submenu(*submenu))
            .map(|submenu| {
            let mut submenu_rows = menu_rows(if submenu == TabActionsSubmenu::Color { 160. } else { 240. });
            let mut panel = div()
                .max_h((max_height - FittedMenuRows::BORDER * 2.).max(px(0.)))
                .overflow_y_scrollbar()
                .p(FittedMenuRows::PADDING)
                .flex()
                .flex_col();

            match submenu {
                TabActionsSubmenu::Color => {
                    panel = panel.child(color_row);
                    if active_color.is_some() {
                        let reset_color_session_id = tab_root_id.clone();
                        panel = panel.child(tab_menu_separator(palette)).child(submenu_rows.item(
                            "tab-ctx-color-reset",
                            t!("tabCtx.resetColor"),
                            cx.listener(move |this, _, _, cx| {
                                this.select_session(reset_color_session_id.clone(), cx);
                                this.close_tab_actions(cx);
                                this.set_active_session_tab_color(None, cx);
                            }),
                        ));
                    }
                }
                TabActionsSubmenu::MoveWindow => {
                    for item in &move_window_items {
                        if item.separator_before {
                            panel = panel.child(tab_menu_separator(palette));
                        }
                        let moved_tab_id = tab_root_id.clone();
                        let label = match item.destination {
                            MoveWindowMenuDestination::NewWindow => {
                                t!("tabCtx.moveToNewWindow").to_string()
                            }
                            MoveWindowMenuDestination::Workspace { ordinal, .. } => {
                                t!("tabCtx.windowNumber", number = ordinal).to_string()
                            }
                        };
                        let destination = item.destination;
                        panel = panel.child(submenu_rows.fitted.item(
                            item.id.clone(),
                            label,
                            Some(item.icon_path),
                            true,
                            cx.listener(move |this, _, _, cx| {
                                this.close_tab_actions(cx);
                                match destination {
                                    MoveWindowMenuDestination::NewWindow => {
                                        this.move_tab_tree_to_new_window(moved_tab_id.clone(), cx);
                                    }
                                    MoveWindowMenuDestination::Workspace { workspace_id, .. } => {
                                        this.move_tab_tree_to_workspace(
                                            this.workspace_id,
                                            moved_tab_id.clone(),
                                            this.workspace_revision(),
                                            workspace_id,
                                            nyaterm_core::MoveTabPlacement::Append,
                                            cx,
                                        );
                                    }
                                }
                            }),
                        ));
                    }
                }
                TabActionsSubmenu::SshAdvanced => {
                    panel = panel
                        .child(submenu_rows.enabled_item(
                            "tab-ctx-multiplex",
                            t!("tabCtx.multiplexSsh"),
                            availability.multiplex,
                            cx.listener(move |this, _, window, cx| {
                                this.select_session(multiplex_session_id.clone(), cx);
                                this.close_tab_actions(cx);
                                if this.session.session_is_busy(&multiplex_session_id)
                                    || this.session.is_disconnected(&multiplex_session_id)
                                {
                                    this.shell.set_status("SSH multiplex is unavailable for this session".to_string());
                                    cx.notify();
                                    return;
                                }
                                this.multiplex_active_ssh_session(window, cx);
                            }),
                        ))
                        .child(submenu_rows.enabled_item(
                            "tab-ctx-multiplex-run",
                            t!("tabCtx.multiplexSshWithCommand"),
                            availability.multiplex,
                            cx.listener(move |this, _, window, cx| {
                                this.select_session(multiplex_startup_session_id.clone(), cx);
                                this.close_tab_actions(cx);
                                if this
                                    .session
                                    .session_is_busy(&multiplex_startup_session_id)
                                    || this.session.is_disconnected(&multiplex_startup_session_id)
                                {
                                    this.shell.set_status("SSH multiplex is unavailable for this session".to_string());
                                    cx.notify();
                                    return;
                                }
                                this.open_startup_command_dialog_for(
                                    StartupCommandAction::Multiplex,
                                    window,
                                    cx,
                                );
                            }),
                        ));
                }
                TabActionsSubmenu::Ai => {
                    panel = panel
                        .child(submenu_rows.enabled_item(
                            "tab-ctx-ai-explain",
                            t!("ai.explainRecent"),
                            availability.use_ai,
                            cx.listener(move |this, _, window, cx| {
                                this.select_session(explain_session_id.clone(), cx);
                                this.close_tab_actions(cx);
                                if this.session.session_is_busy(&explain_session_id)
                                    || this.session.is_disconnected(&explain_session_id)
                                {
                                    this.ai
                                        .set_panel_status("terminal session unavailable for AI");
                                    cx.notify();
                                    return;
                                }
                                if visible_for_ai.trim().is_empty() {
                                    this.ai
                                        .set_panel_status("terminal visible screen is empty");
                                } else {
                                    this.set_ai_prompt_draft(format!(
                                        "Explain this terminal output:\n\n{}",
                                        visible_for_ai
                                    ), cx);
                                    this.ai
                                        .set_panel_status("terminal output loaded into AI prompt");
                                    window.focus(this.ai.chat_focus(), cx);
                                }
                                cx.notify();
                            }),
                        ))
                        .child(submenu_rows.enabled_item(
                            "tab-ctx-ai-analyze",
                            t!("ai.analyzeError"),
                            availability.use_ai,
                            cx.listener(move |this, _, window, cx| {
                                this.select_session(analyze_session_id.clone(), cx);
                                this.close_tab_actions(cx);
                                if this.session.session_is_busy(&analyze_session_id)
                                    || this.session.is_disconnected(&analyze_session_id)
                                {
                                    this.ai
                                        .set_panel_status("terminal session unavailable for AI");
                                    cx.notify();
                                    return;
                                }
                                if buffer_for_ai.trim().is_empty() {
                                    this.ai.set_panel_status("terminal buffer is empty");
                                } else {
                                    this.set_ai_prompt_draft(format!(
                                        "Analyze this terminal buffer for errors, risks, and next actions:\n\n{}",
                                        buffer_for_ai
                                    ), cx);
                                    this.ai
                                        .set_panel_status("terminal buffer loaded into AI prompt");
                                    window.focus(this.ai.chat_focus(), cx);
                                }
                                cx.notify();
                            }),
                        ));
                }
            }
            div()
                .id(SharedString::from("tab-actions-submenu"))
                .debug_selector(|| "tab-actions-submenu".into())
                .w(submenu_rows.fitted.width())
                .rounded(radius::CONTROL)
                .border(FittedMenuRows::BORDER)
                .border_color(rgb(palette.border))
                .bg(self.shell_surface_color(palette.surface))
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_move(|_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(panel)
                .child(aim.panel())
                .into_any_element()
        });
        let (color_submenu, move_window_submenu, ssh_submenu, ai_submenu) =
            match (active_submenu, submenu_panel) {
                (Some(TabActionsSubmenu::Color), panel) => (panel, None, None, None),
                (Some(TabActionsSubmenu::MoveWindow), panel) => (None, panel, None, None),
                (Some(TabActionsSubmenu::SshAdvanced), panel) => (None, None, panel, None),
                (Some(TabActionsSubmenu::Ai), panel) => (None, None, None, panel),
                (None, _) => (None, None, None, None),
            };

        div()
            .id(SharedString::from("tab-actions-overlay"))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .bg(rgba(0x00000000))
            .track_focus(self.session.dialog_tab_actions_focus())
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_tab_actions(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_tab_actions(cx);
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_tab_actions(cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    this.close_tab_actions(cx);
                }
            }))
            .child(
                div()
                    .id(SharedString::from("tab-actions-menu"))
                    .absolute()
                    .p(FittedMenuRows::PADDING)
                    .rounded(radius::CONTROL)
                    .border(FittedMenuRows::BORDER)
                    .border_color(rgb(palette.border))
                    .bg(self.shell_surface_color(palette.surface))
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .max_h((max_height - FittedMenuRows::frame_height(window)).max(px(0.)))
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .child(tab_actions_submenu_host(
                                "tab-actions-color-submenu",
                                tab_actions_submenu_item(
                                    &aim,
                                    &mut rows.fitted,
                                    TabActionsSubmenuItem {
                                        id: "tab-ctx-set-color",
                                        icon_path: "icons/menu/palette.svg",
                                        label: t!("tabCtx.setColor"),
                                        enabled: true,
                                        active: active_submenu == Some(TabActionsSubmenu::Color),
                                    },
                                    TabActionsSubmenuHandlers {
                                        on_hover: cx.listener(|this, hovered: &bool, _, cx| {
                                            if *hovered {
                                                this.open_tab_actions_submenu(
                                                    TabActionsSubmenu::Color,
                                                    cx,
                                                );
                                            }
                                        }),
                                        on_click: cx.listener(|this, _, _, cx| {
                                            this.open_tab_actions_submenu(
                                                TabActionsSubmenu::Color,
                                                cx,
                                            );
                                        }),
                                    },
                                ),
                                color_submenu,
                            ))
                            .child(rows.item(
                                "tab-ctx-rename",
                                t!("tabCtx.rename"),
                                cx.listener(move |this, _, window, cx| {
                                    this.close_tab_actions(cx);
                                    this.open_rename_session(rename_session_id.clone(), window, cx);
                                }),
                            ))
                            .child(rows.item(
                                if locked {
                                    "tab-ctx-unlock"
                                } else {
                                    "tab-ctx-lock"
                                },
                                if locked {
                                    t!("tabCtx.unlockTab")
                                } else {
                                    t!("tabCtx.lockTab")
                                },
                                cx.listener(move |this, _, _, cx| {
                                    this.close_tab_actions(cx);
                                    this.toggle_tab_tree_locked(&lock_session_id, cx);
                                }),
                            ))
                            .child(rows.item(
                                "tab-ctx-copy-name",
                                t!("tabCtx.copyName"),
                                cx.listener(move |this, _, _, cx| {
                                    this.close_tab_actions(cx);
                                    this.copy_session_name(&copy_name_session_id, cx);
                                }),
                            ))
                            .child(rows.fitted.separator())
                            .when(support.session_spawn, |this| {
                                this.child(rows.enabled_item(
                                    "tab-ctx-duplicate",
                                    t!("tabCtx.duplicate"),
                                    availability.spawn_session,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(duplicate_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        if !this.tab_action_can_spawn_session(&duplicate_session_id)
                                        {
                                            this.shell.set_status(
                                                "active session cannot be duplicated".to_string(),
                                            );
                                            cx.notify();
                                            return;
                                        }
                                        this.duplicate_active_session(window, cx);
                                    }),
                                ))
                            })
                            .when(support.session_spawn, |this| {
                                this.child(rows.enabled_item(
                                    "tab-ctx-duplicate-run",
                                    t!("tabCtx.duplicateWithCommand"),
                                    availability.spawn_session,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(startup_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        if !this.tab_action_can_spawn_session(&startup_session_id) {
                                            this.shell.set_status(
                                                "active session cannot be duplicated".to_string(),
                                            );
                                            cx.notify();
                                            return;
                                        }
                                        this.open_startup_command_dialog(window, cx);
                                    }),
                                ))
                            })
                            .when(support.ssh_multiplex, |this| {
                                this.child(tab_actions_submenu_host(
                                    "tab-actions-ssh-submenu",
                                    tab_actions_submenu_item(
                                        &aim,
                                        &mut rows.fitted,
                                        TabActionsSubmenuItem {
                                            id: "tab-ctx-ssh-advanced",
                                            icon_path: "icons/menu/call-split.svg",
                                            label: t!("tabCtx.sshAdvanced"),
                                            enabled: availability.multiplex,
                                            active: active_submenu
                                                == Some(TabActionsSubmenu::SshAdvanced),
                                        },
                                        TabActionsSubmenuHandlers {
                                            on_hover: cx.listener(
                                                move |this, hovered: &bool, _, cx| {
                                                    if *hovered && availability.multiplex {
                                                        this.open_tab_actions_submenu(
                                                            TabActionsSubmenu::SshAdvanced,
                                                            cx,
                                                        );
                                                    }
                                                },
                                            ),
                                            on_click: cx.listener(move |this, _, _, cx| {
                                                if availability.multiplex {
                                                    this.open_tab_actions_submenu(
                                                        TabActionsSubmenu::SshAdvanced,
                                                        cx,
                                                    );
                                                }
                                            }),
                                        },
                                    ),
                                    ssh_submenu,
                                ))
                            })
                            .when(support.reconnect, |this| {
                                this.child(rows.enabled_item(
                                    "tab-ctx-reconnect",
                                    t!("tabCtx.reconnect"),
                                    availability.reconnect,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(reconnect_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        if this.session.session_is_busy(&reconnect_session_id)
                                            || this
                                                .session
                                                .start_reconnect_is_pending(&reconnect_session_id)
                                        {
                                            cx.notify();
                                            return;
                                        }
                                        this.reconnect_session(
                                            reconnect_session_id.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .when(support.disconnect, |this| {
                                this.child(rows.enabled_item(
                                    "tab-ctx-disconnect",
                                    t!("tabCtx.disconnect"),
                                    availability.disconnect,
                                    cx.listener(move |this, _, _, cx| {
                                        this.close_tab_actions(cx);
                                        if this.session.session_is_busy(&disconnect_session_id)
                                            || this.session.is_disconnected(&disconnect_session_id)
                                        {
                                            cx.notify();
                                            return;
                                        }
                                        this.disconnect_session(disconnect_session_id.clone(), cx);
                                    }),
                                ))
                            })
                            .when(support.rdp_fullscreen, |this| {
                                let label = if rdp_fullscreen_active {
                                    t!("remoteDesktop.exitFullscreen")
                                } else {
                                    t!("remoteDesktop.fullscreen")
                                };
                                let icon = if rdp_fullscreen_active {
                                    "icons/session/exit-fullscreen.svg"
                                } else {
                                    "icons/session/fullscreen.svg"
                                };
                                this.child(rows.enabled_item_with_icon(
                                    "tab-ctx-rdp-fullscreen",
                                    label,
                                    Some(icon),
                                    availability.rdp_fullscreen,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(rdp_fullscreen_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        this.execute_session_toolbar_action(
                                            &rdp_fullscreen_session_id,
                                            SessionToolbarAction::Fullscreen,
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .when(support.rdp_refit, |this| {
                                this.child(rows.enabled_item_with_icon(
                                    "tab-ctx-rdp-refit",
                                    t!("remoteDesktop.refitWindow"),
                                    Some("icons/session/refit-window.svg"),
                                    availability.rdp_refit,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(rdp_refit_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        this.execute_session_toolbar_action(
                                            &rdp_refit_session_id,
                                            SessionToolbarAction::RefitWindow,
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .when(
                                self.mcp
                                    .capabilities
                                    .terminal_executions
                                    .recovery_required(&session_id),
                                |menu| {
                                    let recovery_id = session_id.clone();
                                    menu.child(rows.item(
                                        "tab-actions-confirm-shell-ready",
                                        t!("mcp.confirmShellReady"),
                                        cx.listener(move |this, _, _window, cx| {
                                            this.close_tab_actions(cx);
                                            if !this.security.screen_locked()
                                                && !this.session.is_disconnected(&recovery_id)
                                            {
                                                this.mcp
                                                    .capabilities
                                                    .terminal_executions
                                                    .confirm_recovered(&recovery_id);
                                                this.sync_session_event_bridge_session_policy(
                                                    &recovery_id,
                                                );
                                                this.arm_terminal_input_wake(cx);
                                                cx.notify();
                                            }
                                        }),
                                    ))
                                },
                            )
                            .when(self.current_posix_shell_is_confirmed(&session_id), |menu| {
                                let id = session_id.clone();
                                menu.child(rows.item(
                                    "tab-actions-revoke-posix-shell",
                                    t!("mcp.revokePosixShell"),
                                    cx.listener(move |this, _, _, cx| {
                                        this.close_tab_actions(cx);
                                        this.mcp
                                            .capabilities
                                            .terminal_executions
                                            .revoke_posix_shell_confirmation(&id);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(
                                self.can_confirm_current_posix_shell(&session_id)
                                    && !self.current_posix_shell_is_confirmed(&session_id),
                                |menu| {
                                    let id = session_id.clone();
                                    menu.child(rows.item(
                                        "tab-actions-confirm-posix-shell",
                                        t!("mcp.confirmPosixShell"),
                                        cx.listener(move |this, _, window, cx| {
                                            this.close_tab_actions(cx);
                                            if !this.can_confirm_current_posix_shell(&id) {
                                                return;
                                            }
                                            let id = id.clone();
                                            let selection_generation =
                                                this.session.selection_generation();
                                            this.open_confirm_dialog(
                                                (
                                                    t!("mcp.confirmPosixShell").to_string(),
                                                    t!("mcp.confirmPosixShellBody").to_string(),
                                                    t!("mcp.confirmPosixShell").to_string(),
                                                    false,
                                                    move |app, _, cx| {
                                                        if app.session.selection_generation()
                                                            == selection_generation
                                                            && app.confirm_current_posix_shell(&id)
                                                        {
                                                            cx.notify();
                                                        }
                                                        true
                                                    },
                                                ),
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                },
                            )
                            .when(support.ai, |this| {
                                this.child(tab_actions_submenu_host(
                                    "tab-actions-ai-submenu",
                                    tab_actions_submenu_item(
                                        &aim,
                                        &mut rows.fitted,
                                        TabActionsSubmenuItem {
                                            id: "tab-ctx-ai",
                                            icon_path: "icons/ai.svg",
                                            label: t!("ai.title"),
                                            enabled: true,
                                            active: active_submenu == Some(TabActionsSubmenu::Ai),
                                        },
                                        TabActionsSubmenuHandlers {
                                            on_hover: cx.listener(|this, hovered: &bool, _, cx| {
                                                if *hovered {
                                                    this.open_tab_actions_submenu(
                                                        TabActionsSubmenu::Ai,
                                                        cx,
                                                    );
                                                }
                                            }),
                                            on_click: cx.listener(|this, _, _, cx| {
                                                this.open_tab_actions_submenu(
                                                    TabActionsSubmenu::Ai,
                                                    cx,
                                                );
                                            }),
                                        },
                                    ),
                                    ai_submenu,
                                ))
                            })
                            .when(show_session_group, |this| {
                                this.child(rows.fitted.separator())
                            })
                            .child(tab_actions_submenu_host(
                                "tab-actions-move-window-submenu",
                                tab_actions_submenu_item(
                                    &aim,
                                    &mut rows.fitted,
                                    TabActionsSubmenuItem {
                                        id: "tab-ctx-move-window",
                                        icon_path: "icons/net/move.svg",
                                        label: t!("tabCtx.moveToWindow"),
                                        enabled: true,
                                        active: active_submenu
                                            == Some(TabActionsSubmenu::MoveWindow),
                                    },
                                    TabActionsSubmenuHandlers {
                                        on_hover: cx.listener(|this, hovered: &bool, _, cx| {
                                            if *hovered {
                                                this.open_tab_actions_submenu(
                                                    TabActionsSubmenu::MoveWindow,
                                                    cx,
                                                );
                                            }
                                        }),
                                        on_click: cx.listener(|this, _, _, cx| {
                                            this.open_tab_actions_submenu(
                                                TabActionsSubmenu::MoveWindow,
                                                cx,
                                            );
                                        }),
                                    },
                                ),
                                move_window_submenu,
                            ))
                            .when(support.copy_ssh_host, |this| {
                                this.child(rows.item(
                                    "tab-ctx-copy-ip",
                                    t!("tabCtx.copyIp"),
                                    cx.listener(move |this, _, _, cx| {
                                        this.select_session(copy_host_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        this.copy_active_session_ssh_host(cx);
                                    }),
                                ))
                            })
                            .when(show_split_group, |this| this.child(rows.fitted.separator()))
                            .when(support.split, |this| {
                                this.child(rows.enabled_item(
                                    "tab-ctx-split-h",
                                    t!("tabCtx.splitHorizontal"),
                                    availability.split,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(
                                            split_horizontal_session_id.clone(),
                                            cx,
                                        );
                                        this.close_tab_actions(cx);
                                        if !this.tab_action_can_spawn_session(
                                            &split_horizontal_session_id,
                                        ) {
                                            this.shell.set_status(
                                                "active session cannot be duplicated for split"
                                                    .to_string(),
                                            );
                                            cx.notify();
                                            return;
                                        }
                                        this.split_workspace_with_duplicate(
                                            WorkspaceSplitDirection::Horizontal,
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .when(support.split, |this| {
                                this.child(rows.enabled_item(
                                    "tab-ctx-split-v",
                                    t!("tabCtx.splitVertical"),
                                    availability.split,
                                    cx.listener(move |this, _, window, cx| {
                                        this.select_session(split_vertical_session_id.clone(), cx);
                                        this.close_tab_actions(cx);
                                        if !this.tab_action_can_spawn_session(
                                            &split_vertical_session_id,
                                        ) {
                                            this.shell.set_status(
                                                "active session cannot be duplicated for split"
                                                    .to_string(),
                                            );
                                            cx.notify();
                                            return;
                                        }
                                        this.split_workspace_with_duplicate(
                                            WorkspaceSplitDirection::Vertical,
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            })
                            .when(support.split, |this| {
                                this.child(rows.item(
                                    "tab-ctx-unsplit",
                                    t!("tabCtx.unsplit"),
                                    cx.listener(|this, _, _, cx| {
                                        this.close_tab_actions(cx);
                                        this.unsplit_workspace(cx);
                                    }),
                                ))
                            })
                            .child(rows.fitted.separator())
                            .child(rows.enabled_item(
                                "tab-ctx-close",
                                t!("tabCtx.close"),
                                availability.close_tab,
                                cx.listener(move |this, _, _, cx| {
                                    this.close_tab_actions(cx);
                                    this.close_tab_active_pane(&tab_root_id, cx);
                                }),
                            ))
                            .child(rows.item(
                                "tab-ctx-close-all",
                                t!("tabCtx.closeAll"),
                                cx.listener(|this, _, window, cx| {
                                    this.close_tab_actions(cx);
                                    this.open_close_all_sessions_confirm(window, cx);
                                }),
                            ))
                            .child(rows.enabled_item(
                                "tab-ctx-close-interrupted",
                                t!("tabCtx.closeAllInterrupted"),
                                availability.close_interrupted,
                                cx.listener(|this, _, window, cx| {
                                    this.close_tab_actions(cx);
                                    this.close_all_interrupted_sessions(window, cx);
                                }),
                            ))
                            .child(rows.enabled_item(
                                "tab-ctx-close-others",
                                t!("tabCtx.closeInactive"),
                                availability.close_inactive,
                                cx.listener(move |this, _, _, cx| {
                                    this.close_tab_actions(cx);
                                    this.close_inactive_sessions(inactive_anchor.clone(), cx);
                                }),
                            ))
                            .child(rows.enabled_item(
                                "tab-ctx-close-right",
                                t!("tabCtx.closeRight"),
                                availability.close_right,
                                cx.listener(move |this, _, _, cx| {
                                    this.close_tab_actions(cx);
                                    this.close_sessions_to_right(right_anchor.clone(), cx);
                                }),
                            ))
                            .when(support.session_info, |this| {
                                this.child(rows.item(
                                    "tab-ctx-info",
                                    t!("tabCtx.sessionInfo"),
                                    cx.listener(move |this, _, window, cx| {
                                        this.close_tab_actions(cx);
                                        let Some(connection_id) = this
                                            .tab_action_source_connection_id(&info_session_id)
                                            .map(ToOwned::to_owned)
                                        else {
                                            this.shell.set_status(
                                                "session has no saved connection to edit"
                                                    .to_string(),
                                            );
                                            cx.notify();
                                            return;
                                        };
                                        this.open_connection_editor(
                                            Some(connection_id),
                                            None,
                                            false,
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            }),
                    )
                    .map(|menu| {
                        let width = f32::from(rows.fitted.width());
                        let (x, y) = self
                            .session
                            .dialog_tab_actions_anchor()
                            .unwrap_or(((viewport_w - width) * 0.5, 74.));
                        let (x, y) = clamp_tab_actions_position(
                            x,
                            y,
                            width,
                            rows.fitted.height().min(max_height).into(),
                            viewport_w,
                            viewport_h,
                        );
                        menu.left(px(x)).top(px(y)).w(px(width))
                    }),
            )
            .into_any_element()
    }

    fn open_tab_actions_submenu(&mut self, submenu: TabActionsSubmenu, cx: &mut Context<Self>) {
        if self.session.dialog_select_tab_actions_submenu(submenu) {
            cx.notify();
        }
    }
}

fn tab_actions_submenu_host(
    id: &'static str,
    trigger: impl IntoElement,
    content: Option<AnyElement>,
) -> AnyElement {
    let trigger = trigger.into_any_element();
    let hosted = if let Some(content) = content {
        NyaPopover::new(id, trigger, content)
            .placement(NyaPopoverPlacement::Right)
            .align(NyaPopoverAlign::Start)
            .offset(px(4.))
            .appearance(false)
            .overlay_closable(false)
            .trigger_click(false)
            .open(true)
            .into_any_element()
    } else {
        trigger
    };
    div()
        .h(FittedMenuRows::ROW_HEIGHT)
        .w_full()
        .flex_none()
        .child(hosted)
        .into_any_element()
}

fn tab_actions_submenu_item<OnHover, OnClick>(
    aim: &NyaSubmenuAim,
    rows: &mut FittedMenuRows<'_>,
    item: TabActionsSubmenuItem,
    handlers: TabActionsSubmenuHandlers<OnHover, OnClick>,
) -> AnyElement
where
    OnHover: Fn(&bool, &mut Window, &mut App) + 'static,
    OnClick: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    rows.submenu_trigger(
        item.id,
        item.label,
        item.icon_path,
        item.enabled,
        item.active,
    )
    .when(item.enabled, |row| {
        row.when(item.active, |row| row.child(aim.trigger()))
            .on_hover(aim.on_hover(item.id, handlers.on_hover))
            .on_click(handlers.on_click)
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{MoveWindowMenuDestination, move_window_menu_items};
    use nyaterm_core::WorkspaceId;

    #[test]
    fn tab_actions_menu_keeps_new_window_when_no_existing_target_is_available() {
        let items = move_window_menu_items([]);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].icon_path, "icons/menu/external.svg");
        assert!(!items[0].separator_before);
        assert_eq!(items[0].destination, MoveWindowMenuDestination::NewWindow);
    }

    #[test]
    fn tab_actions_menu_orders_and_icons_move_window_targets() {
        let second = WorkspaceId::new();
        let fourth = WorkspaceId::new();
        let items = move_window_menu_items([(second, 2), (fourth, 4)]);

        assert_eq!(items.len(), 3);
        assert_eq!(items[0].destination, MoveWindowMenuDestination::NewWindow);
        assert_eq!(items[0].icon_path, "icons/menu/external.svg");
        assert!(items[1].separator_before);
        assert_eq!(items[1].icon_path, "icons/workspace.svg");
        assert_eq!(
            items[1].destination,
            MoveWindowMenuDestination::Workspace {
                workspace_id: second,
                ordinal: 2,
            }
        );
        assert!(!items[2].separator_before);
        assert_eq!(items[2].icon_path, "icons/workspace.svg");
        assert_eq!(
            items[2].destination,
            MoveWindowMenuDestination::Workspace {
                workspace_id: fourth,
                ordinal: 4,
            }
        );
    }
}

#[cfg(test)]
mod shared_row_tests {
    use super::{TabActionsSubmenuHandlers, TabActionsSubmenuItem, tab_actions_submenu_item};
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
    use std::cell::Cell;
    use std::rc::Rc;

    struct SubmenuFixture {
        clicks: Rc<Cell<usize>>,
        hovers: Rc<Cell<usize>>,
    }
    impl Render for SubmenuFixture {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut rows = nyaterm_ui::presentation::FittedMenuRows::new(
                window,
                window.text_style().font(),
                nyaterm_ui::theme_palette("github-dark"),
                px(200.),
                px(200.),
            );
            let mut menu = div().w(px(200.)).flex().flex_col();
            for (id, enabled) in [("submenu-enabled", true), ("submenu-disabled", false)] {
                let clicks = self.clicks.clone();
                let hovers = self.hovers.clone();
                menu = menu.child(tab_actions_submenu_item(
                    &nyaterm_ui::NyaSubmenuAim::default(),
                    &mut rows,
                    TabActionsSubmenuItem {
                        id,
                        icon_path: "icons/copy.svg",
                        label: "Actions".into(),
                        enabled,
                        active: enabled,
                    },
                    TabActionsSubmenuHandlers {
                        on_click: move |_: &gpui::ClickEvent, _: &mut Window, _: &mut gpui::App| {
                            clicks.set(clicks.get() + 1)
                        },
                        on_hover: move |hovered: &bool, _: &mut Window, _: &mut gpui::App| {
                            if *hovered {
                                hovers.set(hovers.get() + 1);
                            }
                        },
                    },
                ));
            }
            menu
        }
    }

    #[gpui::test]
    fn submenu_visual_sharing_preserves_disabled_hover_and_clicks(cx: &mut TestAppContext) {
        let clicks = Rc::new(Cell::new(0));
        let hovers = Rc::new(Cell::new(0));
        let (_, ref mut cx) = cx.add_window_view(|_, _| SubmenuFixture {
            clicks: clicks.clone(),
            hovers: hovers.clone(),
        });
        cx.run_until_parked();
        cx.simulate_mouse_move(gpui::point(px(500.), px(500.)), None, Default::default());
        hovers.set(0);
        let disabled = cx.debug_bounds("submenu-disabled").unwrap();
        assert_eq!(disabled.size.height, px(30.));
        cx.simulate_mouse_move(disabled.center(), None, Default::default());
        cx.simulate_click(disabled.center(), Default::default());
        assert_eq!(clicks.get(), 0);
        assert_eq!(hovers.get(), 0);
        let enabled = cx.debug_bounds("submenu-enabled").unwrap();
        assert_eq!(enabled.size.height, px(30.));
        cx.simulate_mouse_move(enabled.center(), None, Default::default());
        cx.simulate_click(enabled.center(), Default::default());
        assert_eq!(clicks.get(), 1);
        assert_eq!(hovers.get(), 1);
    }
}
