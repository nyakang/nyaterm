//! The panel owns one drag session. Immutable snapshots remain the catalog authority.
use crate::panel::actions::ConnectionPanelAction as A;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Bounds, Context, Pixels, Point, ScrollHandle, px};
use nyaterm_core::connection_tree::{
    Destination, DropProjection, MoveRequest, Node, NodeId, NodeKind, VisibleNode, plan_move,
    project_drop,
};

use crate::panel::ConnectionPanel;
use crate::panel::interaction::{ConnectionDragKind, ConnectionDragPayload};
use nyaterm_core::connection_list::ConnectionListRow;
use nyaterm_core::connection_list::ConnectionSortMode;
use nyaterm_core::connection_list::{
    apply_mixed_order, connection_sections, flatten_connection_rows,
};

#[derive(Default)]
pub(super) struct TreeDragState {
    active: Option<Session>,
    pub busy: bool,
    ticking: bool,
    pending_opened: HashSet<String>,
    pending_parent: Option<String>,
    pending_rows: Option<Vec<ConnectionListRow>>,
}

struct Session {
    source: NodeId,
    expected: Vec<Node>,
    excluded: HashSet<NodeId>,
    start_x: Pixels,
    initial_depth: usize,
    pointer: Point<Pixels>,
    bounds: Bounds<Pixels>,
    scroll: ScrollHandle,
    projection: Option<DropProjection>,
    hover: Option<(String, Instant)>,
    opened: HashSet<String>,
    reorder: bool,
    root_bounds: Option<Bounds<Pixels>>,
    offset: Pixels,
    rows: Arc<[ConnectionListRow]>,
    line: Option<(usize, usize)>,
    visible: Vec<VisibleNode>,
    indices: Vec<usize>,
}

fn edge_speed(y: f32, height: f32) -> f32 {
    let edge = 56_f32.min(height * 0.4);
    let distance = y.min(height - y);
    if distance >= edge || distance < 0. {
        return 0.;
    }
    let speed = 1800. * (1. - distance / edge).powi(2);
    if y < height / 2. { speed } else { -speed }
}

impl TreeDragState {
    pub fn active(&self) -> bool {
        self.active.is_some()
    }

    pub fn has_preview(&self) -> bool {
        self.active() || self.pending_rows.is_some()
    }
}

impl ConnectionPanel {
    pub fn drag_preview_label(&self) -> Option<String> {
        self.tree_drag
            .active
            .as_ref()
            .and_then(|drag| drag.projection.as_ref())
            .map(|_| self.drop_label())
    }

