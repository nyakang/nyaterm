//! Native table integration shared by virtualized views.
pub use gpui_kit::component::table::{
    Column as NyaColumn, ColumnSort as NyaColumnSort, DataTable as NyaDataTable,
    TableDelegate as NyaTableDelegate, TableState as NyaTableState,
};
pub use gpui_kit::component::{Sizable as NyaTableSizing, Size as NyaTableSize};
