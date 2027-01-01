//! Move selection is frozen when the dialog opens. Only destination text is
//! editable. Batch moves keep each entry's original name and source identity.
use super::{
    FileBrowserBackendKind, file_browser_join, file_browser_name, file_browser_parent,
    file_browser_path_is_root,
};
use crate::sftp::RemoteFilePath;

pub struct Selection {
    backend: FileBrowserBackendKind,
    entries: Vec<(RemoteFilePath, String)>,
}

pub enum Scope<'a> {
    Single(&'a str),
    Batch(usize),
}

fn child_name(backend: FileBrowserBackendKind, path: &str) -> Option<String> {
    if path.trim().is_empty() || file_browser_path_is_root(backend, path) {
        return None;
    }
    let name = file_browser_name(backend, path);
    (name != "." && name != ".." && !name.is_empty()).then_some(name)
}

pub fn is_child(backend: FileBrowserBackendKind, path: &str) -> bool {
    child_name(backend, path).is_some()
}

impl Selection {
    pub fn from_paths(
        backend: FileBrowserBackendKind,
        paths: impl IntoIterator<Item = RemoteFilePath>,
    ) -> Option<Self> {
        let entries = paths
            .into_iter()
            .filter_map(|path| {
                let name = child_name(backend, &path.display_path)?;
                Some((path, name))
            })
            .collect::<Vec<_>>();
        (!entries.is_empty()).then_some(Self { backend, entries })
    }

    pub fn scope(&self) -> Scope<'_> {
        if self.entries.len() == 1 {
            Scope::Single(&self.entries[0].1)
        } else {
            Scope::Batch(self.entries.len())
        }
    }

    pub fn initial_destination(&self) -> String {
        let first = &self.entries[0].0.display_path;
        match self.scope() {
            Scope::Single(_) => first.clone(),
            Scope::Batch(_) => file_browser_parent(self.backend, first),
        }
    }

    pub fn into_moves(self, destination: &str) -> impl Iterator<Item = (RemoteFilePath, String)> {
        let destination = destination.trim();
        let batch = self.entries.len() > 1;
        self.entries.into_iter().filter_map(move |(source, name)| {
            if destination.is_empty() {
                return None;
            }
            let path = if batch {
                file_browser_join(self.backend, destination, &name)
            } else {
                destination.to_owned()
            };
            (path != source.display_path).then_some((source, path))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{FileBrowserBackendKind::Remote, RemoteFilePath, Scope, Selection};

    #[test]
    fn single_path_preserves_raw_identity_after_filtering_root_and_parent() {
        let path = RemoteFilePath::from_raw("/src/a", b"/src/\xff");
        let selection = Selection::from_paths(
            Remote,
            [
                RemoteFilePath::new("/"),
                RemoteFilePath::new("/src/.."),
                path.clone(),
            ],
        )
        .unwrap();
        assert!(matches!(selection.scope(), Scope::Single("a")));
        assert_eq!(selection.initial_destination(), "/src/a");
        assert_eq!(
            selection.into_moves(" /dst/b ").collect::<Vec<_>>(),
            [(path, "/dst/b".into())]
        );
        assert!(Selection::from_paths(Remote, [RemoteFilePath::new("/")]).is_none());
    }

    #[test]
    fn batch_destination_is_a_directory_and_unchanged_entries_are_skipped() {
        let selection = || {
            Selection::from_paths(
                Remote,
                ["/src/a", "/dst/b", "/src/c"].map(RemoteFilePath::new),
            )
            .unwrap()
        };
        assert!(matches!(selection().scope(), Scope::Batch(3)));
        assert_eq!(selection().initial_destination(), "/src");
        assert_eq!(selection().into_moves("  ").count(), 0);
        assert_eq!(
            selection().into_moves("/dst").collect::<Vec<_>>(),
            [
                (RemoteFilePath::new("/src/a"), "/dst/a".into()),
                (RemoteFilePath::new("/src/c"), "/dst/c".into()),
            ]
        );
    }
}