    pub(super) fn root_receives(&self) -> bool {
        self.tree_drag
            .active
            .as_ref()
            .and_then(|drag| drag.projection.as_ref())
            .is_some_and(|p| p.inside && p.destination.parent.is_none())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tree_projection(&self) -> Option<&DropProjection> {
        self.tree_drag
            .active
            .as_ref()
            .and_then(|drag| drag.projection.as_ref())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tree_scroll_offset(&self) -> Option<Point<Pixels>> {
        self.tree_drag
            .active
            .as_ref()
            .map(|drag| drag.scroll.offset())
    }

    pub(super) fn insertion_line(&self) -> Option<(usize, usize)> {
        self.tree_drag.active.as_ref()?.line
    }

    pub(super) fn drag_source(&self, row: &ConnectionListRow) -> bool {
        self.tree_drag.active.as_ref().is_some_and(|drag| {
            row.tree_key()
                .is_some_and(|key| drag.excluded.contains(&key))
        })
    }

    pub(super) fn pending_rows(&self) -> Option<&[ConnectionListRow]> {
        self.tree_drag.pending_rows.as_deref()
    }

    pub fn finish_tree_move(&mut self, success: bool, cx: &mut Context<Self>) {
        self.tree_drag.busy = false;
        self.tree_drag.pending_rows = None;
        let opened = std::mem::take(&mut self.tree_drag.pending_opened);
        let mut keep = HashSet::new();
        if success && let Some(snapshot) = self.snapshot() {
            let mut parent = self.tree_drag.pending_parent.as_deref();
            while let Some(id) = parent {
                if !keep.insert(id.to_owned()) {
                    break;
                }
                parent = snapshot
                    .tree_nodes
                    .iter()
                    .find(|n| n.key.kind == NodeKind::Group && n.key.id == id)
                    .and_then(|n| n.parent.as_deref());
            }
        }
        self.tree_drag.pending_parent = None;
        if !opened.is_empty() {
            self.dispatch(A::RestoreExpandedGroups { opened, keep }, None, cx);
        }
        cx.notify();
    }
    pub(super) fn drop_label(&self) -> String {
        let Some(drag) = &self.tree_drag.active else {
            return String::new();
        };
        let mut parent = drag
            .projection
            .as_ref()
            .and_then(|p| p.destination.parent.as_deref());
        let mut names = Vec::new();
        let mut seen = HashSet::new();
        while let Some(id) = parent {
            if !seen.insert(id) {
                break;
            }
            let Some(node) = drag
                .expected
                .iter()
                .find(|n| n.key.kind == NodeKind::Group && n.key.id == id)
            else {
                break;
            };
            names.push(node.name.as_str());
            parent = node.parent.as_deref();
        }
        names.reverse();
        if names.is_empty() {
            nyaterm_i18n::t!("savedConnections.dropRoot").to_string()
        } else {
            names.join(" / ")
        }
    }

    pub(super) fn drag_receives(&self, row: &ConnectionListRow) -> bool {
        let Some(drag) = &self.tree_drag.active else {
            return false;
        };
        drag.projection.as_ref().is_some_and(|p| {
            p.inside
                && row.tree_key().is_some_and(|key| {
                    key.kind == NodeKind::Group && Some(&key.id) == p.destination.parent.as_ref()
                })
        })
    }

    pub(super) fn arm_tree_drag(
        &mut self,
        payload: &ConnectionDragPayload,
        pointer: Point<Pixels>,
        bounds: Bounds<Pixels>,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) {
        if self.tree_drag.busy {
            return;
        }
        if self.tree_drag.active.is_none() {
            if !bounds.contains(&pointer) {
                return;
            }
            let Some(snapshot) = self.snapshot() else {
                return;
            };
            if snapshot.group_editor.is_some() {
                return;
            }
            let source = NodeId {
                kind: match payload.kind {
                    ConnectionDragKind::Connection => NodeKind::Connection,
                    ConnectionDragKind::Group => NodeKind::Group,
                },
                id: payload.id.clone(),
            };
            let Some(source_row) = snapshot
                .rows
                .iter()
                .find(|r| r.tree_key().as_ref() == Some(&source))
            else {
                return;
            };
            if !snapshot.tree_nodes.iter().any(|n| n.key == source) {
                return;
            }
            let mut excluded = HashSet::from([source.clone()]);
            loop {
                let before = excluded.len();
                for node in &snapshot.tree_nodes {
                    if node.parent.as_ref().is_some_and(|id| {
                        excluded.contains(&NodeId {
                            kind: NodeKind::Group,
                            id: id.clone(),
                        })
                    }) {
                        excluded.insert(node.key.clone());
                    }
                }
                if excluded.len() == before {
                    break;
                }
            }
            self.tree_drag.active = Some(Session {
                source,
                expected: snapshot.tree_nodes.clone(),
                excluded,
                start_x: pointer.x,
                initial_depth: source_row.depth(),
                pointer,
                bounds,
                scroll: scroll.clone(),
                projection: None,
                hover: None,
                opened: HashSet::new(),
                reorder: snapshot.search_is_empty
                    && snapshot.sort_mode == ConnectionSortMode::Default,
                root_bounds: None,
                offset: scroll.offset().y,
                rows: Arc::default(),
                visible: Vec::new(),
                indices: Vec::new(),
                line: None,
            });
        }
        self.start_tree_drag_clock(cx);
        cx.notify();
    }

    pub(super) fn move_tree_drag(
        &mut self,
        payload: &ConnectionDragPayload,
        pointer: Point<Pixels>,
        bounds: Bounds<Pixels>,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) {
        if self.tree_drag.busy {
            return;
        }
        if self.tree_drag.active.is_none() {
            self.arm_tree_drag(payload, pointer, bounds, scroll.clone(), cx);
        }
        if let Some(drag) = &mut self.tree_drag.active {
            drag.pointer = pointer;
            drag.bounds = bounds;
            drag.scroll = scroll;
        }
        self.project_tree_drag();
        self.start_tree_drag_clock(cx);
        cx.notify();
    }

    pub(super) fn set_root_bounds(&mut self, bounds: Bounds<Pixels>, pointer: Point<Pixels>) {
        if let Some(drag) = &mut self.tree_drag.active {
            drag.root_bounds = Some(bounds);
            if bounds.contains(&pointer) {
                drag.pointer = pointer;
                self.project_tree_drag();
            }
        }
    }

    fn project_tree_drag(&mut self) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(drag) = &mut self.tree_drag.active else {
            return;
        };
        drag.offset = drag.scroll.offset().y;

        drag.line = None;
        let root = drag.root_bounds.is_some_and(|b| b.contains(&drag.pointer));
        let reorder = snapshot.search_is_empty && snapshot.sort_mode == ConnectionSortMode::Default;
        if snapshot.tree_nodes != drag.expected
            || reorder != drag.reorder
            || snapshot.group_editor.is_some()
            || (!root && !drag.bounds.contains(&drag.pointer))
        {
            drag.projection = None;
            drag.hover = None;
            return;
        }
        // The source subtree stays in the layout. Only eligible rows participate
        // in placement, so moving the insertion line never moves the hit boxes.
        let y = f32::from(drag.pointer.y - drag.bounds.top() - drag.offset)
            / snapshot.chrome.metrics.connection_row_height();
        let desired = (drag.initial_depth as i32
            + (f32::from(drag.pointer.x - drag.start_x) / 16.).round() as i32)
            .max(0) as usize;
        if !Arc::ptr_eq(&drag.rows, &snapshot.rows) {
            drag.rows = snapshot.rows.clone();
            drag.visible.clear();
            drag.indices.clear();
            for (i, row) in drag.rows.iter().enumerate() {
                let Some(key) = row.tree_key() else { continue };
                if !drag.excluded.contains(&key) {
                    drag.indices.push(i);
                    drag.visible.push(VisibleNode {
                        key,
                        depth: row.depth(),
                    });
                }
            }
        }
        let hit = drag
            .indices
            .binary_search(&(y.floor() as usize))
            .ok()
            .map(|i| i as f32 + y.fract());
        let projection = if root || y >= drag.rows.len() as f32 {
            Some(DropProjection {
                destination: Destination {
                    parent: None,
                    before: None,
                },
                index: drag.visible.len(),
                depth: 0,
                inside: true,
            })
        } else {
            hit.and_then(|y| {
                project_drop(
                    &drag.expected,
                    &drag.visible,
                    y,
                    desired,
                    None,
                    drag.reorder,
                )
            })
        };
        drag.projection = projection.filter(|p| {
            if drag.projection.as_ref() == Some(p) {
                return true;
            }
            let request = MoveRequest {
                source: drag.source.clone(),
                destination: p.destination.clone(),
                expected: drag.expected.clone(),
            };
            plan_move(&drag.expected, &request).is_ok()
        });
        if let Some(p) = &drag.projection
            && !p.inside
        {
            drag.line = Some((
                drag.indices
                    .get(p.index)
                    .copied()
                    .unwrap_or(drag.rows.len()),
                p.depth,
            ));
        }
        let hover = drag
            .projection
            .as_ref()
            .filter(|p| p.inside)
            .and_then(|p| p.destination.parent.clone());
        if drag.hover.as_ref().map(|h| &h.0) != hover.as_ref() {
            drag.hover = hover.map(|id| (id, Instant::now()));
        }
    }

    fn start_tree_drag_clock(&mut self, cx: &mut Context<Self>) {
        if self.tree_drag.ticking {
            return;
        }
        self.tree_drag.ticking = true;
        cx.spawn(async move |panel, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let Ok(keep) = panel.update(cx, |panel, cx| {
                    if !cx.has_active_drag() {
                        panel.cancel_tree_drag(cx);
                    }
                    if panel.tree_drag.active.is_none() {
                        panel.tree_drag.ticking = false;
                        return false;
                    }
                    panel.tick_tree_drag(cx);
                    true
                }) else {
                    break;
                };
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    fn tick_tree_drag(&mut self, cx: &mut Context<Self>) {
        let expanded = self
            .snapshot()
            .map(|s| s.expanded_groups.clone())
            .unwrap_or_default();
        let Some(drag) = &mut self.tree_drag.active else {
            return;
        };
        let mut offset = drag.scroll.offset();
        if drag.bounds.contains(&drag.pointer) {
            let speed = edge_speed(
                f32::from(drag.pointer.y - drag.bounds.top()),
                f32::from(drag.bounds.size.height),
            );
            let next = (offset.y + px(speed * 0.016)).clamp(-drag.scroll.max_offset().y, px(0.));
            if next != offset.y {
                offset.y = next;
                drag.scroll.set_offset(offset);
            }
        }
        if offset.y != drag.offset
            || self
                .snapshot
                .as_ref()
                .is_some_and(|s| !Arc::ptr_eq(&s.rows, &drag.rows))
        {
            drag.hover = None;
            self.project_tree_drag();
            cx.notify();
        } else if let Some((id, started)) = &drag.hover
            && started.elapsed() >= Duration::from_millis(450)
            && !expanded.contains(id)
            && drag.opened.insert(id.clone())
        {
            let id = id.clone();
            self.dispatch(A::ExpandGroup(id), None, cx);
        }
    }

    pub(super) fn cancel_tree_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.tree_drag.active.take() {
            self.dispatch(
                A::RestoreExpandedGroups {
                    opened: drag.opened,
                    keep: HashSet::new(),
                },
                None,
                cx,
            );
            cx.notify();
        }
    }

    pub(super) fn release_tree_drag(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        // Never commit a different destination if scrolling or a snapshot
        // changed between the last preview and mouse-up.
        let preview = self
            .tree_drag
            .active
            .as_ref()
            .and_then(|drag| drag.projection.clone());
        if let Some(drag) = &mut self.tree_drag.active {
            drag.pointer = pointer;
        }
        self.project_tree_drag();
        let Some(drag) = &self.tree_drag.active else {
            return;
        };
        let Some(projection) = drag
            .projection
            .as_ref()
            .filter(|p| Some(*p) == preview.as_ref())
        else {
            self.cancel_tree_drag(cx);
            return;
        };
        let request = MoveRequest {
            source: drag.source.clone(),
            destination: projection.destination.clone(),
            expected: drag.expected.clone(),
        };
        let Ok(changes) = plan_move(&request.expected, &request) else {
            self.cancel_tree_drag(cx);
            return;
        };
        if changes.is_empty() {
            self.cancel_tree_drag(cx);
            return;
        }
        // Project through the normal list builder so subtree depths, empty groups,
        // search and name sorting agree with the eventual persisted snapshot.
        let snapshot = self.snapshot().expect("drag requires a snapshot");
        let mut nodes = request.expected.clone();
        for change in changes {
            if let Some(node) = nodes.iter_mut().find(|node| node.key == change.key) {
                *node = change;
            }
        }
        let groups: Vec<_> = nodes
            .iter()
            .filter(|n| n.key.kind == NodeKind::Group)
            .map(|n| nyaterm_core::Group {
                id: n.key.id.clone(),
                name: n.name.clone(),
                parent_id: n.parent.clone(),
                sort_order: n.sort_order,
                tree_order: n.tree_order,
                ..Default::default()
            })
            .collect();
        let connections: Vec<_> = nodes
            .iter()
            .filter(|n| n.key.kind == NodeKind::Connection)
            .filter_map(|n| {
                let mut connection = snapshot.connection(&n.key.id)?.clone();
                connection.group_id = n.parent.clone();
                connection.sort_order = n.sort_order;
                connection.tree_order = n.tree_order;
                Some(connection)
            })
            .collect();
        let query = snapshot.search_field.read(cx).value(cx);
        let sections = connection_sections(&connections, &groups, &query, snapshot.sort_mode);
        let mut expanded = snapshot.expanded_groups.as_ref().clone();
        if let Some(parent) = &request.destination.parent {
            expanded.insert(parent.clone());
        }
        let rows = flatten_connection_rows(&sections, &expanded, None);
        self.tree_drag.pending_rows = Some(if drag.reorder {
            apply_mixed_order(rows, &nodes)
        } else {
            rows
        });
        self.tree_drag.pending_parent = request.destination.parent.clone();
        if let Some(drag) = self.tree_drag.active.take() {
            self.tree_drag.pending_opened = drag.opened;
        }
        self.tree_drag.busy = true;
        let panel = cx.weak_entity();
        self.dispatch(A::MoveTree { request, panel }, None, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::edge_speed;

    #[test]
    fn edge_scroll_accelerates_symmetrically_and_leaves_a_safe_center() {
        assert_eq!(edge_speed(0., 400.), 1800.);
        assert_eq!(edge_speed(28., 400.), 450.);
        assert_eq!(edge_speed(372., 400.), -450.);
        assert_eq!(edge_speed(60., 400.), 0.);
        assert_eq!(edge_speed(30., 60.), 0.);
        assert_eq!(edge_speed(-1., 400.), 0.);
    }
}
