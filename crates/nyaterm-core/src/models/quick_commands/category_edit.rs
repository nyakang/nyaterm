//! Name validation and placement shared by local forms and the store transaction.
use super::QuickCommandCategory;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CategoryEdit {
    Create { parent_id: Option<String> },
    Rename { id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CategoryEditError {
    Empty,
    Duplicate,
    Missing,
}

impl CategoryEdit {
    pub fn validate<'a>(
        &self,
        categories: &[QuickCommandCategory],
        input: &'a str,
    ) -> Result<&'a str, CategoryEditError> {
        let name = input.trim();
        if name.is_empty() {
            return Err(CategoryEditError::Empty);
        }
        let target = match self {
            Self::Create { .. } => None,
            Self::Rename { id } => Some(id.as_str()),
        };
        if categories.iter().any(|category| {
            Some(category.id.as_str()) != target && category.name.trim().eq_ignore_ascii_case(name)
        }) {
            return Err(CategoryEditError::Duplicate);
        }
        if let Some(id) = target
            && !categories.iter().any(|category| category.id == id)
        {
            return Err(CategoryEditError::Missing);
        }
        Ok(name)
    }

    pub fn apply(
        self,
        categories: &mut Vec<QuickCommandCategory>,
        input: &str,
    ) -> Result<(), CategoryEditError> {
        let name = self.validate(categories, input)?.to_owned();
        match self {
            Self::Rename { id } => {
                let category = categories
                    .iter_mut()
                    .find(|category| category.id == id)
                    .ok_or(CategoryEditError::Missing)?;
                category.name = name;
            }
            Self::Create { parent_id } => {
                // A parent deleted since the form opened falls back to the root.
                let parent_id = parent_id
                    .filter(|parent| categories.iter().any(|category| category.id == *parent));
                let sort_order = categories
                    .iter()
                    .filter(|category| category.parent_id == parent_id)
                    .map(|category| category.sort_order)
                    .max()
                    .unwrap_or(-1)
                    .saturating_add(1);
                categories.push(QuickCommandCategory {
                    id: format!("quick-category-{}", uuid::Uuid::new_v4()),
                    name,
                    parent_id,
                    sort_order,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CategoryEdit, CategoryEditError};
    use crate::models::quick_commands::QuickCommandCategory;

    fn root() -> QuickCommandCategory {
        QuickCommandCategory {
            id: "a".into(),
            name: "Alpha".into(),
            parent_id: None,
            sort_order: 5,
        }
    }
    #[test]
    fn new_categories_follow_siblings_and_fall_back_when_parent_is_missing() {
        let mut items = vec![root()];
        for (parent, name) in [("a", " Beta "), ("a", "Gamma"), ("removed", "Delta")] {
            CategoryEdit::Create {
                parent_id: Some(parent.into()),
            }
            .apply(&mut items, name)
            .unwrap();
        }
        assert_eq!(items[1].name, "Beta");
        assert_eq!(items[1].parent_id.as_deref(), Some("a"));
        assert_eq!(items[1].sort_order, 0);
        assert_eq!(items[2].sort_order, 1);
        assert_eq!(items[3].parent_id, None);
        assert_eq!(items[3].sort_order, 6);
        assert!(items[3].id.starts_with("quick-category-"));
        assert_ne!(items[1].id, items[2].id);
    }

    #[test]
    fn rename_allows_own_name_and_rejections_preserve_categories() {
        let mut items = vec![root()];
        let create = CategoryEdit::Create { parent_id: None };
        let rename = CategoryEdit::Rename { id: "a".into() };
        rename.clone().apply(&mut items, " ALPHA ").unwrap();
        let mut expected = root();
        expected.name = "ALPHA".into();
        assert_eq!(items, [expected]);
        create.clone().apply(&mut items, "Beta").unwrap();
        let before = items.clone();
        for (edit, name, reason) in [
            (create.clone(), " alpha ", CategoryEditError::Duplicate),
            (rename, " beta", CategoryEditError::Duplicate),
            (create, " ", CategoryEditError::Empty),
            (
                CategoryEdit::Rename { id: "gone".into() },
                "x",
                CategoryEditError::Missing,
            ),
        ] {
            assert_eq!(edit.apply(&mut items, name), Err(reason));
            assert_eq!(items, before);
        }
    }
}
