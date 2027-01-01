use crate::{QuickCommand, QuickCommandCategory, quick_command_category_sibling_order};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCommandSortMode {
    Usage,
    Name,
    Created,
    Custom,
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

/// Return catalog positions so a virtualized view can retain its existing
/// immutable catalog and look up only the rows that enter the viewport.
pub fn filtered_quick_command_indices(
    commands: &[QuickCommand],
    categories: &[QuickCommandCategory],
    query: &str,
    selected_category: &str,
    sort_mode: QuickCommandSortMode,
) -> Vec<usize> {
    let mut indices = matching_quick_commands(commands, categories, query, selected_category)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    indices.sort_by(|&left, &right| compare_commands(&commands[left], &commands[right], sort_mode));
    indices
}

/// Count matches or group them before sorting, without copying scripts.
pub fn matching_quick_commands<'a>(
    commands: &'a [QuickCommand],
    categories: &[QuickCommandCategory],
    query: &str,
    selected_category: &str,
) -> impl Iterator<Item = (usize, &'a QuickCommand)> {
    let query = query.trim().to_lowercase();
    // Resolve category names once per query. Preserve the first occurrence
    // for legacy catalogs with duplicate IDs.
    let mut labels = std::collections::HashMap::new();
    if !query.is_empty() {
        for category in categories {
            labels
                .entry(category.id.as_str())
                .or_insert_with(|| category.name.to_lowercase().contains(&query));
        }
    }
    commands
        .iter()
        .enumerate()
        .filter(move |(_, command)| match selected_category {
            "all" => true,
            "uncategorized" => command
                .category_id
                .as_deref()
                .unwrap_or_default()
                .trim()
                .is_empty(),
            category_id => command.category_id.as_deref() == Some(category_id),
        })
        .filter(move |(_, command)| {
            query.is_empty()
                || command
                    .category_id
                    .as_deref()
                    .is_some_and(|id| labels.get(id) == Some(&true))
                || command.label.to_lowercase().contains(&query)
                || command.command.to_lowercase().contains(&query)
                || command
                    .description
                    .as_ref()
                    .is_some_and(|text| text.to_lowercase().contains(&query))
        })
}

pub fn sort_quick_commands(commands: &mut [&QuickCommand], sort_mode: QuickCommandSortMode) {
    commands.sort_by(|left, right| compare_commands(left, right, sort_mode));
}

fn compare_commands(
    left: &QuickCommand,
    right: &QuickCommand,
    sort_mode: QuickCommandSortMode,
) -> std::cmp::Ordering {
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
            QuickCommandSortMode::Name => std::cmp::Ordering::Equal,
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
}

#[cfg(test)]
mod tests {
    use super::{
        QuickCommandSortMode, filtered_quick_command_indices, ordered_quick_command_categories,
    };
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
        let rows = filtered_quick_command_indices(
            &commands,
            &categories,
            "  MAINT  ",
            "all",
            QuickCommandSortMode::Usage,
        );
        assert_eq!(
            rows.iter()
                .map(|&i| commands[i].id.as_str())
                .collect::<Vec<_>>(),
            ["two", "one"]
        );
        let uncategorized = filtered_quick_command_indices(
            &commands,
            &categories,
            "",
            "uncategorized",
            QuickCommandSortMode::Name,
        );
        assert_eq!(uncategorized, [2]);
        assert_eq!(commands[uncategorized[0]], commands[2]);
    }

    #[test]
    fn quick_command_sort_preserves_ties_and_pinned_order_for_all_modes() {
        let commands: Vec<QuickCommand> = serde_json::from_value(json!([
            {"id":"a","label":"Z","command":"hello","use_count":3,"created_at":8,"sort_order":1},
            {"id":"b","label":"A","command":"world","created_at":2,"sort_order":5},
            {"id":"c","label":"a","command":"hello","created_at":2,"sort_order":5},
            {"id":"p","label":"Z","command":"world","pinned":true}
        ]))
        .unwrap();
        for (mode, expected) in [
            (QuickCommandSortMode::Usage, [3, 0, 1, 2]),
            (QuickCommandSortMode::Name, [3, 1, 2, 0]),
            (QuickCommandSortMode::Created, [3, 1, 2, 0]),
            (QuickCommandSortMode::Custom, [3, 0, 1, 2]),
        ] {
            assert_eq!(
                filtered_quick_command_indices(&commands, &[], "", "all", mode),
                expected
            );
            let mut refs = commands.iter().collect::<Vec<_>>();
            super::sort_quick_commands(&mut refs, mode);
            assert_eq!(refs, expected.map(|i| &commands[i]));
        }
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
