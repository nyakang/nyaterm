//! Shared visual geometry and elevation tokens for NyaTerm UI.
//!
//! Expressing radii and list insets from one concentric scale keeps docked
//! islands, popovers, dialogs, and inset list rows visually aligned across
//! Classic and Modern chrome.

/// Outer corner radius for Modern docked islands and floating side drawers.
pub const RADIUS_ISLAND: f32 = 10.0;

/// Outer corner radius for centered modal dialogs and prompt cards.
pub const RADIUS_DIALOG: f32 = 12.0;

/// Corner radius for popovers, context menus, hover cards, and grouped form cards.
pub const RADIUS_POPOVER: f32 = 8.0;

/// Standard corner radius for interactive controls: buttons, inputs, tabs,
/// inset list rows, sidebar navigation items, and command chips.
pub const RADIUS_CONTROL: f32 = 6.0;

/// Compact corner radius for tags, badges, count pills, and shortcut keycaps.
pub const RADIUS_CHIP: f32 = 4.0;

/// Horizontal breathing margin around inset pill list rows inside side panels.
pub const LIST_INSET_X_PX: f32 = 6.0;

/// Width of the subtle accent indicator bar on selected navigation/activity items.
pub const ROW_INDICATOR_WIDTH_PX: f32 = 2.5;
