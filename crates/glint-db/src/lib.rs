// L3 — Pure domain & service layer (zero `use gpui`)
pub mod agent_tools;
pub mod driver;
pub mod dsn;
pub mod link_graph;
pub mod model;
pub mod storage;
pub mod table_format;

// L2 — Independent feature view entities
mod cell_editor_ui;
mod connection_dialog_ui;
pub mod items_ui;
pub use items_ui as items;
mod sidebar_ui;
mod sql_tab_ui;
mod table_tab_ui;

// L1 — Thin shell / coordinator
mod shell_ui;
mod workbench;

#[cfg(test)]
mod tests;

pub use cell_editor_ui::{CellDetailDialog, CellDetailEvent, CellEditorDialog, CellEditorEvent};
pub use connection_dialog_ui::{ConnectionDialog, ConnectionDialogEvent};
pub use sidebar_ui::{SchemaSidebar, SchemaSidebarEvent};
pub use sql_tab_ui::SqlTabView;
pub use table_tab_ui::{TableTabView, TableViewMode};
pub use workbench::{DbWorkbench, DbWorkbench as DbWorkspace};

mod feature;
pub use feature::NAVIGATION;
