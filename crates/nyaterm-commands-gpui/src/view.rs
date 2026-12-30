#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCommandViewMode {
    List,
    Compact,
    Tile,
    CommandBar,
    Sidebar,
}

impl QuickCommandViewMode {
    pub const fn is_bottom_panel(self) -> bool {
        matches!(self, Self::List | Self::Compact | Self::Tile)
    }

    pub const fn is_command_bar(self) -> bool {
        matches!(self, Self::CommandBar)
    }

    pub const fn is_sidebar(self) -> bool {
        matches!(self, Self::Sidebar)
    }

    pub const fn icon_path(self) -> &'static str {
        match self {
            Self::List => "icons/view-list.svg",
            Self::Compact => "icons/view-compact.svg",
            Self::Tile => "icons/view-grid.svg",
            Self::CommandBar => "icons/menu/horizontal.svg",
            Self::Sidebar => "icons/menu/sidebar.svg",
        }
    }
}
