use nyaterm_core::{
    QuickCommand, QuickCommandCategory,
    quick_command_list::{
        QuickCommandSortMode, matching_quick_commands, ordered_quick_command_categories,
        sort_quick_commands,
    },
};
use std::collections::{HashMap, HashSet};

pub const PINNED_VIRTUAL_CATEGORY_ID: &str = "__pinned__";

#[derive(Debug)]
pub struct SidebarCategoryNode<'a> {
    pub id: String,
    pub label: String,
    pub depth: usize,
    pub count: usize,
    pub expanded: bool,
    pub commands: Vec<&'a QuickCommand>,
}

#[derive(Debug)]
pub struct SidebarTreeProjection<'a> {
    pub total_matched: usize,
    pub pinned: Option<SidebarCategoryNode<'a>>,
    pub categories: Vec<SidebarCategoryNode<'a>>,
    pub uncategorized: Option<SidebarCategoryNode<'a>>,
}

#[derive(Default)]
struct Group<'a> {
    count: usize,
    rows: Vec<&'a QuickCommand>,
}

impl<'a> Group<'a> {
    fn add(&mut self, command: &'a QuickCommand, expanded: bool) {
        self.count += 1;
        if expanded {
            self.rows.push(command);
        }
    }

    fn sorted(mut self, mode: QuickCommandSortMode) -> Vec<&'a QuickCommand> {
        sort_quick_commands(&mut self.rows, mode);
        self.rows
    }

    fn virtual_node(
        self,
        id: &str,
        label: String,
        expanded: bool,
        mode: QuickCommandSortMode,
    ) -> Option<SidebarCategoryNode<'a>> {
        (self.count > 0).then(|| SidebarCategoryNode {
            id: id.into(),
            label,
            depth: 0,
            count: self.count,
            expanded,
            commands: self.sorted(mode),
        })
    }
}

