use crate::storage::{ConnectionStore, StorageError};
use nyaterm_core::models::quick_commands::QuickCommandCategory;
use nyaterm_core::terminal_macro::{
    MAX_PROGRAM_BYTES, MacroCatalog, MacroError, MacroExport, MacroStep, MacroTextMode,
    TerminalMacro,
};
use nyaterm_core::test_support::TestTempDir;

fn category(id: &str, name: &str, parent: Option<&str>) -> QuickCommandCategory {
    QuickCommandCategory {
        id: id.into(),
        name: name.into(),
        parent_id: parent.map(str::to_owned),
        sort_order: 1,
    }
}

fn macro_document() -> TerminalMacro {
    let mut document = TerminalMacro::new("literal".into(), "Literal".into());
    document.category_id = Some("leaf".into());
    document.steps.push(
        MacroStep::SendText {
            text: "docker inspect --format '{{json .}}' c".into(),
            enter: true,
            text_mode: MacroTextMode::Literal,
        }
        .value(),
    );
    document
}

#[test]
fn single_macro_exchange_preserves_literal_text_and_reuses_only_referenced_categories() {
    let dir = TestTempDir::new("nyaterm-macro-exchange-categories");
    let store = ConnectionStore::open(dir.path()).unwrap();
    let mut commands = store.load_quick_commands().unwrap();
    commands.categories = vec![
        category("root", "Root", None),
        category("leaf", "Leaf", Some("root")),
        category("other", "Other", None),
    ];
    store.save_quick_commands(commands.clone()).unwrap();
    let document = macro_document();
    store.upsert_terminal_macro(document.clone(), None).unwrap();
    let bytes = store.export_terminal_macros(Some(&document.id)).unwrap();
    assert_eq!(MacroExport::parse(&bytes).unwrap().categories.len(), 2);
    store.import_terminal_macros(&bytes).unwrap();
    let catalog = store.import_terminal_macros(&bytes).unwrap();
    assert_eq!(store.load_quick_commands().unwrap(), commands);
    assert_eq!(catalog.macros.len(), 3);
    for copy in &catalog.macros {
        assert_eq!(copy.steps, document.steps);
        assert_eq!(copy.category_id, document.category_id);
        assert!(copy.variables().unwrap().is_empty());
    }
    assert_ne!(catalog.macros[1].id, catalog.macros[2].id);
    assert!(matches!(
        store.export_terminal_macros(Some("missing")),
        Err(StorageError::TerminalMacro(MacroError::NotFound))
    ));
}

#[test]
fn category_and_unknown_metadata_conflicts_leave_both_documents_unchanged() {
    let dir = TestTempDir::new("nyaterm-macro-exchange-conflicts");
    let store = ConnectionStore::open(dir.path()).unwrap();
    let mut commands = store.load_quick_commands().unwrap();
    commands.categories = vec![category("a", "Root", None), category("b", "Root", None)];
    store.save_quick_commands(commands.clone()).unwrap();
    let source = MacroCatalog {
        macros: vec![macro_document()],
        ..MacroCatalog::default()
    };
    let export =
        MacroExport::from_catalog(&source, &[category("leaf", "Root", None)], None).unwrap();
    assert!(matches!(
        store.import_terminal_macros(&export.encode().unwrap()),
        Err(StorageError::TerminalMacro(MacroError::CategoryConflict))
    ));
    assert_eq!(store.load_quick_commands().unwrap(), commands);
    assert_eq!(
        store.load_terminal_macros().unwrap(),
        MacroCatalog::default()
    );
    let mut local = MacroCatalog::default();
    local.extra.insert("future".into(), serde_json::json!(1));
    store.save_terminal_macros(&local).unwrap();
    let mut export = MacroExport::from_catalog(&source, &[], None).unwrap();
    export.extra.insert("future".into(), serde_json::json!(2));
    assert!(matches!(
        store.import_terminal_macros(&export.encode().unwrap()),
        Err(StorageError::TerminalMacro(MacroError::MetadataConflict))
    ));
    assert_eq!(store.load_quick_commands().unwrap(), commands);
    assert_eq!(store.load_terminal_macros().unwrap(), local);
}

#[test]
fn large_catalogs_remain_storable_and_backed_up_while_oversized_archives_fail() {
    let dir = TestTempDir::new("nyaterm-macro-exchange-large-catalog");
    let store = ConnectionStore::open(dir.path()).unwrap();
    let catalog = MacroCatalog {
        macros: (0..17)
            .map(|index| {
                TerminalMacro::new_script(
                    format!("script-{index}"),
                    "Large draft".into(),
                    "x".repeat(MAX_PROGRAM_BYTES - 4096),
                )
            })
            .collect(),
        ..MacroCatalog::default()
    };
    store.save_terminal_macros(&catalog).unwrap();
    assert!(matches!(
        store.export_terminal_macros(None),
        Err(StorageError::TerminalMacro(MacroError::ArchiveLimit))
    ));
    assert_eq!(store.load_terminal_macros().unwrap(), catalog);
    assert!(MacroExport::parse(&store.export_terminal_macros(Some("script-0")).unwrap()).is_ok());
    let backup = store
        .build_raw_portable_snapshot(nyaterm_core::PortableSnapshotKind::Backup, "test", "2.0.9")
        .unwrap();
    assert!(
        backup.entities["terminal_macros"].len() > nyaterm_core::terminal_macro::MAX_IMPORT_BYTES
    );
}
