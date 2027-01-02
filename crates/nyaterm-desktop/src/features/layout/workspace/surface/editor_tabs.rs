use gpui::{
    Context, FontWeight, IntoElement, MouseButton, SharedString, div, prelude::*, px, rgb, rgba,
    svg,
};
use nyaterm_i18n::t;
use nyaterm_ui::tab_close::NyaTabCloseButton;
use nyaterm_ui::{NyaContextMenu, NyaMenuItem, NyaTooltip};

use crate::features::NyaTermApp;
use crate::features::shell::{SessionTabDragPreview, WorkspaceTabDragPayload};
use crate::models::WorkspaceTabId;

impl NyaTermApp {
    pub(super) fn editor_strip_tab(
        &mut self,
        id: String,
        index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(document) = self.transfer.editor_tab(&id) else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let key = WorkspaceTabId::Editor(id).layout_key();
        let selected = active == Some(key.as_str());
        let tab_group = SharedString::from(format!("editor-tab-group-{}", document.id));
        let hover_bg = self.shell_surface_color(palette.hover);
        let click_key = key.clone();
        let close_key = key.clone();
        let middle_key = key.clone();
        let drop_key = key.clone();
        let is_drag_source = self.session.tab_drag_source_is(&key);
        let motion = self
            .shell
            .tab_strip_motion(self.shell.terminal_group_for_tab(&key));
        let has_local_preview = motion.borrow().preview(&key).is_some();
        let payload = WorkspaceTabDragPayload {
            source_workspace_id: self.workspace_id,
            root_tab_id: key.clone(),
            source_revision: self.workspace_revision(),
            tab_id: crate::features::shell::session_tabs::SessionStripTabId::Workspace(
                WorkspaceTabId::from_layout_key(&key),
            ),
            order_index: index,
            source_group_id: self.shell.terminal_group_for_tab(&key),
            display_name: document.name.clone(),
            kind_icon: "icons/file/text.svg",
            preview_background: palette.surface,
            preview_border: palette.border,
            preview_text: palette.text,
            preview_text_muted: palette.text_muted,
            preview_accent: palette.link,
        };
        let app = cx.weak_entity();
        let title = format!(
            "{}\n{}",
            document.remote_path,
            document
                .session_id
                .as_deref()
                .and_then(|id| self.session.display_name(id))
                .unwrap_or_default()
        );
        let tab = div()
            .id(SharedString::from(format!("editor-tab-{}", document.id)))
            .debug_selector(|| format!("editor-tab-{}", document.id))
            .group(tab_group.clone())
            .min_w(px(118.))
            .max_w(px(236.))
            .flex_none()
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .relative();
        let tab = self
            .style_workspace_strip_tab(
                tab,
                index,
                selected,
                self.shell_surface_color(palette.bg),
                rgba(0x00000000),
            )
            .cursor_pointer()
            .when(is_drag_source, |this| {
                this.opacity(if has_local_preview { 0. } else { 0.55 })
            })
            .hover(move |this| this.bg(hover_bg))
            .tooltip(move |window, cx| NyaTooltip::new(title.clone()).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| app.activate_workspace_tab(&click_key, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.request_workspace_tabs_close(vec![middle_key.clone()], None, cx);
                }),
            )
            .on_drag(payload, move |payload, position, window, cx| {
                let width = motion
                    .borrow()
                    .width(&payload.tab_id.layout_key())
                    .unwrap_or(118.);
                window.defer(cx, |window, cx| {
                    cx.set_active_drag_cursor_style(gpui::CursorStyle::ClosedHand, window);
                });
                let _ = app.update(cx, |app, cx| {
                    app.begin_session_tab_drag(payload, position, window, cx)
                });
                cx.new(|_| SessionTabDragPreview::new(payload.clone(), position).with_width(width))
            })
            .on_drop(
                cx.listener(move |app, payload: &WorkspaceTabDragPayload, _, cx| {
                    let group = app.shell.terminal_group_for_tab(&drop_key);
                    if payload.tab_id.is_start()
                        && (payload.source_workspace_id != app.workspace_id
                            || payload.source_group_id != group)
                    {
                        app.clear_session_tab_drag(cx);
                        return;
                    }
                    app.accept_session_tab_drop(payload, cx);
                    if app.commit_session_tab_preview(payload, &group, cx) {
                        return;
                    }
                    if payload.source_workspace_id == app.workspace_id {
                        app.reorder_session_relative(
                            payload.tab_id.layout_key(),
                            drop_key.clone(),
                            false,
                            cx,
                        );
                    }
                }),
            )
            .when(selected, |this| {
                let modern = self.workspace_modern_chrome();
                this.child(
                    div()
                        .debug_selector(|| format!("editor-tab-active-{}", document.id))
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(if modern {
                            rgba(0x00000000)
                        } else {
                            rgb(palette.primary)
                        }),
                )
            })
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/file/text.svg")
                            .size(px(14.))
                            .text_color(rgb(palette.link)),
                    ),
            )
            .child(
                div()
                    .min_w(px(12.))
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_dimmed))
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(160.))
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .font_weight(if self.workspace_modern_chrome() && selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if selected {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(document.name.clone()),
            )
            .child(
                NyaTabCloseButton::new(
                    format!("editor-tab-close-{}", document.id),
                    tab_group,
                    palette,
                    if document.dirty {
                        format!("{} · {}", t!("common.close"), t!("fileEditor.unsaved"))
                    } else {
                        t!("common.close").to_string()
                    },
                )
                .active(selected)
                .dirty(document.dirty)
                .modern(self.workspace_modern_chrome())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.request_workspace_tabs_close(vec![close_key.clone()], None, cx);
                })),
            );
        let app = cx.weak_entity();
        NyaContextMenu::new_dynamic(tab, move |_, cx| {
            let Some(app) = app.upgrade() else {
                return Vec::new();
            };
            let group = app
                .read(cx)
                .shell
                .terminal_group_for_tab(&key)
                .and_then(|group| app.read(cx).shell.terminal_group_tabs(&group))
                .map(|(tabs, _)| tabs)
                .unwrap_or_default();
            let index = group
                .iter()
                .position(|id| id == &key)
                .unwrap_or(group.len());
            let all = app.read(cx).workspace_tab_ids();
            [
                (t!("common.close").to_string(), vec![key.clone()]),
                (
                    t!("workspaceTabs.closeOthers").to_string(),
                    group.iter().filter(|id| *id != &key).cloned().collect(),
                ),
                (
                    t!("workspaceTabs.closeRight").to_string(),
                    group.iter().skip(index + 1).cloned().collect(),
                ),
                (t!("workspaceTabs.closeGroup").to_string(), group),
                (t!("workspaceTabs.closeAll").to_string(), all),
            ]
            .into_iter()
            .map(|(label, targets)| {
                let app = app.downgrade();
                NyaMenuItem::action(label)
                    .disabled(targets.is_empty())
                    .on_click(move |_, _, cx| {
                        let targets = targets.clone();
                        let app = app.clone();
                        // Open close confirmations only after the popup has dismissed.
                        cx.defer(move |cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.request_workspace_tabs_close(targets, None, cx)
                            });
                        });
                    })
            })
            .collect()
        })
        .into_any_element()
    }

    pub(super) fn note_strip_tab(
        &mut self,
        id: String,
        index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (name, dirty) = self.note_tab_title(&id, cx);
        let note_id = id.clone();
        let palette = self.theme_palette();
        let key = WorkspaceTabId::Note(id).layout_key();
        let selected = active == Some(key.as_str());
        let tab_group = SharedString::from(format!("note-tab-group-{}", note_id));
        let hover_bg = self.shell_surface_color(palette.hover);
        let click_key = key.clone();
        let close_key = key.clone();
        let middle_key = key.clone();
        let drop_key = key.clone();
        let is_drag_source = self.session.tab_drag_source_is(&key);
        let motion = self
            .shell
            .tab_strip_motion(self.shell.terminal_group_for_tab(&key));
        let has_local_preview = motion.borrow().preview(&key).is_some();
        let payload = WorkspaceTabDragPayload {
            source_workspace_id: self.workspace_id,
            root_tab_id: key.clone(),
            source_revision: self.workspace_revision(),
            tab_id: crate::features::shell::session_tabs::SessionStripTabId::Workspace(
                WorkspaceTabId::from_layout_key(&key),
            ),
            order_index: index,
            source_group_id: self.shell.terminal_group_for_tab(&key),
            display_name: name.clone(),
            kind_icon: "icons/notes.svg",
            preview_background: palette.surface,
            preview_border: palette.border,
            preview_text: palette.text,
            preview_text_muted: palette.text_muted,
            preview_accent: palette.link,
        };
        let app = cx.weak_entity();
        let title = name.clone();
        let tab = div()
            .id(SharedString::from(format!("note-tab-{}", note_id)))
            .debug_selector(|| format!("note-tab-{}", note_id))
            .group(tab_group.clone())
            .min_w(px(118.))
            .max_w(px(236.))
            .flex_none()
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .relative();
        let tab = self
            .style_workspace_strip_tab(
                tab,
                index,
                selected,
                self.shell_surface_color(palette.bg),
                rgba(0x00000000),
            )
            .cursor_default()
            .when(is_drag_source, |this| {
                this.opacity(if has_local_preview { 0. } else { 0.55 })
            })
            .hover(move |this| this.bg(hover_bg))
            .tooltip(move |window, cx| NyaTooltip::new(title.clone()).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| app.activate_workspace_tab(&click_key, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.request_workspace_tabs_close(vec![middle_key.clone()], None, cx);
                }),
            )
            .on_drag(payload, move |payload, position, window, cx| {
                let width = motion
                    .borrow()
                    .width(&payload.tab_id.layout_key())
                    .unwrap_or(118.);
                window.defer(cx, |window, cx| {
                    cx.set_active_drag_cursor_style(gpui::CursorStyle::ClosedHand, window);
                });
                let _ = app.update(cx, |app, cx| {
                    app.begin_session_tab_drag(payload, position, window, cx)
                });
                cx.new(|_| SessionTabDragPreview::new(payload.clone(), position).with_width(width))
            })
            .on_drop(
                cx.listener(move |app, payload: &WorkspaceTabDragPayload, _, cx| {
                    let group = app.shell.terminal_group_for_tab(&drop_key);
                    if payload.tab_id.is_start()
                        && (payload.source_workspace_id != app.workspace_id
                            || payload.source_group_id != group)
                    {
                        app.clear_session_tab_drag(cx);
                        return;
                    }
                    app.accept_session_tab_drop(payload, cx);
                    if app.commit_session_tab_preview(payload, &group, cx) {
                        return;
                    }
                    if payload.source_workspace_id == app.workspace_id {
                        app.reorder_session_relative(
                            payload.tab_id.layout_key(),
                            drop_key.clone(),
                            false,
                            cx,
                        );
                    }
                }),
            )
            .when(selected, |this| {
                let modern = self.workspace_modern_chrome();
                this.child(
                    div()
                        .debug_selector(|| format!("note-tab-active-{}", note_id))
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(if modern {
                            rgba(0x00000000)
                        } else {
                            rgb(palette.primary)
                        }),
                )
            })
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/notes.svg")
                            .size(px(14.))
                            .text_color(rgb(palette.link)),
                    ),
            )
            .child(
                div()
                    .min_w(px(12.))
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_dimmed))
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(160.))
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .font_weight(if self.workspace_modern_chrome() && selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if selected {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .child(
                NyaTabCloseButton::new(
                    format!("note-tab-close-{}", note_id),
                    tab_group,
                    palette,
                    if dirty {
                        format!("{} · {}", t!("common.close"), t!("fileEditor.unsaved"))
                    } else {
                        t!("common.close").to_string()
                    },
                )
                .active(selected)
                .dirty(dirty)
                .modern(self.workspace_modern_chrome())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.request_workspace_tabs_close(vec![close_key.clone()], None, cx);
                })),
            );
        let app = cx.weak_entity();
        NyaContextMenu::new_dynamic(tab, move |_, cx| {
            let Some(app) = app.upgrade() else {
                return Vec::new();
            };
            let group = app
                .read(cx)
                .shell
                .terminal_group_for_tab(&key)
                .and_then(|group| app.read(cx).shell.terminal_group_tabs(&group))
                .map(|(tabs, _)| tabs)
                .unwrap_or_default();
            let index = group
                .iter()
                .position(|id| id == &key)
                .unwrap_or(group.len());
            let all = app.read(cx).workspace_tab_ids();
            [
                (t!("common.close").to_string(), vec![key.clone()]),
                (
                    t!("workspaceTabs.closeOthers").to_string(),
                    group.iter().filter(|id| *id != &key).cloned().collect(),
                ),
                (
                    t!("workspaceTabs.closeRight").to_string(),
                    group.iter().skip(index + 1).cloned().collect(),
                ),
                (t!("workspaceTabs.closeGroup").to_string(), group),
                (t!("workspaceTabs.closeAll").to_string(), all),
            ]
            .into_iter()
            .map(|(label, targets)| {
                let app = app.downgrade();
                NyaMenuItem::action(label)
                    .disabled(targets.is_empty())
                    .on_click(move |_, _, cx| {
                        let targets = targets.clone();
                        let app = app.clone();
                        // Open close confirmations only after the popup has dismissed.
                        cx.defer(move |cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.request_workspace_tabs_close(targets, None, cx)
                            });
                        });
                    })
            })
            .collect()
        })
        .into_any_element()
    }

    pub(super) fn file_manager_strip_tab(
        &mut self,
        id: String,
        index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let key = WorkspaceTabId::FileManager(id.clone()).layout_key();
        let selected = active == Some(key.as_str());
        let tab_group = SharedString::from(format!("file-manager-tab-group-{id}"));
        let hover_bg = self.shell_surface_color(palette.hover);
        let click_key = key.clone();
        let close_key = key.clone();
        let middle_key = key.clone();
        let drop_key = key.clone();
        let title = self.file_manager_tab_title(&id, cx);
        let payload = WorkspaceTabDragPayload {
            source_workspace_id: self.workspace_id,
            root_tab_id: key.clone(),
            source_revision: self.workspace_revision(),
            tab_id: crate::features::shell::session_tabs::SessionStripTabId::Workspace(
                WorkspaceTabId::from_layout_key(&key),
            ),
            order_index: index,
            source_group_id: self.shell.terminal_group_for_tab(&key),
            display_name: title.clone(),
            kind_icon: "icons/file-manager.svg",
            preview_background: palette.surface,
            preview_border: palette.border,
            preview_text: palette.text,
            preview_text_muted: palette.text_muted,
            preview_accent: palette.link,
        };
        let app = cx.weak_entity();
        let tab = div()
            .id(SharedString::from(format!("file-manager-tab-{id}")))
            .group(tab_group.clone())
            .min_w(px(118.))
            .max_w(px(236.))
            .flex_none()
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .relative();
        let tab = self
            .style_workspace_strip_tab(
                tab,
                index,
                selected,
                self.shell_surface_color(palette.bg),
                rgba(0x00000000),
            )
            .cursor_pointer()
            .hover(move |this| this.bg(hover_bg))
            .tooltip(move |window, cx| NyaTooltip::new(title.clone()).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| app.activate_workspace_tab(&click_key, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.request_workspace_tabs_close(vec![middle_key.clone()], None, cx);
                }),
            )
            .on_drag(payload, move |payload, position, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.begin_session_tab_drag(payload, position, window, cx)
                });
                cx.new(|_| SessionTabDragPreview::new(payload.clone(), position))
            })
            .on_drop(
                cx.listener(move |app, payload: &WorkspaceTabDragPayload, _, cx| {
                    let group = app.shell.terminal_group_for_tab(&drop_key);
                    if payload.tab_id.is_start()
                        && (payload.source_workspace_id != app.workspace_id
                            || payload.source_group_id != group)
                    {
                        app.clear_session_tab_drag(cx);
                        return;
                    }
                    app.accept_session_tab_drop(payload, cx);
                    if app.commit_session_tab_preview(payload, &group, cx) {
                        return;
                    }
                    if payload.source_workspace_id == app.workspace_id {
                        app.reorder_session_relative(
                            payload.tab_id.layout_key(),
                            drop_key.clone(),
                            false,
                            cx,
                        );
                    }
                }),
            )
            .child(
                svg()
                    .path("icons/file-manager.svg")
                    .size(px(14.))
                    .text_color(rgb(palette.link)),
            )
            .child(
                div()
                    .min_w(px(12.))
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_dimmed))
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .font_weight(if self.workspace_modern_chrome() && selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if selected {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(t!("fileManager.tabTitle").to_string()),
            )
            .child(
                NyaTabCloseButton::new(
                    format!("file-manager-tab-close-{id}"),
                    tab_group,
                    palette,
                    t!("common.close").to_string(),
                )
                .active(selected)
                .modern(self.workspace_modern_chrome())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.request_workspace_tabs_close(vec![close_key.clone()], None, cx);
                })),
            );
        tab.into_any_element()
    }
    /// Strip tab for an embedded browser page.
    ///
    /// Deliberately simpler than the note tab: a browser tab owns no document
    /// state to lose, so the close button never asks, and dragging it into another
    /// group is not offered until the drop path is verified for native views.
    pub(super) fn browser_strip_tab(
        &mut self,
        id: String,
        index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let name = self.browser_tab_title(&id);
        let palette = self.theme_palette();
        let key = WorkspaceTabId::Browser(id.clone()).layout_key();
        let selected = active == Some(key.as_str());
        let tab_group = SharedString::from(format!("browser-tab-group-{}", id));
        let hover_bg = self.shell_surface_color(palette.hover);
        let click_key = key.clone();
        let close_key = key.clone();
        let middle_key = key.clone();
        let drop_key = key.clone();
        let context_key = key.clone();
        let title = name.clone();
        let is_drag_source = self.session.tab_drag_source_is(&key);
        let motion = self
            .shell
            .tab_strip_motion(self.shell.terminal_group_for_tab(&key));
        let has_local_preview = motion.borrow().preview(&key).is_some();
        // A browser tab drags like any other: the layout key is all the drop
        // machinery needs, and a page moved to another group keeps its helper
        // because nothing about the tab's own state changes.
        let payload = WorkspaceTabDragPayload {
            source_workspace_id: self.workspace_id,
            root_tab_id: key.clone(),
            source_revision: self.workspace_revision(),
            tab_id: crate::features::shell::session_tabs::SessionStripTabId::Workspace(
                WorkspaceTabId::Browser(id.clone()),
            ),
            order_index: index,
            source_group_id: self.shell.terminal_group_for_tab(&key),
            display_name: name.clone(),
            kind_icon: crate::features::browser::BROWSER_TAB_ICON,
            preview_background: palette.surface,
            preview_border: palette.border,
            preview_text: palette.text,
            preview_text_muted: palette.text_muted,
            preview_accent: palette.link,
        };
        let app_for_drag = cx.weak_entity();
        let tab = div()
            .id(SharedString::from(format!("browser-tab-{}", id)))
            .debug_selector(|| format!("browser-tab-{}", id))
            .group(tab_group.clone())
            .min_w(px(118.))
            .max_w(px(236.))
            .flex_none()
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .relative();
        let tab = self
            .style_workspace_strip_tab(
                tab,
                index,
                selected,
                self.shell_surface_color(palette.bg),
                rgba(0x00000000),
            )
            .cursor_pointer()
            .when(is_drag_source, |this| {
                this.opacity(if has_local_preview { 0. } else { 0.55 })
            })
            .hover(move |this| this.bg(hover_bg))
            .tooltip(move |window, cx| NyaTooltip::new(title.clone()).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| app.activate_workspace_tab(&click_key, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.request_workspace_tabs_close(vec![middle_key.clone()], None, cx);
                }),
            )
            .on_drag(payload, move |payload, position, window, cx| {
                let width = motion
                    .borrow()
                    .width(&payload.tab_id.layout_key())
                    .unwrap_or(118.);
                window.defer(cx, |window, cx| {
                    cx.set_active_drag_cursor_style(gpui::CursorStyle::ClosedHand, window);
                });
                let _ = app_for_drag.update(cx, |app, cx| {
                    app.begin_session_tab_drag(payload, position, window, cx)
                });
                cx.new(|_| SessionTabDragPreview::new(payload.clone(), position).with_width(width))
            })
            .on_drop(
                cx.listener(move |app, payload: &WorkspaceTabDragPayload, _, cx| {
                    let group = app.shell.terminal_group_for_tab(&drop_key);
                    app.accept_session_tab_drop(payload, cx);
                    if app.commit_session_tab_preview(payload, &group, cx) {
                        return;
                    }
                    if payload.source_workspace_id == app.workspace_id {
                        app.reorder_session_relative(
                            payload.tab_id.layout_key(),
                            drop_key.clone(),
                            false,
                            cx,
                        );
                    }
                }),
            )
            .when(selected, |this| {
                let modern = self.workspace_modern_chrome();
                this.child(
                    div()
                        .debug_selector(|| format!("browser-tab-active-{}", id))
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(if modern {
                            rgba(0x00000000)
                        } else {
                            rgb(palette.primary)
                        }),
                )
            })
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(crate::features::browser::BROWSER_TAB_ICON)
                            .size(px(14.))
                            .text_color(rgb(palette.link)),
                    ),
            )
            .child(
                div()
                    .min_w(px(12.))
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_dimmed))
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(160.))
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .font_weight(if self.workspace_modern_chrome() && selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if selected {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .child(
                NyaTabCloseButton::new(
                    format!("browser-tab-close-{}", id),
                    tab_group,
                    palette,
                    t!("common.close").to_string(),
                )
                .active(selected)
                .modern(self.workspace_modern_chrome())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.request_workspace_tabs_close(vec![close_key.clone()], None, cx);
                })),
            );
        let app = cx.weak_entity();
        NyaContextMenu::new_dynamic(tab, move |_, cx| {
            let Some(app) = app.upgrade() else {
                return Vec::new();
            };
            let group = app
                .read(cx)
                .shell
                .terminal_group_for_tab(&context_key)
                .and_then(|group| app.read(cx).shell.terminal_group_tabs(&group))
                .map(|(tabs, _)| tabs)
                .unwrap_or_default();
            let index = group
                .iter()
                .position(|id| id == &context_key)
                .unwrap_or(group.len());
            let all = app.read(cx).workspace_tab_ids();
            [
                (t!("common.close").to_string(), vec![context_key.clone()]),
                (
                    t!("workspaceTabs.closeOthers").to_string(),
                    group
                        .iter()
                        .filter(|id| *id != &context_key)
                        .cloned()
                        .collect(),
                ),
                (
                    t!("workspaceTabs.closeRight").to_string(),
                    group.iter().skip(index + 1).cloned().collect(),
                ),
                (t!("workspaceTabs.closeGroup").to_string(), group),
                (t!("workspaceTabs.closeAll").to_string(), all),
            ]
            .into_iter()
            .map(|(label, targets)| {
                let app = app.downgrade();
                NyaMenuItem::action(label)
                    .disabled(targets.is_empty())
                    .on_click(move |_, _, cx| {
                        let targets = targets.clone();
                        let app = app.clone();
                        cx.defer(move |cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.request_workspace_tabs_close(targets, None, cx)
                            });
                        });
                    })
            })
            .collect()
        })
        .into_any_element()
    }
}
