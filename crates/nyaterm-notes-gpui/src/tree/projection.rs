use super::NoteTreeRow;
use nyaterm_core::{NoteFolder, NoteNodeKind, NoteSummary};
use std::collections::{HashMap, HashSet};

pub fn visible_note_rows(
    folders: &[NoteFolder],
    notes: &[NoteSummary],
    expanded: &HashSet<String>,
    search: &str,
) -> Vec<NoteTreeRow> {
    #[derive(Clone)]
    struct Item {
        id: String,
        kind: NoteNodeKind,
        parent_id: Option<String>,
        name: String,
        sort_order: i64,
    }

    let mut items = Vec::with_capacity(folders.len() + notes.len());
    items.extend(folders.iter().map(|folder| Item {
        id: folder.id.clone(),
        kind: NoteNodeKind::Folder,
        parent_id: folder.parent_id.clone(),
        name: folder.name.clone(),
        sort_order: folder.sort_order,
    }));
    items.extend(notes.iter().map(|note| Item {
        id: note.id.clone(),
        kind: NoteNodeKind::Note,
        parent_id: note.parent_id.clone(),
        name: note.title.clone(),
        sort_order: note.sort_order,
    }));
    let folder_parent = folders
        .iter()
        .map(|folder| (folder.id.as_str(), folder.parent_id.as_deref()))
        .collect::<HashMap<_, _>>();
    let keyword = search.trim().to_lowercase();
    let mut visible_ids = HashSet::new();
    if keyword.is_empty() {
        visible_ids.extend(items.iter().map(|item| item.id.clone()));
    } else {
        for item in &items {
            if !item.name.to_lowercase().contains(&keyword) {
                continue;
            }
            visible_ids.insert(item.id.clone());
            let mut current = item.parent_id.as_deref();
            let mut seen = HashSet::new();
            while let Some(parent) = current {
                if !seen.insert(parent) {
                    break;
                }
                visible_ids.insert(parent.to_string());
                current = folder_parent.get(parent).copied().flatten();
            }
        }
    }

    let mut children: HashMap<Option<String>, Vec<Item>> = HashMap::new();
    let folder_ids = folders
        .iter()
        .map(|folder| folder.id.as_str())
        .collect::<HashSet<_>>();
    for mut item in items {
        if !visible_ids.contains(&item.id) {
            continue;
        }
        if item
            .parent_id
            .as_deref()
            .is_some_and(|parent| !folder_ids.contains(parent))
        {
            item.parent_id = None;
        }
        children
            .entry(item.parent_id.clone())
            .or_default()
            .push(item);
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|left, right| {
            left.sort_order
                .cmp(&right.sort_order)
                .then_with(|| match (left.kind, right.kind) {
                    (NoteNodeKind::Folder, NoteNodeKind::Note) => std::cmp::Ordering::Less,
                    (NoteNodeKind::Note, NoteNodeKind::Folder) => std::cmp::Ordering::Greater,
                    _ => std::cmp::Ordering::Equal,
                })
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.id.cmp(&right.id))
        });
    }

    fn append_rows(
        parent: Option<String>,
        depth: usize,
        children: &HashMap<Option<String>, Vec<Item>>,
        expanded: &HashSet<String>,
        searching: bool,
        visited: &mut HashSet<String>,
        rows: &mut Vec<NoteTreeRow>,
    ) {
        let Some(items) = children.get(&parent) else {
            return;
        };
        for item in items {
            if !visited.insert(item.id.clone()) {
                continue;
            }
            let has_children = children.contains_key(&Some(item.id.clone()));
            let is_expanded =
                item.kind == NoteNodeKind::Folder && (searching || expanded.contains(&item.id));
            rows.push(NoteTreeRow {
                id: item.id.clone(),
                kind: item.kind,
                parent_id: item.parent_id.clone(),
                name: item.name.clone(),
                depth,
                expanded: is_expanded,
                has_children,
            });
            if is_expanded {
                append_rows(
                    Some(item.id.clone()),
                    depth + 1,
                    children,
                    expanded,
                    searching,
                    visited,
                    rows,
                );
            }
        }
    }

    let mut rows = Vec::new();
    append_rows(
        None,
        0,
        &children,
        expanded,
        !keyword.is_empty(),
        &mut HashSet::new(),
        &mut rows,
    );
    rows
}

#[cfg(test)]
mod tests {
    use super::visible_note_rows;
    use nyaterm_core::{NoteFolder, NoteSummary};
    use std::collections::{BTreeMap, HashSet};
    fn folder(id: &str, parent: Option<&str>, order: i64) -> NoteFolder {
        NoteFolder {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            name: id.into(),
            sort_order: order,
            created_at_ms: 1,
            updated_at_ms: 1,
            extra: BTreeMap::new(),
        }
    }

    fn note(id: &str, parent: Option<&str>, order: i64) -> NoteSummary {
        NoteSummary {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            sort_order: order,
            revision: 1,
            created_at_ms: 1,
            updated_at_ms: 1,
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn rows_sort_expand_and_keep_search_ancestors() {
        let folders = vec![folder("root", None, 1), folder("child", Some("root"), 0)];
        let notes = vec![note("match", Some("child"), 0), note("first", None, 0)];
        let collapsed = visible_note_rows(&folders, &notes, &HashSet::new(), "");
        assert_eq!(
            collapsed
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "root"]
        );
        let searched = visible_note_rows(&folders, &notes, &HashSet::new(), "match");
        assert_eq!(
            searched
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["root", "child", "match"]
        );
    }
}
