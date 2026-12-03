use std::collections::BTreeMap;

use serde_json::json;

use crate::models::quick_commands::QuickCommandCategory;
use crate::terminal_macro::{
    MAX_IMPORT_BYTES, MacroCatalog, MacroError, MacroExport, TerminalMacro,
};

fn category(id: &str, name: &str, parent: Option<&str>) -> QuickCommandCategory {
    QuickCommandCategory {
        id: id.into(),
        name: name.into(),
        parent_id: parent.map(str::to_owned),
        sort_order: 7,
    }
}

fn catalog(category_id: Option<&str>) -> MacroCatalog {
    let mut document =
        TerminalMacro::new_script("script".into(), "Script".into(), "log(\"ok\");".into());
    document.category_id = category_id.map(str::to_owned);
    document.steps[0]["future"] = json!({"keep":true});
    MacroCatalog {
        macros: vec![document],
        extra: BTreeMap::new(),
    }
}

fn ids() -> impl FnMut() -> String {
    let mut counter = 0;
    move || {
        counter += 1;
        format!("new-{counter}")
    }
}

#[test]
fn selected_export_keeps_only_referenced_ancestors_and_opaque_source() {
    let categories = vec![
        category("leaf", "Leaf", Some("root")),
        category("other", "Other", None),
        category("root", "Root", None),
    ];
    let source = catalog(Some("leaf"));
    let export = MacroExport::from_catalog(&source, &categories, Some("script")).unwrap();
    assert_eq!(
        export
            .categories
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["leaf", "root"]
    );
    let loaded = MacroExport::parse(&export.encode().unwrap()).unwrap();
    assert_eq!(loaded.macros, source.macros);
    assert!(matches!(
        MacroExport::from_catalog(&source, &categories, Some("gone")),
        Err(MacroError::NotFound)
    ));
}

#[test]
fn repeated_import_reuses_unique_paths_and_adds_documents_without_overwriting_categories() {
    let source = catalog(Some("leaf"));
    let source_categories = vec![
        category("leaf", "Leaf", Some("root")),
        category("root", "Root", None),
        category("unused", "Unused", None),
    ];
    let mut existing = vec![
        category("local-root", "Root", None),
        category("local-leaf", "Leaf", Some("local-root")),
        category("another-root", "Another", None),
        category("another-leaf", "Leaf", Some("another-root")),
    ];
    existing[0].sort_order = 99;
    // Old exports may contain unrelated categories; imports prune those too.
    let export = MacroExport {
        format: "nyaterm-terminal-macros".into(),
        version: 1,
        macros: source.macros.clone(),
        categories: source_categories,
        extra: BTreeMap::new(),
    };
    let mut next = ids();
    let first = export
        .clone()
        .plan_import(&MacroCatalog::default(), &existing, &mut next)
        .unwrap();
    let second = export
        .plan_import(&first.catalog, &first.categories, &mut next)
        .unwrap();
    assert_eq!(second.categories, existing);
    assert_eq!(second.catalog.macros.len(), 2);
    assert_ne!(second.catalog.macros[0].id, second.catalog.macros[1].id);
    assert!(
        second
            .catalog
            .macros
            .iter()
            .all(|item| item.category_id.as_deref() == Some("local-leaf"))
    );
    assert_eq!(second.catalog.macros[0].steps, source.macros[0].steps);
}

#[test]
fn exact_category_identity_wins_but_ambiguous_paths_and_metadata_fail() {
    let source = catalog(Some("first"));
    let categories = vec![
        category("first", "Group", None),
        category("second", "Group", None),
    ];
    let export = MacroExport::from_catalog(&source, &categories, None).unwrap();
    let plan = export
        .plan_import(&MacroCatalog::default(), &categories, ids())
        .unwrap();
    assert_eq!(plan.catalog.macros[0].category_id.as_deref(), Some("first"));
    let export = MacroExport::from_catalog(
        &catalog(Some("foreign")),
        &[category("foreign", "Group", None)],
        None,
    )
    .unwrap();
    assert!(matches!(
        export.plan_import(&MacroCatalog::default(), &categories, ids()),
        Err(MacroError::CategoryConflict)
    ));
    let mut source = catalog(None);
    source.extra.insert("future".into(), json!({"version":2}));
    let export = MacroExport::from_catalog(&source, &[], None).unwrap();
    let mut existing = MacroCatalog::default();
    existing.extra.insert("future".into(), json!({"version":1}));
    assert!(matches!(
        export.plan_import(&existing, &[], ids()),
        Err(MacroError::MetadataConflict)
    ));
}

