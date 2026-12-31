//! Reusable native PTY terminal component (`TerminalView` + multi-tab `TerminalPanel`).
//!
//! All PTY lifecycle, tab management, copy/paste, link detection, and context menu
//! behavior are built in. Hosts only need to register optional top-right toolbar icons
//! or custom elements via [`TerminalPanel::register_toolbar_item`].

mod panel;
mod session;
mod view;
#[cfg(test)]
mod tests;

pub use panel::{
    TerminalPanel, TerminalPanelConfig, TerminalPanelEvent, TerminalToolbarContent,
    TerminalToolbarItem,
};
pub use session::{
    TerminalColors, TerminalLaunchConfig, TerminalShellConfig, terminal_output_color,
};
pub use view::{
    TERMINAL_KEY_CONTEXT, TerminalClear, TerminalCopy, TerminalCopyOrInterrupt, TerminalPaste,
    TerminalStatus, TerminalView, TerminalViewEvent, bind_terminal_keys,
};
