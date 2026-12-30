//! Note layout adapters. All document and navigation state stays in NoteEditor.
use std::{rc::Rc, sync::Arc};

use gpui::{Context, IntoElement, MouseButton, Pixels, Window, div, prelude::*, px, rgb};
use nyaterm_core::models::notes::editor_preferences::NotesEditorPreferenceChange;
use nyaterm_i18n::t;
use nyaterm_notes_gpui::editor::{EditorPane, NoteBodyLayout, NoteViewMode};
use nyaterm_notes_gpui::outline::{OutlineAction, OutlineHandler};
use nyaterm_ui::markdown::navigation::{NyaMarkdownLayout, NyaMarkdownLayoutHandler};
use nyaterm_ui::{NyaPopover, NyaPopoverAlign, NyaPopoverPlacement, ThemePalette};

use super::NoteEditor;
use super::navigation::{NoteSurface, ScrollBlock, effective_split_fraction, map_scroll};
use crate::app_shell::DesktopControllerGlobal;

const PREVIEW_HEADING_INSET: f64 = 8.;

impl NoteEditor {
    fn wide_outline(&self) -> bool {
        f32::from(self.navigation.root_bounds.size.width) >= 1100.
    }

    fn persist_layout(&self, change: NotesEditorPreferenceChange, cx: &mut Context<Self>) {
        let Some(controller) = cx
            .try_global::<DesktopControllerGlobal>()
            .map(|global| global.0.clone())
        else {
            return;
        };
        let task = controller.update(cx, |controller, _| {
            controller.submit_notes_editor_preference(change)
        });
        let app = self.app.clone();
        cx.spawn(async move |_, cx| {
            let failed = match task {
                Ok(task) => task.await.outcome.is_err(),
                Err(_) => true,
            };
            if failed {
                let _ = app.update(cx, |app, cx| {
                    app.shell
                        .set_status(t!("notes.layoutSaveFailed").to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn set_view_mode(&mut self, mode: NoteViewMode, cx: &mut Context<Self>) {
        if self.layout.mode == mode {
            return;
        }
        let previous = self.layout.mode;
        self.layout.mode = mode;
        self.navigation.driver = match mode {
            NoteViewMode::Source => NoteSurface::Source,
            NoteViewMode::Preview => NoteSurface::Preview,
            NoteViewMode::Split => match previous {
                NoteViewMode::Preview => NoteSurface::Preview,
                _ => NoteSurface::Source,
            },
        };
        self.navigation.pending_focus = Some(self.navigation.driver);
        self.navigation.last_source_y = None;
        self.navigation.last_preview_y = None;
        self.persist_layout(NotesEditorPreferenceChange::Mode(mode), cx);
        cx.notify();
    }

    pub(super) fn toggle_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.layout.outline_visible = !self.layout.outline_visible;
        self.persist_layout(
            NotesEditorPreferenceChange::OutlineVisible(self.layout.outline_visible),
            cx,
        );
        if self.layout.outline_visible {
            self.navigation.selected_heading = self.navigation.active_heading;
            if let Some(index) = self.navigation.selected_heading {
                self.navigation.outline_scroll.scroll_to_item(index);
            }
            window.focus(&self.navigation.outline_focus, cx);
        } else {
            self.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_sync_scroll(&mut self, cx: &mut Context<Self>) {
        self.layout.sync_scroll = !self.layout.sync_scroll;
        self.navigation.last_source_y = None;
        self.navigation.last_preview_y = None;
        self.persist_layout(
            NotesEditorPreferenceChange::SyncScroll(self.layout.sync_scroll),
            cx,
        );
        self.observe_navigation(cx);
        cx.notify();
    }

    pub(super) fn reset_split(&mut self, cx: &mut Context<Self>) {
        self.layout.split_percent = 50;
        self.navigation.dragging_split = false;
        self.navigation.pending_split_save = false;
        self.persist_layout(NotesEditorPreferenceChange::SplitPercent(50), cx);
        cx.notify();
    }

    pub(super) fn resize_note_split(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if !self.navigation.dragging_split {
            return;
        }
        let outline_width = if self.layout.outline_visible && self.wide_outline() {
            200.
        } else {
            0.
        };
        let bounds = self.navigation.root_bounds;
        let width = (f32::from(bounds.size.width) - outline_width).max(1.);
        let percent = ((f32::from(x - bounds.origin.x) - outline_width) / width * 100.)
            .round()
            .clamp(20., 80.) as u8;
        if percent != self.layout.split_percent {
            self.layout.split_percent = percent;
            self.navigation.pending_split_save = true;
            cx.notify();
        }
    }

    pub(super) fn finish_note_split(&mut self, cx: &mut Context<Self>) {
        let dragging = std::mem::take(&mut self.navigation.dragging_split);
        if std::mem::take(&mut self.navigation.pending_split_save) {
            self.persist_layout(
                NotesEditorPreferenceChange::SplitPercent(self.layout.split_percent),
                cx,
            );
        }
        if dragging {
            cx.notify();
        }
    }

    fn divider(&self, palette: ThemePalette, cx: &mut Context<Self>) -> gpui::AnyElement {
        nyaterm_ui::resize_handle::vertical_resize_handle_visual(
            palette,
            self.navigation.dragging_split,
            false,
        )
        .id("note-splitter")
        .track_focus(&self.navigation.splitter_focus)
        .tab_index(0)
        .focus_visible(|style| style.bg(rgb(palette.primary)))
        .cursor(gpui::CursorStyle::ResizeLeftRight)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                window.focus(&this.navigation.splitter_focus, cx);
                if event.click_count >= 2 {
                    this.reset_split(cx);
                } else {
                    this.navigation.dragging_split = true;
                    cx.notify();
                }
                cx.stop_propagation();
            }),
        )
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            let next = match event.keystroke.key.as_str() {
                "left" => this.layout.split_percent.saturating_sub(5).max(20),
                "right" => this.layout.split_percent.saturating_add(5).min(80),
                "home" => 50,
                _ => return,
            };
            if next != this.layout.split_percent {
                this.layout.split_percent = next;
                this.navigation.pending_split_save = true;
                cx.notify();
            }
            cx.stop_propagation();
        }))
        .on_key_up(cx.listener(|this, _, _, cx| this.finish_note_split(cx)))
        .into_any_element()
    }

    fn render_outline(&self, palette: ThemePalette, cx: &mut Context<Self>) -> gpui::AnyElement {
        let syntax = self.markdown_preview.markdown_syntax(cx);
        let token = syntax.as_ref().map(|syntax| syntax.token);
        let owner = cx.weak_entity();
        let handler: OutlineHandler = Rc::new(move |action, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.outline_action(action, token, window, cx)
            });
        });
        nyaterm_notes_gpui::outline::outline_with_metrics(
            syntax
                .as_ref()
                .map(|syntax| syntax.headings.as_ref())
                .unwrap_or_default(),
            self.navigation.active_heading,
            self.navigation.selected_heading,
            &self.navigation.outline_focus,
            &self.navigation.outline_scroll,
            palette,
            self.app
                .upgrade()
                .map(|app| app.read(cx).effective_ui_metrics())
                .unwrap_or_default(),
            handler,
        )
    }

    fn outline_action(
        &mut self,
        action: OutlineAction,
        token: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, OutlineAction::Close) {
            if self.layout.outline_visible {
                self.toggle_outline(window, cx);
            }
            return;
        }
        let Some(syntax) = self
            .markdown_preview
            .markdown_syntax(cx)
            .filter(|syntax| Some(syntax.token) == token)
        else {
            return;
        };
        if syntax.headings.is_empty() {
            return;
        }
        let index = match action {
            OutlineAction::Move(direction) => {
                let current = self
                    .navigation
                    .selected_heading
                    .or(self.navigation.active_heading)
                    .unwrap_or(0) as i64;
                let next = (current + i64::from(direction))
                    .clamp(0, syntax.headings.len() as i64 - 1) as usize;
                self.navigation.selected_heading = Some(next);
                self.navigation.outline_scroll.scroll_to_item(next);
                cx.notify();
                return;
            }
            OutlineAction::Navigate(index) => index,
            OutlineAction::Activate => self
                .navigation
                .selected_heading
                .or(self.navigation.active_heading)
                .unwrap_or(0),
            OutlineAction::Close => return,
        };
        let Some(heading) = syntax.headings.get(index) else {
            return;
        };
        self.navigation.selected_heading = Some(index);
        self.navigation.active_heading = Some(index);
        self.navigation.pending_heading =
            Some((syntax.source.to_string(), heading.source_range.start));
        if self.layout.mode != NoteViewMode::Preview {
            self.editor.update(cx, |editor, cx| {
                editor.reveal_source_anchor(heading.source_range.start, true, cx)
            });
            self.navigation.expected_source_y = self.editor.read(cx).source_viewport_y(cx);
        }
        self.apply_pending_heading(cx);
        if !self.wide_outline() && self.layout.outline_visible {
            self.layout.outline_visible = false;
            self.persist_layout(NotesEditorPreferenceChange::OutlineVisible(false), cx);
            self.navigation.pending_focus = Some(self.navigation.driver);
        }
        cx.notify();
    }

    fn apply_pending_heading(&mut self, cx: &mut Context<Self>) {
        let Some((source, offset)) = self.navigation.pending_heading.as_ref() else {
            return;
        };
        if source != &self.note.markdown {
            self.navigation.pending_heading = None;
            return;
        }
        if self.layout.mode == NoteViewMode::Source {
            self.navigation.pending_heading = None;
            return;
        }
        let Some(block) = self
            .navigation
            .blocks
            .iter()
            .filter(|block| block.source_range.contains(offset))
            .min_by_key(|block| block.source_range.len())
        else {
            return;
        };
        self.set_preview_y(block.preview_top - PREVIEW_HEADING_INSET, cx);
        self.navigation.pending_heading = None;
    }

    pub(super) fn wrap_outline_popup(
        &self,
        toolbar: gpui::AnyElement,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if self.wide_outline() {
            return toolbar;
        }
        let heading_count = self
            .markdown_preview
            .markdown_syntax(cx)
            .map_or(0, |syntax| syntax.headings.len());
        let max_height =
            (f32::from(self.navigation.root_bounds.size.height) - 70.).clamp(80., 420.);
        let height = nyaterm_notes_gpui::outline::preferred_height_with_metrics(
            heading_count,
            self.app
                .upgrade()
                .map(|app| app.read(cx).effective_ui_metrics())
                .unwrap_or_default(),
        )
        .min(max_height);
        let owner = cx.weak_entity();
        NyaPopover::new(
            "note-outline-popup",
            toolbar,
            div()
                .w(px(280.))
                .h(px(height))
                .child(self.render_outline(palette, cx)),
        )
        .placement(NyaPopoverPlacement::Bottom)
        .align(NyaPopoverAlign::Start)
        .open(self.layout.outline_visible)
        .trigger_click(false)
        .on_open_change(move |open, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                if !*open && this.layout.outline_visible {
                    this.toggle_outline(window, cx);
                }
            });
        })
        .into_any_element()
    }

    pub(super) fn render_note_body(
        &self,
        palette: ThemePalette,
        actions: Option<nyaterm_ui::text::NyaCodeBlockPresenter>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let owner = cx.weak_entity();
        let geometry: NyaMarkdownLayoutHandler = Rc::new(move |layout, _, cx| {
            let owner = owner.clone();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |this, cx| this.apply_preview_layout(layout, cx));
            });
        });
        let owner = cx.weak_entity();
        let user_input = Rc::new(move |pane, _: &mut Window, cx: &mut gpui::App| {
            let _ = owner.update(cx, |this, _| {
                this.navigation.user_driver(match pane {
                    EditorPane::Source => NoteSurface::Source,
                    EditorPane::Preview => NoteSurface::Preview,
                })
            });
        });
        let outline = (self.layout.outline_visible && self.wide_outline()).then(|| {
            div()
                .w(px(200.))
                .flex_shrink_0()
                .h_full()
                .min_h_0()
                .border_r_1()
                .border_color(rgb(palette.border))
                .child(self.render_outline(palette, cx))
                .into_any_element()
        });
        let fragment_owner = cx.weak_entity();
        let fragment_handler = Arc::new(
            move |fragment: gpui::SharedString, window: &mut Window, cx: &mut gpui::App| {
                let _ = fragment_owner.update(cx, |this, cx| {
                    let Some(syntax) = this.markdown_preview.markdown_syntax(cx) else {
                        return;
                    };
                    let Some(heading) = syntax.heading_for_fragment(&fragment) else {
                        return;
                    };
                    let Some(index) = syntax
                        .headings
                        .iter()
                        .position(|candidate| candidate.source_range == heading.source_range)
                    else {
                        return;
                    };
                    this.outline_action(
                        OutlineAction::Navigate(index),
                        Some(syntax.token),
                        window,
                        cx,
                    );
                });
            },
        );
        let content_width = f32::from(self.navigation.root_bounds.size.width)
            - if outline.is_some() { 200. } else { 0. };
        nyaterm_notes_gpui::editor::body_with_layout(
            &self.editor,
            &self.markdown_preview,
            self.layout.mode,
            palette,
            actions,
            NoteBodyLayout {
                source_fraction: effective_split_fraction(self.layout.split_percent, content_width),
                divider: Some(self.divider(palette, cx)),
                outline,
                preview_scroll: Some(self.navigation.preview_scroll.clone()),
                source_layout: Some((cx.entity().entity_id().as_u64(), geometry)),
                surface_input: Some(user_input),
                fragment_handler: Some(fragment_handler),
            },
        )
    }

    fn apply_preview_layout(&mut self, layout: NyaMarkdownLayout, cx: &mut Context<Self>) {
        if layout.view_id != cx.entity().entity_id().as_u64()
            || layout.source.as_ref() != self.note.markdown
        {
            return;
        }
        let Some(syntax) = self
            .markdown_preview
            .markdown_syntax(cx)
            .filter(|syntax| syntax.token == layout.token)
        else {
            return;
        };
        let scroll = &self.navigation.preview_scroll;
        let origin = f64::from(f32::from(scroll.bounds().top() + scroll.offset().y));
        let editor = self.editor.read(cx);
        let version = editor.source_layout_version(cx);
        let unchanged = self.navigation.source_layout_version == Some(version)
            && self
                .navigation
                .preview_layout
                .as_ref()
                .is_some_and(|previous| previous.token == syntax.token)
            && layout.blocks.len() == self.navigation.blocks.len()
            && layout
                .blocks
                .iter()
                .zip(&self.navigation.blocks)
                .all(|(new, old)| {
                    new.source_range == old.source_range
                        && (f64::from(f32::from(new.bounds.top())) - origin - old.preview_top).abs()
                            < 0.5
                        && (f64::from(f32::from(new.bounds.bottom())) - origin - old.preview_bottom)
                            .abs()
                            < 0.5
                });
        let retained_preview_anchor = (!unchanged
            && self.navigation.driver == NoteSurface::Preview
            && self
                .navigation
                .preview_layout
                .as_ref()
                .is_some_and(|previous| previous.token == layout.token)
            && self.navigation.pending_heading.is_none())
        .then(|| {
            let y = self.navigation.last_preview_y?;
            let block = self
                .navigation
                .blocks
                .iter()
                .filter(|block| block.preview_top <= y && y < block.preview_bottom)
                .min_by(|a, b| {
                    (a.preview_bottom - a.preview_top)
                        .total_cmp(&(b.preview_bottom - b.preview_top))
                })?;
            Some((
                block.source_range.clone(),
                ((y - block.preview_top) / (block.preview_bottom - block.preview_top).max(1.))
                    .clamp(0., 1.),
            ))
        })
        .flatten();
        if !unchanged {
            let line_height = editor.source_line_height(cx).unwrap_or(20.);
            self.navigation.blocks = layout
                .blocks
                .iter()
                .map(|block| {
                    // Preview navigation must also work before the source surface has
                    // ever been laid out. Synchronization separately requires it.
                    let top = editor
                        .source_y_for_offset(block.source_range.start, cx)
                        .unwrap_or(0.);
                    let end = block.source_range.end.min(self.note.markdown.len());
                    let last = if end > block.source_range.start {
                        self.note.markdown.floor_char_boundary(end - 1)
                    } else {
                        end
                    };
                    let bottom = editor.source_y_for_offset(last, cx).unwrap_or(top) + line_height;
                    ScrollBlock {
                        source_range: block.source_range.clone(),
                        source_top: top,
                        source_bottom: bottom,
                        preview_top: f64::from(f32::from(block.bounds.top())) - origin,
                        preview_bottom: f64::from(f32::from(block.bounds.bottom())) - origin,
                    }
                })
                .collect();
            self.navigation.source_layout_version = Some(version);
            self.navigation.last_source_y = None;
            self.navigation.last_preview_y = None;
        }
        self.navigation.preview_layout = Some(layout);
        if let Some((range, fraction)) = retained_preview_anchor
            && let Some(block) = self
                .navigation
                .blocks
                .iter()
                .find(|block| block.source_range == range)
        {
            self.set_preview_y(
                block.preview_top + (block.preview_bottom - block.preview_top) * fraction,
                cx,
            );
        }
        self.apply_pending_heading(cx);
        self.observe_navigation_inner(!unchanged, cx);
    }

    fn set_preview_y(&mut self, y: f64, cx: &mut Context<Self>) {
        let scroll = &self.navigation.preview_scroll;
        let y = y.clamp(0., f64::from(f32::from(scroll.max_offset().y)).max(0.));
        if (-f64::from(f32::from(scroll.offset().y)) - y).abs() < 1. {
            return;
        }
        let mut offset = scroll.offset();
        offset.y = px(-y as f32);
        self.navigation.expected_preview_y = Some(y);
        scroll.set_offset(offset);
        cx.notify();
    }

    pub(super) fn observe_navigation(&mut self, cx: &mut Context<Self>) {
        self.observe_navigation_inner(false, cx);
    }

    fn observe_navigation_inner(&mut self, force_alignment: bool, cx: &mut Context<Self>) {
        let Some(syntax) = self.markdown_preview.markdown_syntax(cx) else {
            return;
        };
        let editor = self.editor.read(cx);
        let source_y = editor.source_viewport_y(cx);
        let source_version = editor.source_layout_version(cx);
        let preview_y = -f64::from(f32::from(self.navigation.preview_scroll.offset().y));
        let source_changed = source_y.is_some_and(|y| {
            self.navigation
                .last_source_y
                .is_none_or(|old| (old - y).abs() >= 1.)
        });
        let preview_changed = self
            .navigation
            .last_preview_y
            .is_none_or(|old| (old - preview_y).abs() >= 1.);
        self.navigation.last_source_y = source_y;
        self.navigation.last_preview_y = Some(preview_y);
        let source_ack = source_y
            .zip(self.navigation.expected_source_y)
            .is_some_and(|(actual, expected)| (actual - expected).abs() < 1.);
        let preview_ack = self
            .navigation
            .expected_preview_y
            .is_some_and(|expected| (preview_y - expected).abs() < 1.);
        if source_ack {
            self.navigation.expected_source_y = None;
        }
        if preview_ack {
            self.navigation.expected_preview_y = None;
        }
        let source_offset = if self.layout.mode == NoteViewMode::Source
            || (self.layout.mode == NoteViewMode::Split
                && self.navigation.driver == NoteSurface::Source)
        {
            editor
                .source_viewport_anchor(cx)
                .map(|anchor| anchor.offset)
        } else {
            self.navigation
                .blocks
                .iter()
                .filter(|block| block.preview_top <= preview_y + PREVIEW_HEADING_INSET + 1.)
                .max_by(|a, b| a.preview_top.total_cmp(&b.preview_top))
                .map(|block| block.source_range.start)
        };
        let active = source_offset.and_then(|offset| {
            syntax
                .headings
                .iter()
                .rposition(|heading| heading.source_range.start <= offset)
        });
        if active != self.navigation.active_heading {
            self.navigation.active_heading = active;
            self.navigation.selected_heading = None;
            cx.notify();
        }
        if source_y.is_none()
            || self.layout.mode != NoteViewMode::Split
            || !self.layout.sync_scroll
            || self.navigation.pending_heading.is_some()
            || self
                .navigation
                .preview_layout
                .as_ref()
                .is_none_or(|layout| layout.token != syntax.token)
        {
            return;
        }
        // Fold/wrap changes need fresh source geometry from the next visible layout.
        if self.navigation.source_layout_version != Some(source_version) {
            return;
        }
        match self.navigation.driver {
            NoteSurface::Source if force_alignment || (source_changed && !source_ack) => {
                if let Some(y) = source_y
                    .and_then(|y| map_scroll(&self.navigation.blocks, NoteSurface::Source, y))
                {
                    self.set_preview_y(y, cx);
                }
            }
            NoteSurface::Preview if force_alignment || (preview_changed && !preview_ack) => {
                if let Some(y) =
                    map_scroll(&self.navigation.blocks, NoteSurface::Preview, preview_y)
                {
                    self.editor
                        .update(cx, |editor, cx| editor.scroll_to_source_y(y, cx));
                    self.navigation.expected_source_y = self.editor.read(cx).source_viewport_y(cx);
                }
            }
            _ => {}
        }
    }
}