#[test]
fn identical_sibling_names_in_one_archive_remain_distinct() {
    let mut source = catalog(Some("one"));
    let mut second = source.macros[0].clone();
    second.id = "second".into();
    second.category_id = Some("two".into());
    source.macros.push(second);
    let export = MacroExport::from_catalog(
        &source,
        &[
            category("one", "Group", None),
            category("two", "Group", None),
        ],
        None,
    )
    .unwrap();
    let plan = export
        .plan_import(&MacroCatalog::default(), &[], ids())
        .unwrap();
    assert_eq!(plan.categories.len(), 2);
    assert_ne!(
        plan.catalog.macros[0].category_id,
        plan.catalog.macros[1].category_id
    );
}

#[test]
fn orphan_recovery_changes_only_export_copies_and_cycles_are_rejected() {
    let source = catalog(Some("leaf"));
    let categories = vec![category("leaf", "Leaf", Some("missing"))];
    let export = MacroExport::from_catalog(&source, &categories, None).unwrap();
    assert_eq!(export.categories[0].parent_id, None);
    assert_eq!(categories[0].parent_id.as_deref(), Some("missing"));
    assert!(MacroExport::parse(&export.encode().unwrap()).is_ok());
    let source = catalog(Some("missing"));
    let export = MacroExport::from_catalog(&source, &[], None).unwrap();
    assert_eq!(export.macros[0].category_id, None);
    assert_eq!(source.macros[0].category_id.as_deref(), Some("missing"));
    assert!(matches!(
        MacroExport::from_catalog(
            &catalog(Some("cycle")),
            &[category("cycle", "Cycle", Some("cycle"))],
            None
        ),
        Err(MacroError::Invalid)
    ));
}

#[test]
fn export_and_import_share_the_exact_archive_size_boundary() {
    let mut source = catalog(None);
    source.extra.insert("padding".into(), json!(""));
    let mut export = MacroExport::from_catalog(&source, &[], None).unwrap();
    let overhead = export.encode().unwrap().len();
    export.extra.insert(
        "padding".into(),
        json!("x".repeat(MAX_IMPORT_BYTES - overhead)),
    );
    let bytes = export.encode().unwrap();
    assert_eq!(bytes.len(), MAX_IMPORT_BYTES);
    assert!(MacroExport::parse(&bytes).is_ok());
    let padding = export.extra["padding"].as_str().unwrap().to_owned() + "x";
    export.extra.insert("padding".into(), json!(padding));
    assert!(matches!(export.encode(), Err(MacroError::ArchiveLimit)));
    let mut oversized = bytes;
    oversized.push(b' ');
    assert!(matches!(
        MacroExport::parse(&oversized),
        Err(MacroError::ArchiveLimit)
    ));
}

#[test]
fn reversed_deep_category_trees_import_without_recursive_traversal() {
    let mut categories: Vec<_> = (0..2048)
        .map(|index| {
            category(
                &format!("group-{index}"),
                "Group",
                (index > 0)
                    .then(|| format!("group-{}", index - 1))
                    .as_deref(),
            )
        })
        .collect();
    categories.reverse();
    let export =
        MacroExport::from_catalog(&catalog(Some("group-2047")), &categories, None).unwrap();
    let loaded = MacroExport::parse(&export.encode().unwrap()).unwrap();
    let plan = loaded
        .plan_import(&MacroCatalog::default(), &[], ids())
        .unwrap();
    assert_eq!(plan.categories.len(), categories.len());
    assert_eq!(plan.categories[0].parent_id, None);
    assert_eq!(
        plan.catalog.macros[0].category_id,
        Some(plan.categories.last().unwrap().id.clone())
    );
}
