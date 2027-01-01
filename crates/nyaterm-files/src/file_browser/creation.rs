//! Browser creation rules shared by local and remote targets.
use super::{FileBrowserBackendKind, valid_file_browser_child_name};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Symlink,
}

pub struct Draft {
    pub kind: Kind,
    pub mode: u32,
    pub open_after_create: bool,
    name: String,
    target: String,
}

impl Draft {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            mode: match kind {
                Kind::File => 0o644,
                Kind::Folder => 0o755,
                Kind::Symlink => 0,
            },
            open_after_create: false,
            name: if kind == Kind::Symlink {
                "new-link".into()
            } else {
                String::new()
            },
            target: String::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn set_name(&mut self, text: &str) {
        self.name = text.chars().take(255).collect();
    }

    pub fn set_target(&mut self, text: &str) {
        self.target = text.chars().take(1024).collect();
    }

    pub fn valid_name(&self, backend: FileBrowserBackendKind) -> bool {
        valid_file_browser_child_name(backend, self.name.trim())
    }

    pub fn toggle_permission(&mut self, mask: u32) {
        self.mode ^= mask & 0o7777;
    }

    pub fn toggle_open(&mut self) {
        self.open_after_create = !self.open_after_create;
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, FileBrowserBackendKind, Kind};

    #[test]
    fn creation_defaults_and_permissions_are_independent_of_name_edits() {
        let mut folder = Draft::new(Kind::Folder);
        assert_eq!(folder.mode, 0o755);
        assert!(!folder.open_after_create);
        folder.set_name("logs");
        folder.toggle_open();
        folder.toggle_permission(0o020);
        assert_eq!(folder.name(), "logs");
        assert!(folder.open_after_create);
        assert_eq!(folder.mode, 0o775);
        let file = Draft::new(Kind::File);
        assert_eq!(file.mode, 0o644);
        assert!(!file.open_after_create);
    }

    #[test]
    fn link_fields_keep_character_limits_and_validate_only_one_child() {
        let mut link = Draft::new(Kind::Symlink);
        assert_eq!(link.name(), "new-link");
        for name in [" ", ".. ", "a/b", ".", "a\0b"] {
            link.set_name(name);
            assert!(!link.valid_name(FileBrowserBackendKind::Remote));
        }
        link.set_name(&"文".repeat(256));
        link.set_target(&"字".repeat(1025));
        assert_eq!(link.name(), "文".repeat(255));
        assert_eq!(link.target(), "字".repeat(1024));
        assert!(link.valid_name(FileBrowserBackendKind::Remote));
    }
}
