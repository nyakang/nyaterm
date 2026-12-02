//! Layout-derived paths. These describe positions, never session identity.
use super::pane::{WorkspacePaneNode, WorkspaceSplitDirection};
use super::tabs::TerminalWindowNode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutSide {
    Left,
    Right,
    Top,
    Bottom,
}

fn sides(direction: WorkspaceSplitDirection) -> [LayoutSide; 2] {
    match direction {
        WorkspaceSplitDirection::Vertical => [LayoutSide::Left, LayoutSide::Right],
        WorkspaceSplitDirection::Horizontal => [LayoutSide::Top, LayoutSide::Bottom],
    }
}

pub fn tab_group_paths(root: &TerminalWindowNode) -> Vec<(String, Vec<LayoutSide>)> {
    fn visit(
        node: &TerminalWindowNode,
        path: &mut Vec<LayoutSide>,
        out: &mut Vec<(String, Vec<LayoutSide>)>,
    ) {
        match node {
            TerminalWindowNode::Leaf { id, .. } => out.push((id.clone(), path.clone())),
            TerminalWindowNode::Split {
                direction,
                first,
                second,
                ..
            } => {
                for (node, side) in [first, second].into_iter().zip(sides(*direction)) {
                    path.push(side);
                    visit(node, path, out);
                    path.pop();
                }
            }
        }
    }
    let mut out = Vec::new();
    visit(root, &mut Vec::new(), &mut out);
    out
}

pub fn pane_paths(root: &WorkspacePaneNode) -> Vec<(String, Vec<LayoutSide>)> {
    fn visit(
        node: &WorkspacePaneNode,
        path: &mut Vec<LayoutSide>,
        out: &mut Vec<(String, Vec<LayoutSide>)>,
    ) {
        match node {
            WorkspacePaneNode::Leaf { session_id } => out.push((session_id.clone(), path.clone())),
            WorkspacePaneNode::Split {
                direction,
                first,
                second,
                ..
            } => {
                for (node, side) in [first, second].into_iter().zip(sides(*direction)) {
                    path.push(side);
                    visit(node, path, out);
                    path.pop();
                }
            }
        }
    }
    let mut out = Vec::new();
    visit(root, &mut Vec::new(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::{LayoutSide, pane_paths, tab_group_paths};
    use crate::workspace_layout::pane::{WorkspacePaneNode, WorkspaceSplitDirection};
    use crate::workspace_layout::tabs::TerminalWindowNode;

    #[test]
    fn nested_paths_follow_layout_order_and_ignore_split_ratios() {
        let panes = WorkspacePaneNode::Split {
            id: "outer".into(),
            direction: WorkspaceSplitDirection::Vertical,
            ratio_percent: 30,
            first: Box::new(WorkspacePaneNode::leaf("a")),
            second: Box::new(WorkspacePaneNode::Split {
                id: "inner".into(),
                direction: WorkspaceSplitDirection::Horizontal,
                ratio_percent: 70,
                first: Box::new(WorkspacePaneNode::leaf("b")),
                second: Box::new(WorkspacePaneNode::leaf("c")),
            }),
        };
        let paths = pane_paths(&panes);
        assert_eq!(
            paths,
            vec![
                ("a".into(), vec![LayoutSide::Left]),
                ("b".into(), vec![LayoutSide::Right, LayoutSide::Top]),
                ("c".into(), vec![LayoutSide::Right, LayoutSide::Bottom])
            ]
        );
        let groups = TerminalWindowNode::from_panes(&panes);
        assert_eq!(
            tab_group_paths(&groups)
                .into_iter()
                .map(|(_, path)| path)
                .collect::<Vec<_>>(),
            paths.into_iter().map(|(_, path)| path).collect::<Vec<_>>()
        );
    }
}
