use nyaterm_core::{
    QuickCommand, QuickCommandCategory,
    quick_command_list::{
        QuickCommandSortMode, filtered_quick_commands, ordered_quick_command_categories,
    },
};
use std::collections::{HashMap, HashSet};

pub const PINNED_VIRTUAL_CATEGORY_ID: &str = "__pinned__";

#[derive(Debug)]
pub struct SidebarCategoryNode {
    pub id: String,
    pub label: String,
    pub depth: usize,
    pub count: usize,
    pub expanded: bool,
    pub commands: Vec<QuickCommand>,
}

#[derive(Debug)]
pub struct SidebarTreeProjection {
    pub total_matched: usize,
    pub pinned: Option<SidebarCategoryNode>,
    pub categories: Vec<SidebarCategoryNode>,
    pub uncategorized: Option<SidebarCategoryNode>,
}

/// Builds the single-column Explorer tree projection for Sidebar mode.
///
/// Mirrors Saved Connections: categories default to collapsed unless listed in
/// `expanded_ids`. While `query` is non-empty, categories whose subtree contains
/// matches auto-expand and non-matching branches hide without mutating
/// `expanded_ids`; clearing `query` restores `expanded_ids` verbatim.
pub fn build_sidebar_tree_projection(
    commands: &[QuickCommand],
    categories: &[QuickCommandCategory],
    query: &str,
    sort_mode: QuickCommandSortMode,
    expanded_ids: &HashSet<String>,
    pinned_label: String,
    uncategorized_label: String,
) -> SidebarTreeProjection {
    let is_searching = !query.trim().is_empty();
    let matched_all = filtered_quick_commands(commands, categories, query, "all", sort_mode);
    let total_matched = matched_all.len();

    let pinned_commands: Vec<QuickCommand> = matched_all
        .iter()
        .filter(|cmd| cmd.pinned.unwrap_or_default())
        .cloned()
        .collect();
    let pinned = (!pinned_commands.is_empty()).then(|| {
        let expanded = is_searching || expanded_ids.contains(PINNED_VIRTUAL_CATEGORY_ID);
        let count = pinned_commands.len();
        SidebarCategoryNode {
            id: PINNED_VIRTUAL_CATEGORY_ID.to_string(),
            label: pinned_label,
            depth: 0,
            count,
            expanded,
            commands: if expanded {
                pinned_commands
            } else {
                Vec::new()
            },
        }
    });

    let ordered = ordered_quick_command_categories(categories);
    let known_category_ids: HashSet<&str> =
        ordered.iter().map(|(cat, _)| cat.id.as_str()).collect();

    let mut direct_by_category: HashMap<&str, Vec<QuickCommand>> = HashMap::new();
    let mut uncategorized_commands = Vec::new();
    for command in &matched_all {
        match command
            .category_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty() && known_category_ids.contains(id))
        {
            Some(category_id) => {
                direct_by_category
                    .entry(category_id)
                    .or_default()
                    .push(command.clone());
            }
            None => uncategorized_commands.push(command.clone()),
        }
    }

    // Subtree counts: in depth-first order, a node's subtree is the contiguous
    // run of following entries with strictly greater depth.
    let mut subtree_counts = vec![0_usize; ordered.len()];
    for index in 0..ordered.len() {
        let (category, base_depth) = ordered[index];
        let mut count = direct_by_category
            .get(category.id.as_str())
            .map_or(0, Vec::len);
        for (child, child_depth) in ordered.iter().skip(index + 1) {
            if *child_depth <= base_depth {
                break;
            }
            count += direct_by_category
                .get(child.id.as_str())
                .map_or(0, Vec::len);
        }
        subtree_counts[index] = count;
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
        let expanded = is_searching || expanded_ids.contains(&category.id);
        if !expanded {
            collapsed_ancestor_depth = Some(depth);
        }
        let direct_commands = if expanded {
            direct_by_category
                .remove(category.id.as_str())
                .unwrap_or_default()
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

    let uncategorized = (!uncategorized_commands.is_empty()).then(|| {
        let expanded = is_searching || expanded_ids.contains("uncategorized");
        let count = uncategorized_commands.len();
        SidebarCategoryNode {
            id: "uncategorized".to_string(),
            label: uncategorized_label,
            depth: 0,
            count,
            expanded,
            commands: if expanded {
                uncategorized_commands
            } else {
                Vec::new()
            },
        }
    });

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
        assert!(selective.categories[0].expanded);
        assert_eq!(selective.categories[0].commands[0].id, "c1");
        assert!(!selective.uncategorized.expect("uncategorized").expanded);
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
