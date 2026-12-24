//! Cross-platform helpers for spawning background child processes cleanly.
use std::{ffi::OsStr, process::Command};

/// Prevents a spawned background child process from allocating a console window
/// on Windows (`CREATE_NO_WINDOW`). No-op on other platforms.
pub fn hide_console_window(_command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _command.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Constructs a `std::process::Command` configured to run without allocating a
/// console window on Windows.
pub fn background_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    hide_console_window(&mut command);
    command
}
