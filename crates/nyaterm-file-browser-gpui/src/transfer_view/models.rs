use gpui::{Pixels, px};
use nyaterm_files::file_browser::listing::FileBrowserSortColumn;

/// Attaches the caller-owned native drag protocol without exposing its lease or target.
pub type RowDragDecorator = Box<dyn FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>>;

pub struct InlineRename {
    pub input: Option<gpui::AnyElement>,
    pub invalid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransferBrowserColumnWidths {
    pub name: Pixels,
    pub modified: Pixels,
    pub size: Pixels,
    pub permissions: Pixels,
    pub owner: Pixels,
    pub group: Pixels,
}

impl Default for TransferBrowserColumnWidths {
    fn default() -> Self {
        Self {
            name: px(220.),
            modified: px(128.),
            size: px(80.),
            permissions: px(112.),
            owner: px(96.),
            group: px(96.),
        }
    }
}

impl TransferBrowserColumnWidths {
    pub fn get(self, column: FileBrowserSortColumn) -> Pixels {
        match column {
            FileBrowserSortColumn::Name => self.name,
            FileBrowserSortColumn::Modified => self.modified,
            FileBrowserSortColumn::Size => self.size,
            FileBrowserSortColumn::Permissions => self.permissions,
            FileBrowserSortColumn::Owner => self.owner,
            FileBrowserSortColumn::Group => self.group,
        }
    }

    pub fn set(&mut self, column: FileBrowserSortColumn, width: Pixels) {
        let width = if width < Self::min_width(column) {
            Self::min_width(column)
        } else {
            width
        };
        match column {
            FileBrowserSortColumn::Name => self.name = width,
            FileBrowserSortColumn::Modified => self.modified = width,
            FileBrowserSortColumn::Size => self.size = width,
            FileBrowserSortColumn::Permissions => self.permissions = width,
            FileBrowserSortColumn::Owner => self.owner = width,
            FileBrowserSortColumn::Group => self.group = width,
        }
    }

    pub fn min_width(column: FileBrowserSortColumn) -> Pixels {
        match column {
            FileBrowserSortColumn::Name => px(140.),
            FileBrowserSortColumn::Modified => px(112.),
            FileBrowserSortColumn::Size => px(72.),
            FileBrowserSortColumn::Permissions => px(92.),
            FileBrowserSortColumn::Owner => px(76.),
            FileBrowserSortColumn::Group => px(76.),
        }
    }
}

use gpui::UniformListScrollHandle;
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry};
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone)]
pub struct TransferTreeRow {
    pub key: String,
    pub path: RemoteFilePath,
    pub label: String,
    pub depth: usize,
    pub directory: bool,
    pub expandable: bool,
    pub root: bool,
    pub expanded: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub entry: Option<SftpFileEntry>,
}

#[derive(Clone)]
pub struct TransferTreePresentation {
    pub rows: Arc<[TransferTreeRow]>,
    pub selected: Arc<HashSet<String>>,
    pub focused: Option<String>,
    pub scroll: UniformListScrollHandle,
}
