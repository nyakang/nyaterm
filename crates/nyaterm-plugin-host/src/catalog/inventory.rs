//! Read-only union of installed extensions and store listings. The caller
//! retains both snapshots and must check the live state before installation.
use crate::manager::{PluginSnapshot, PluginSource};
use nyaterm_core::plugins::catalog::{Catalog, Listing};
use semver::Version;
use std::collections::BTreeMap;

pub struct Extension<'a> {
    pub id: &'a str,
    pub installed: Option<&'a PluginSnapshot>,
    pub listing: Option<&'a Listing>,
}

impl<'a> Extension<'a> {
    pub fn name(&self) -> &'a str {
        self.installed
            .and_then(|plugin| plugin.manifest.as_ref())
            .map(|manifest| manifest.name.as_str())
            .or_else(|| self.listing.map(|listing| listing.name.as_str()))
            .unwrap_or(self.id)
    }

    pub fn development(&self) -> bool {
        self.installed
            .is_some_and(|p| matches!(p.source, PluginSource::Development(_)))
    }
}

/// Preserve ID ordering and first-match semantics without repeatedly
/// searching either source or copying the plugin manifests.
pub fn extensions<'a>(
    installed: &'a [PluginSnapshot],
    store: Option<&'a Catalog>,
) -> impl Iterator<Item = Extension<'a>> {
    let mut rows = BTreeMap::new();
    for plugin in installed {
        let id = plugin.id.as_str();
        rows.entry(id).or_insert(Extension {
            id,
            installed: Some(plugin),
            listing: None,
        });
    }
    if let Some(store) = store {
        for listing in &store.extensions {
            let id = listing.id.as_str();
            rows.entry(id)
                .or_insert(Extension {
                    id,
                    installed: None,
                    listing: None,
                })
                .listing
                .get_or_insert(listing);
        }
    }
    rows.into_values()
}

/// Single-key views avoid constructing the list or resolving unrelated releases.
pub fn find<'a>(
    installed: &'a [PluginSnapshot],
    store: Option<&'a Catalog>,
    id: &str,
) -> Option<Extension<'a>> {
    let installed = installed.iter().find(|plugin| plugin.id == id);
    let listing = store.and_then(|store| store.extensions.iter().find(|item| item.id == id));
    let id = installed
        .map(|p| p.id.as_str())
        .or_else(|| listing.map(|p| p.id.as_str()))?;
    Some(Extension {
        id,
        installed,
        listing,
    })
}

pub fn newer(available: Option<&str>, installed: Option<&str>) -> bool {
    available
        .and_then(|v| Version::parse(v).ok())
        .zip(installed.and_then(|v| Version::parse(v).ok()))
        .is_some_and(|(available, installed)| available > installed)
}

#[cfg(test)]
mod tests {
    use super::{extensions, find, newer};
    use crate::manager::{PluginSnapshot, PluginSource};
    use nyaterm_core::plugins::{
        PluginStatus,
        catalog::{Catalog, Listing},
    };

    #[test]
    fn updates_require_a_strictly_newer_valid_installed_version() {
        assert!(newer(Some("1.10.0"), Some("1.2.0")));
        assert!(!newer(Some("1.0.0"), Some("1.0.0")));
        assert!(!newer(Some("1.0.0"), None));
        assert!(!newer(Some("bad"), Some("1.0.0")));
        assert!(!newer(Some("2.0.0"), Some("bad")));
        assert!(!newer(Some("2.0.0-beta.1"), Some("2.0.0")));
    }

    #[test]
    fn list_and_single_lookup_join_the_same_borrowed_records_in_id_order() {
        let plugin = |id: &str| PluginSnapshot {
            install_path: Default::default(),
            session_events_authorized: false,
            id: id.into(),
            manifest: None,
            enabled: false,
            source: PluginSource::Managed,
            status: PluginStatus::LoadFailed,
            revision: 1,
            error: None,
        };
        let mut installed = [plugin("z"), plugin("b"), plugin("b")];
        installed[1].source = PluginSource::Development("fixture".into());
        let store = Catalog {
            catalog_version: 2,
            extensions: ["b", "a"]
                .into_iter()
                .map(|id| Listing {
                    id: id.into(),
                    name: format!("store-{id}"),
                    publisher: "publisher".into(),
                    description: String::new(),
                    releases: Vec::new(),
                })
                .collect(),
        };
        let rows: Vec<_> = extensions(&installed, Some(&store)).collect();
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            ["a", "b", "z"]
        );
        assert!(rows[0].installed.is_none());
        assert_eq!(rows[1].name(), "store-b");
        assert!(rows[1].development());
        assert!(std::ptr::eq(rows[1].installed.unwrap(), &installed[1]));
        assert_eq!(rows[2].name(), "z");
        assert!(rows[2].listing.is_none());
        for row in rows {
            let one = find(&installed, Some(&store), row.id).unwrap();
            assert_eq!(
                row.installed.map(std::ptr::from_ref),
                one.installed.map(std::ptr::from_ref)
            );
            assert_eq!(
                row.listing.map(std::ptr::from_ref),
                one.listing.map(std::ptr::from_ref)
            );
        }
        assert!(find(&installed, None, "a").is_none());
        assert_eq!(extensions(&installed, None).count(), 2);
    }
}
