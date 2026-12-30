use crate::{QuickCommand, QuickCommandCategory, quick_command_category_sibling_order};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCommandSortMode {
    Usage,
    Name,
    Created,
    Custom,
}

pub fn quick_command_category_label(
    categories: &[QuickCommandCategory],
    command: &QuickCommand,
) -> String {
    command
        .category_id
        .as_deref()
        .and_then(|id| categories.iter().find(|category| category.id == id))
        .map(|category| category.name.clone())
        .unwrap_or_default()
}

/// Depth-first sidebar order. Sibling order comes from
/// `quick_command_category_sibling_order`, which the group menu's move up/down
/// also uses, so "the row above" and "move up" cannot disagree.
pub fn ordered_quick_command_categories(
    categories: &[QuickCommandCategory],
) -> Vec<(&QuickCommandCategory, usize)> {
    fn visit<'a>(
        parent_id: Option<&str>,
        depth: usize,
        categories: &'a [QuickCommandCategory],
        visited: &mut std::collections::BTreeSet<String>,
        output: &mut Vec<(&'a QuickCommandCategory, usize)>,
    ) {
        for category in quick_command_category_sibling_order(categories, parent_id) {
            if visited.insert(category.id.clone()) {
                output.push((category, depth));
                visit(
                    Some(&category.id),
                    depth.saturating_add(1),
                    categories,
                    visited,
                    output,
                );
            }
        }
    }

    let mut visited = std::collections::BTreeSet::new();
    let mut output = Vec::with_capacity(categories.len());
    // Roots are `parent_id: None` plus rows whose parent no longer exists, which
    // the sibling-order helper already folds together.
    visit(None, 0, categories, &mut visited, &mut output);
    // A parent cycle leaves rows unreachable from any root; surface them flat
    // rather than dropping them from the sidebar.
    let mut remaining = categories
        .iter()
        .filter(|item| !visited.contains(&item.id))
        .collect::<Vec<_>>();
    remaining.sort_by(|left, right| {
        left.sort_order
            .cmp(&right.sort_order)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.id.cmp(&right.id))
    });
    for category in remaining {
        if visited.insert(category.id.clone()) {
            output.push((category, 0));
            visit(Some(&category.id), 1, categories, &mut visited, &mut output);
        }
    }
    output
}

pub fn filtered_quick_commands(
    commands: &[QuickCommand],
    categories: &[QuickCommandCategory],
    query: &str,
    selected_category: &str,
    sort_mode: QuickCommandSortMode,
) -> Vec<QuickCommand> {
    let query = query.trim().to_lowercase();
    let mut filtered = commands
        .iter()
        .filter(|command| match selected_category {
            "all" => true,
            "uncategorized" => command
                .category_id
                .as_deref()
                .unwrap_or_default()
                .trim()
                .is_empty(),
            category_id => command.category_id.as_deref() == Some(category_id),
        })
        .filter(|command| {
            if query.is_empty() {
                return true;
            }
            let category = quick_command_category_label(categories, command);
            command.label.to_lowercase().contains(&query)
                || command.command.to_lowercase().contains(&query)
                || command
                    .description
                    .as_deref()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(&query)
                || category.to_lowercase().contains(&query)
        })
        .cloned()
        .collect::<Vec<_>>();

    filtered.sort_by(|left, right| {
        right
            .pinned
            .unwrap_or_default()
            .cmp(&left.pinned.unwrap_or_default())
            .then_with(|| match sort_mode {
                QuickCommandSortMode::Usage => right
                    .use_count
                    .unwrap_or_default()
                    .cmp(&left.use_count.unwrap_or_default())
                    .then_with(|| {
                        right
                            .updated_at
                            .unwrap_or_default()
                            .cmp(&left.updated_at.unwrap_or_default())
                    }),
                QuickCommandSortMode::Name => {
                    left.label.to_lowercase().cmp(&right.label.to_lowercase())
                }
                QuickCommandSortMode::Created => left
                    .created_at
                    .or(left.updated_at)
                    .unwrap_or(u64::MAX)
                    .cmp(&right.created_at.or(right.updated_at).unwrap_or(u64::MAX)),
                QuickCommandSortMode::Custom => left
                    .sort_order
                    .unwrap_or(i32::MAX)
                    .cmp(&right.sort_order.unwrap_or(i32::MAX))
                    .then_with(|| {
                        left.created_at
                            .or(left.updated_at)
                            .unwrap_or(u64::MAX)
                            .cmp(&right.created_at.or(right.updated_at).unwrap_or(u64::MAX))
                    }),
            })
            .then_with(|| left.label.to_lowercase().cmp(&right.label.to_lowercase()))
    });
    filtered
}

#[cfg(test)]
mod tests {
    use super::{QuickCommandSortMode, filtered_quick_commands, ordered_quick_command_categories};
    use crate::{QuickCommand, QuickCommandCategory};
    use serde_json::json;

    #[test]
    fn pinned_commands_precede_usage_and_categories_are_searchable() {
        let categories: Vec<QuickCommandCategory> = serde_json::from_value(json!([
            {"id":"group","name":"Maintenance"}
        ]))
        .unwrap();
        let commands: Vec<QuickCommand> = serde_json::from_value(json!([
            {"id":"one","label":"One","command":"one","category_id":"group","use_count":50},
            {"id":"two","label":"Two","command":"two","category_id":"group","pinned":true},
            {"id":"three","label":"Three","command":"three","pinned":true}
        ]))
        .unwrap();
        let rows = filtered_quick_commands(
            &commands,
            &categories,
            "  MAINT  ",
            "all",
            QuickCommandSortMode::Usage,
        );
        assert_eq!(
            rows.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["two", "one"]
        );
        let uncategorized = filtered_quick_commands(
            &commands,
            &categories,
            "",
            "uncategorized",
            QuickCommandSortMode::Name,
        );
        assert_eq!(uncategorized, [commands[2].clone()]);
    }

    #[test]
    fn cyclic_categories_and_orphans_remain_visible_once() {
        let categories: Vec<QuickCommandCategory> = serde_json::from_value(json!([
            {"id":"a","name":"A","parent_id":"b"},
            {"id":"b","name":"B","parent_id":"a"},
            {"id":"c","name":"C","parent_id":"missing"}
        ]))
        .unwrap();
        let rows = ordered_quick_command_categories(&categories);
        assert_eq!(
            rows.iter()
                .map(|(c, d)| (c.id.as_str(), *d))
                .collect::<Vec<_>>(),
            [("c", 0), ("a", 0), ("b", 1)]
        );
    }
}