/// Builds the single-column Explorer tree projection for Sidebar mode.
///
/// Mirrors Saved Connections: categories default to collapsed unless listed in
/// `expanded_ids`. While `query` is non-empty, categories whose subtree contains
/// matches auto-expand and non-matching branches hide without mutating
/// `expanded_ids`; clearing `query` restores `expanded_ids` verbatim.
pub fn build_sidebar_tree_projection<'a>(
    commands: &'a [QuickCommand],
    categories: &[QuickCommandCategory],
    query: &str,
    sort_mode: QuickCommandSortMode,
    expanded_ids: &HashSet<String>,
    pinned_label: String,
    uncategorized_label: String,
) -> SidebarTreeProjection<'a> {
    let is_searching = !query.trim().is_empty();
    let ordered = ordered_quick_command_categories(categories);
    let mut groups: HashMap<&str, Group> = ordered
        .iter()
        .map(|(category, _)| (category.id.as_str(), Group::default()))
        .collect();
    let mut uncategorized = Group::default();
    let mut pinned = Group::default();
    let mut total_matched = 0;
    let expanded = |id: &str| is_searching || expanded_ids.contains(id);
    for (_, command) in matching_quick_commands(commands, categories, query, "all") {
        total_matched += 1;
        if command.pinned.unwrap_or_default() {
            pinned.add(command, expanded(PINNED_VIRTUAL_CATEGORY_ID));
        }
        if let Some(id) = command
            .category_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            && let Some(group) = groups.get_mut(id)
        {
            group.add(command, expanded(id));
        } else {
            uncategorized.add(command, expanded("uncategorized"));
        }
    }
    let pinned = pinned.virtual_node(
        PINNED_VIRTUAL_CATEGORY_ID,
        pinned_label,
        expanded(PINNED_VIRTUAL_CATEGORY_ID),
        sort_mode,
    );
    let uncategorized = uncategorized.virtual_node(
        "uncategorized",
        uncategorized_label,
        expanded("uncategorized"),
        sort_mode,
    );

    // Accumulate children into their parent once in reverse depth-first order.
    let mut subtree_counts = vec![0_usize; ordered.len()];
    let mut descendants = vec![0_usize; ordered.len() + 2];
    for (index, (category, depth)) in ordered.iter().copied().enumerate().rev() {
        let count =
            groups[category.id.as_str()].count + std::mem::take(&mut descendants[depth + 1]);
        subtree_counts[index] = count;
        descendants[depth] += count;
    }
    let mut category_nodes = Vec::new();
    let mut collapsed_ancestor_depth: Option<usize> = None;
    for (index, (category, depth)) in ordered.iter().copied().enumerate() {
        if let Some(collapsed_depth) = collapsed_ancestor_depth {
            if depth > collapsed_depth {
                continue;
            }
            collapsed_ancestor_depth = None;
        }
        let subtree_count = subtree_counts[index];
        if is_searching && subtree_count == 0 {
            continue;
        }
        let expanded = expanded(&category.id);
        if !expanded {
            collapsed_ancestor_depth = Some(depth);
        }
        let direct_commands = if expanded {
            groups
                .remove(category.id.as_str())
                .unwrap_or_default()
                .sorted(sort_mode)
        } else {
            Vec::new()
        };
        category_nodes.push(SidebarCategoryNode {
            id: category.id.clone(),
            label: category.name.clone(),
            depth,
            count: subtree_count,
            expanded,
            commands: direct_commands,
        });
    }

    SidebarTreeProjection {
        total_matched,
        pinned,
        categories: category_nodes,
        uncategorized,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nyaterm_core::{QuickCommand, QuickCommandCategory};

    use super::{PINNED_VIRTUAL_CATEGORY_ID, build_sidebar_tree_projection};
    use nyaterm_core::quick_command_list::QuickCommandSortMode;

    fn category(id: &str, name: &str, parent_id: Option<&str>, order: i32) -> QuickCommandCategory {
        QuickCommandCategory {
            id: id.to_string(),
            name: name.to_string(),
            parent_id: parent_id.map(ToOwned::to_owned),
            sort_order: order,
        }
    }

    fn command(
        id: &str,
        label: &str,
        script: &str,
        category_id: Option<&str>,
        pinned: bool,
    ) -> QuickCommand {
        QuickCommand {
            id: id.to_string(),
            label: label.to_string(),
            command: script.to_string(),
            shortcut: None,
            category_id: category_id.map(ToOwned::to_owned),
            description: None,
            color_tag: None,
            icon_tag: None,
            pinned: pinned.then_some(true),
            execution_mode: None,
            segmented_send: None,
            raw_send: None,
            normalize_newlines: None,
            source: None,
            risk_level: None,
            updated_at: None,
            created_at: None,
            use_count: None,
            sort_order: None,
            extra: Default::default(),
        }
    }

    #[test]
    fn default_projection_starts_collapsed_and_respects_expanded_ids() {
        let categories = vec![category("docker", "Docker", None, 0)];
        let commands = vec![
            command("c1", "列出镜像", "docker images", Some("docker"), true),
            command("c2", "磁盘 IO", "iostat -xz 1", None, false),
        ];

        // Fresh default (`expanded_ids` empty): every group starts collapsed like Saved Connections.
        let collapsed_default = build_sidebar_tree_projection(
            &commands,
            &categories,
            "",
            QuickCommandSortMode::Name,
            &HashSet::new(),
            "Pinned".to_string(),
            "Uncategorized".to_string(),
        );
        let pinned = collapsed_default.pinned.expect("pinned header present");
        assert!(!pinned.expanded);
        assert_eq!(pinned.count, 1);
        assert!(pinned.commands.is_empty());
        assert!(!collapsed_default.categories[0].expanded);
        assert_eq!(collapsed_default.categories[0].count, 1);
        assert!(collapsed_default.categories[0].commands.is_empty());
        let uncategorized = collapsed_default
            .uncategorized
            .expect("uncategorized header present");
        assert!(!uncategorized.expanded);
        assert_eq!(uncategorized.count, 1);
        assert!(uncategorized.commands.is_empty());

        // Expanding `__pinned__` and `docker` reveals their commands while keeping `uncategorized` collapsed.
        let expanded_ids =
            HashSet::from([PINNED_VIRTUAL_CATEGORY_ID.to_string(), "docker".to_string()]);
        let selective = build_sidebar_tree_projection(
            &commands,
            &categories,
            "",
            QuickCommandSortMode::Name,
            &expanded_ids,
            "Pinned".to_string(),
            "Uncategorized".to_string(),
        );
        let pinned = selective.pinned.expect("virtual pinned group");
        assert!(pinned.expanded);
        assert_eq!(pinned.commands[0].id, "c1");
        assert!(std::ptr::eq(pinned.commands[0], &commands[0]));
        assert!(std::ptr::eq(
            selective.categories[0].commands[0],
            &commands[0]
        ));
        assert!(selective.categories[0].expanded);
        assert_eq!(selective.categories[0].commands[0].id, "c1");
        assert!(!selective.uncategorized.expect("uncategorized").expanded);
    }

    #[test]
    fn collapsed_quick_command_groups_count_every_descendant_without_allocating_rows() {
        let categories = vec![
            category("a", "A", None, 0),
            category("b", "B", Some("a"), 0),
            category("c", "C", Some("b"), 0),
            category("d", "D", Some("a"), 1),
            category("e", "E", None, 1),
            category("f", "F", Some("e"), 0),
        ];
        let commands = (0..1000)
            .map(|i| {
                command(
                    &i.to_string(),
                    "test",
                    "echo",
                    Some(["c", "d", "f", "missing"][i % 4]),
                    true,
                )
            })
            .collect::<Vec<_>>();
        let build = |expanded: &HashSet<String>| {
            build_sidebar_tree_projection(
                &commands,
                &categories,
                "",
                QuickCommandSortMode::Name,
                expanded,
                "Pinned".into(),
                "Other".into(),
            )
        };
        let closed = build(&HashSet::new());
        assert_eq!(closed.total_matched, 1000);
        assert_eq!(
            closed
                .categories
                .iter()
                .map(|n| n.count)
                .collect::<Vec<_>>(),
            [500, 250]
        );
        assert_eq!(closed.pinned.as_ref().unwrap().count, 1000);
        assert_eq!(closed.uncategorized.as_ref().unwrap().count, 250);
        for group in closed
            .categories
            .iter()
            .chain(closed.pinned.iter())
            .chain(closed.uncategorized.iter())
        {
            assert_eq!(group.commands.capacity(), 0);
        }
        let open = build(&HashSet::from(["a".into(), "b".into(), "c".into()]));
        assert_eq!(
            open.categories.iter().map(|n| n.count).collect::<Vec<_>>(),
            [500, 250, 250, 250, 250]
        );
        assert_eq!(open.categories[2].commands.len(), 250);
        assert!(std::ptr::eq(open.categories[2].commands[0], &commands[0]));
    }

    #[test]
    fn virtual_pinned_group_appears_only_when_pinned_exists() {
        let categories = vec![category("docker", "Docker", None, 0)];
        let unpinned_only = vec![command(
            "c1",
            "列出镜像",
            "docker images",
            Some("docker"),
            false,
        )];
        let projected = build_sidebar_tree_projection(
            &unpinned_only,
            &categories,
            "",
            QuickCommandSortMode::Name,
            &HashSet::from(["docker".to_string()]),
            "Pinned".to_string(),
            "Uncategorized".to_string(),
        );
        assert!(projected.pinned.is_none());
        assert_eq!(projected.categories.len(), 1);
        assert_eq!(projected.categories[0].commands.len(), 1);
    }

    #[test]
    fn search_expands_matching_branches_and_clearing_search_restores_expanded_state() {
        let categories = vec![
            category("docker", "Docker", None, 0),
            category("docker-compose", "Compose", Some("docker"), 0),
            category("k8s", "Kubernetes", None, 1),
        ];
        let commands = vec![
            command(
                "c1",
                "重启服务",
                "docker compose restart",
                Some("docker-compose"),
                false,
            ),
            command("c2", "查看 Pod", "kubectl get pods", Some("k8s"), false),
        ];
        // User left only `k8s` expanded and `docker` collapsed.
        let expanded = HashSet::from(["k8s".to_string()]);

        let idle = build_sidebar_tree_projection(
            &commands,
            &categories,
            "",
            QuickCommandSortMode::Name,
            &expanded,
            "Pinned".to_string(),
            "Uncategorized".to_string(),
        );
        // `docker` is collapsed, so its child `docker-compose` is hidden, while `k8s` is expanded.
        assert_eq!(idle.categories.len(), 2);
        assert_eq!(idle.categories[0].id, "docker");
        assert!(!idle.categories[0].expanded);
        assert_eq!(idle.categories[0].count, 1);
        assert_eq!(idle.categories[1].id, "k8s");
        assert!(idle.categories[1].expanded);
        assert_eq!(idle.categories[1].commands.len(), 1);

        // Searching "compose": expands Docker -> Compose and hides non-matching Kubernetes,
        // without mutating `expanded`.
        let searching = build_sidebar_tree_projection(
            &commands,
            &categories,
            "compose",
            QuickCommandSortMode::Name,
            &expanded,
            "Pinned".to_string(),
            "Uncategorized".to_string(),
        );
        assert_eq!(searching.categories.len(), 2);
        assert_eq!(searching.categories[0].id, "docker");
        assert!(searching.categories[0].expanded);
        assert_eq!(searching.categories[1].id, "docker-compose");
        assert!(searching.categories[1].expanded);
        assert_eq!(searching.categories[1].commands.len(), 1);

        // Exiting search restores `docker` collapsed and `k8s` expanded.
        let restored = build_sidebar_tree_projection(
            &commands,
            &categories,
            "",
            QuickCommandSortMode::Name,
            &expanded,
            "Pinned".to_string(),
            "Uncategorized".to_string(),
        );
        assert_eq!(restored.categories.len(), 2);
        assert!(!restored.categories[0].expanded);
        assert!(restored.categories[1].expanded);
    }
}
