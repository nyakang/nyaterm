//! Pure archive planning. Importers commit the resulting catalog and categories together.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

use crate::models::quick_commands::QuickCommandCategory;
use crate::terminal_macro::{MAX_IMPORT_BYTES, MacroCatalog, MacroError, MacroExport};

pub struct MacroImportPlan {
    pub catalog: MacroCatalog,
    pub categories: Vec<QuickCommandCategory>,
}

impl MacroExport {
    pub fn from_catalog(
        catalog: &MacroCatalog,
        categories: &[QuickCommandCategory],
        id: Option<&str>,
    ) -> Result<Self, MacroError> {
        catalog.validate()?;
        let mut macros: Vec<_> = catalog
            .macros
            .iter()
            .filter(|item| id.is_none_or(|id| item.id == id))
            .cloned()
            .collect();
        if id.is_some() && macros.is_empty() {
            return Err(MacroError::NotFound);
        }
        let categories = category_closure(
            categories,
            macros.iter().filter_map(|item| item.category_id.as_deref()),
        )?;
        let known: BTreeSet<_> = categories
            .iter()
            .map(|category| category.id.as_str())
            .collect();
        // Orphaned references already appear as uncategorized in the application.
        // Normalize only the archive copy, leaving stored documents untouched.
        for document in &mut macros {
            if document
                .category_id
                .as_deref()
                .is_some_and(|id| !known.contains(id))
            {
                document.category_id = None;
            }
        }
        Ok(Self {
            format: "nyaterm-terminal-macros".into(),
            version: 1,
            macros,
            categories,
            extra: catalog.extra.clone(),
        })
    }

    /// An accepted archive must also be accepted by the bounded import reader.
    pub fn encode(&self) -> Result<Vec<u8>, MacroError> {
        self.validate_archive()?;
        let mut writer = BoundedArchive {
            bytes: Vec::new(),
            exceeded: false,
        };
        if serde_json::to_writer_pretty(&mut writer, self).is_err() {
            return Err(if writer.exceeded {
                MacroError::ArchiveLimit
            } else {
                MacroError::Invalid
            });
        }
        Self::parse(&writer.bytes)?;
        Ok(writer.bytes)
    }

    pub fn plan_import(
        self,
        current: &MacroCatalog,
        current_categories: &[QuickCommandCategory],
        mut new_id: impl FnMut() -> String,
    ) -> Result<MacroImportPlan, MacroError> {
        self.validate_archive()?;
        let mut catalog = current.clone();
        for (key, value) in &self.extra {
            if catalog
                .extra
                .get(key)
                .is_some_and(|existing| existing != value)
            {
                return Err(MacroError::MetadataConflict);
            }
        }
        let source = category_closure(
            &self.categories,
            self.macros
                .iter()
                .filter_map(|item| item.category_id.as_deref()),
        )?;
        let mut categories = current_categories.to_vec();
        category_index(&categories)?;
        let mut ids = BTreeMap::<String, String>::new();
        let mut used_ids: BTreeSet<_> = categories
            .iter()
            .map(|category| category.id.clone())
            .collect();
        let mut available = BTreeMap::<(Option<String>, String), BTreeSet<String>>::new();
        for category in &categories {
            available
                .entry((category.parent_id.clone(), category.name.clone()))
                .or_default()
                .insert(category.id.clone());
        }
        let source_index = category_index(&source)?;
        // Resolve ancestry iteratively: deeply nested imported categories must not
        // grow the call stack or repeatedly scan every unresolved child.
        for category in &source {
            let mut ancestry = Vec::new();
            let mut next = Some(category);
            while let Some(category) = next {
                if ids.contains_key(&category.id) {
                    break;
                }
                ancestry.push(category);
                next = category
                    .parent_id
                    .as_deref()
                    .and_then(|id| source_index.get(id).copied());
            }
            for category in ancestry.into_iter().rev() {
                let parent = category
                    .parent_id
                    .as_ref()
                    .and_then(|id| ids.get(id).cloned());
                let candidates = available
                    .entry((parent.clone(), category.name.clone()))
                    .or_default();
                let id = if candidates.contains(&category.id) {
                    category.id.clone()
                } else {
                    match candidates.len() {
                        0 => {
                            let id = new_id();
                            if id.is_empty() || !used_ids.insert(id.clone()) {
                                return Err(MacroError::Invalid);
                            }
                            categories.push(QuickCommandCategory {
                                id: id.clone(),
                                name: category.name.clone(),
                                parent_id: parent,
                                sort_order: category.sort_order,
                            });
                            id
                        }
                        1 => candidates.first().expect("one category candidate").clone(),
                        _ => return Err(MacroError::CategoryConflict),
                    }
                };
                // Distinct categories in the archive must never collapse into one.
                candidates.remove(&id);
                ids.insert(category.id.clone(), id);
            }
        }
        for mut document in self.macros {
            document.id = new_id();
            document.category_id = document.category_id.and_then(|id| ids.get(&id).cloned());
            catalog.macros.push(document);
        }
        catalog.extra.extend(self.extra);
        catalog.validate()?;
        Ok(MacroImportPlan {
            catalog,
            categories,
        })
    }
}

fn category_index(
    categories: &[QuickCommandCategory],
) -> Result<BTreeMap<&str, &QuickCommandCategory>, MacroError> {
    let mut index = BTreeMap::new();
    for category in categories {
        if category.id.is_empty() || index.insert(category.id.as_str(), category).is_some() {
            return Err(MacroError::Invalid);
        }
    }
    Ok(index)
}

fn category_closure<'a>(
    categories: &[QuickCommandCategory],
    references: impl Iterator<Item = &'a str>,
) -> Result<Vec<QuickCommandCategory>, MacroError> {
    let index = category_index(categories)?;
    let mut needed = BTreeSet::new();
    for reference in references {
        let mut next = Some(reference);
        let mut visited = BTreeSet::new();
        while let Some(id) = next {
            if !visited.insert(id) {
                return Err(MacroError::Invalid);
            }
            if needed.contains(id) {
                break;
            }
            let Some(category) = index.get(id) else {
                break;
            };
            needed.insert(id);
            next = category.parent_id.as_deref();
        }
    }
    Ok(categories
        .iter()
        .filter(|category| needed.contains(category.id.as_str()))
        .map(|category| {
            let mut category = category.clone();
            if category
                .parent_id
                .as_deref()
                .is_some_and(|id| !index.contains_key(id))
            {
                category.parent_id = None;
            }
            category
        })
        .collect())
}

struct BoundedArchive {
    bytes: Vec<u8>,
    exceeded: bool,
}

impl Write for BoundedArchive {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.bytes.len().saturating_add(bytes.len()) > MAX_IMPORT_BYTES {
            self.exceeded = true;
            return Err(io::Error::other("macro archive size limit exceeded"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
