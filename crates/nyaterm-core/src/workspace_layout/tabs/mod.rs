use super::pane::{SmartSplitMode, WorkspacePaneNode, WorkspaceSplitDirection};

/// In-window multi-leaf tab groups (Tauri `TerminalWindowNode` / TabWindowsWorkspace).
/// Distinct from per-tab pane splits (`WorkspacePaneNode`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalWindowNode {
    Leaf {
        id: String,
        tab_ids: Vec<String>,
        active_tab_id: Option<String>,
    },
    Split {
        id: String,
        direction: WorkspaceSplitDirection,
        ratio_percent: u8,
        first: Box<TerminalWindowNode>,
        second: Box<TerminalWindowNode>,
    },
}

mod docking;
mod groups;
mod mutation;
mod persistence;
mod tree;

/// Edge drop zones for tab docking (Tauri SplitEdgeDirection).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabDockEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl TabDockEdge {
    pub fn direction(self) -> WorkspaceSplitDirection {
        match self {
            Self::Left | Self::Right => WorkspaceSplitDirection::Vertical,
            Self::Top | Self::Bottom => WorkspaceSplitDirection::Horizontal,
        }
    }

    pub fn first_is_dropped(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabDockZone {
    Center,
    Edge(TabDockEdge),
}

impl TabDockZone {
    // Fractions of the full width and height reserved for a center drop.
    const MERGE_RATIO: f32 = 0.20;
    const SOURCE_GROUP_RATIO: f32 = 0.01;

    /// Detect the target for a tab arriving from another group or window.
    pub fn detect(local_x: f32, local_y: f32, width: f32, height: f32) -> Self {
        Self::detect_with_center_ratio(local_x, local_y, width, height, Self::MERGE_RATIO)
    }

    /// Within the source group the center only needs a small buffer for pointer jitter.
    pub fn detect_in_source_group(local_x: f32, local_y: f32, width: f32, height: f32) -> Self {
        Self::detect_with_center_ratio(local_x, local_y, width, height, Self::SOURCE_GROUP_RATIO)
    }

    fn detect_with_center_ratio(
        local_x: f32,
        local_y: f32,
        width: f32,
        height: f32,
        center_ratio: f32,
    ) -> Self {
        if width <= 1.0 || height <= 1.0 {
            return Self::Center;
        }

        // Normalize to [-1, 1] so both diagonals reach the corners at any
        // aspect ratio. An invalid coordinate leaves the other axis usable.
        let offset = |position: f32, size: f32| {
            if position.is_finite() && size.is_finite() {
                (position - size * 0.5) / (size * 0.5)
            } else {
                0.0
            }
        };
        let dx = offset(local_x, width);
        let dy = offset(local_y, height);
        if dx.abs() <= center_ratio && dy.abs() <= center_ratio {
            return Self::Center;
        }

        let edge = if dx.abs() >= dy.abs() {
            if dx < 0.0 {
                TabDockEdge::Left
            } else {
                TabDockEdge::Right
            }
        } else if dy < 0.0 {
            TabDockEdge::Top
        } else {
            TabDockEdge::Bottom
        };
        Self::Edge(edge)
    }
}
