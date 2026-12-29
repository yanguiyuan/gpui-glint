//! Project-scoped native PTY terminals. Hiding a panel keeps its shell alive.
use super::*;
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as TermPoint, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Term, TermMode, cell::Flags},
    tty,
    vte::ansi::{Color, Rgb},
};
use gpui::{
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, TextRun, UTF16Selection,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const CELL_W: f32 = 8.;
const CELL_H: f32 = 19.;
const FONT_SIZE: f32 = 13.;

fn fixed_pitch(widths: &[f32]) -> bool {
    widths.first().is_some_and(|width| {
        width.is_finite()
            && *width > 0.
            && widths
                .iter()
                .all(|other| other.is_finite() && (*other - *width).abs() < 0.02)
    })
}

fn terminal_font(text: &gpui::TextSystem, configured: &str) -> (gpui::Font, f32) {
    // Generic CSS family names can resolve to a proportional UI fallback in
    // native font backends. Pick an installed, verified fixed-pitch family.
    let fallback: &[&str] = if cfg!(target_os = "macos") {
        &["Menlo", "SF Mono", "Monaco", "Courier New"]
    } else if cfg!(windows) {
        &["Consolas", "Cascadia Mono", "Lucida Console", "Courier New"]
    } else {
        &[
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Noto Sans Mono",
            "Monospace",
        ]
    };
    let installed = text.all_font_names();
    for family in std::iter::once(configured).chain(fallback.iter().copied()) {
        if !installed
            .iter()
            .any(|name| name.eq_ignore_ascii_case(family))
        {
            continue;
        }
        let font = gpui::font(family.to_owned());
        let id = text.resolve_font(&font);
        let widths: Option<Vec<f32>> = ['0', 'i', 'W', 'm', '.', ' ']
            .into_iter()
            .map(|ch| {
                text.advance(id, px(FONT_SIZE), ch)
                    .ok()
                    .map(|advance| f32::from(advance.width))
            })
            .collect();
        if let Some(widths) = widths.filter(|widths| fixed_pitch(widths)) {
            return (font, widths[0]);
        }
    }
    let font = gpui::font(fallback[0]);
    let width = text
        .advance(text.resolve_font(&font), px(FONT_SIZE), '0')
        .map(|advance| f32::from(advance.width))
        .unwrap_or(CELL_W)
        .max(1.);
    (font, width)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalColors {
    background: u32,
    foreground: u32,
    selection: u32,
    cursor: u32,
    muted: u32,
    ansi: [u32; 16],
}
impl TerminalColors {
    fn for_theme(theme: ThemePreset) -> Self {
        let p = theme.palette();
        let ansi = if theme == ThemePreset::DarkMidnight {
            let t = theme.tokens();
            let code = theme.code_colors();
            [
                t.surface, t.danger, t.success, t.warning_bright, t.accent, 0xffbdc8,
                code.type_name, t.text_secondary, 0x828995, t.danger_hover, code.string,
                0xffe8a6, code.key, 0xe0c5ff, 0x9af3ef, t.text,
            ]
        } else if theme == ThemePreset::JetBrainsDark {
            let t = theme.tokens();
            let code = theme.code_colors();
            [
                t.surface, t.danger, code.string, t.warning_bright, 0x56a8f5, 0xc77dbb,
                code.number, t.text_secondary, 0x6f737a, t.danger_hover, 0x7ec687,
                0xf7d674, t.accent_hover, 0xda9bd0, 0x4cc9d4, t.text,
            ]
        } else if theme == ThemePreset::LiquidGlassDark {
            [
                0x262628, 0xff5e57, 0x32d74b, 0xffd60a, 0x0a84ff, 0xbf5af2,
                0x64d2ff, 0xd8d8dc, 0x6e6e73, 0xff7d77, 0x5be36f, 0xffe24d,
                0x409cff, 0xd580ff, 0x8be0ff, 0xf5f5f7,
            ]
        } else if theme == ThemePreset::LiquidGlassLight {
            [
                0x1f242c, 0xc92a22, 0x1a7439, 0x8a5400, 0x0066cc, 0x7e3aa1,
                0x006f87, 0x5a6475, 0x6b778a, 0xd93025, 0x1d7f40, 0x945b00,
                0x0060df, 0x8e3ab8, 0x007a94, 0x16191f,
            ]
        } else if theme.is_dark() {
            [
                0x1d2028, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xd0d6df,
                0x747d8c, 0xf08088, 0xb0df8e, 0xf5d88b, 0x80c5ff, 0xd898ee, 0x75d5df, 0xffffff,
            ]
        } else {
            [
                0x24292f, 0xb42318, 0x257235, 0x8a5d00, 0x0969da, 0x8250df, 0x087e8b, 0x6e7781,
                0x57606a, 0xc72c41, 0x287c3c, 0x916900, 0x125bca, 0x9a3da5, 0x007e8a, 0x1f2328,
            ]
        };
        Self {
            background: p.workspace,
            foreground: p.text,
            selection: p.accent_tint,
            cursor: p.accent,
            muted: p.text_muted,
            ansi,
        }
    }
}

gpui::actions!(
    project_terminal,
    [Paste, Copy, CopyOrInterrupt, AiTranslate]
);
pub(crate) struct StatusChanged;
impl gpui::EventEmitter<StatusChanged> for TerminalView {}
pub(crate) struct WorkspaceActivity;
impl gpui::EventEmitter<WorkspaceActivity> for TerminalView {}
/// A resolved terminal output path the host should reveal in its own surfaces.
pub(crate) struct OpenFile {
    pub path: PathBuf,
    pub line: Option<usize>,
}

impl OpenFile {
    fn preview_target(&self, root: &Path) -> Option<crate::file_preview::Target> {
        if self.path.extension().is_some_and(|ext| {
            ["exe", "dmg", "pkg", "app"]
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        }) {
            return None;
        }
        Some(crate::file_preview::Target {
            root: Some(root.to_path_buf()),
            path: self.path.to_string_lossy().into_owned(),
            line: self.line,
            end_line: None,
        })
    }
}

impl gpui::EventEmitter<OpenFile> for TerminalView {}
pub(crate) struct SendToChat {
    pub label: String,
    pub content: String,
}
impl gpui::EventEmitter<SendToChat> for TerminalView {}

#[derive(Clone, Default)]
pub(crate) struct TerminalHostContext {
    pub(crate) quick_commands_enabled: bool,
    pub(crate) quick_commands: Vec<(String, String)>,
    pub(crate) ai_provider: Option<provider::Config>,
}

pub(crate) struct EditQuickCommand {
    pub root: PathBuf,
    pub prefill: String,
    pub window: gpui::AnyWindowHandle,
}
impl gpui::EventEmitter<EditQuickCommand> for TerminalView {}
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("ctrl-c", CopyOrInterrupt, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-v", Paste, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-shift-v", Paste, Some("ProjectTerminal")),
        gpui::KeyBinding::new("cmd-v", Paste, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-shift-c", Copy, Some("ProjectTerminal")),
        gpui::KeyBinding::new("cmd-c", Copy, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-k", AiTranslate, Some("ProjectTerminal")),
        gpui::KeyBinding::new("cmd-k", AiTranslate, Some("ProjectTerminal")),
    ]);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Bottom,
    #[default]
    Right,
}

pub(super) const TERMINAL_DEFAULT_HEIGHT: f32 = 240.;
pub(super) const TERMINAL_MIN_HEIGHT: f32 = 120.;
pub(super) const TERMINAL_MAX_HEIGHT: f32 = 640.;
const TERMINAL_DIVIDER_HEIGHT: f32 = 5.;

#[derive(Default)]
pub struct State {
    pub open: bool,
    pub bottom: bool,
    terminals: HashMap<PathBuf, Entity<TerminalView>>,
    finished: HashMap<PathBuf, Entity<TerminalView>>,
    extra: HashMap<PathBuf, Vec<(usize, Entity<TerminalView>)>>,
    active: HashMap<PathBuf, gpui::EntityId>,
    next_number: usize,
    was_bottom_open: bool,
    bottom_closing_until: Option<std::time::Instant>,
    bottom_closing_task: Option<gpui::Task<()>>,
    pub(super) bottom_height: f32,
    pub(super) bottom_resize: Option<(gpui::Pixels, f32)>,
}

impl State {
    pub fn new(position: Position) -> Self {
        Self {
            bottom: position == Position::Bottom,
            bottom_height: TERMINAL_DEFAULT_HEIGHT,
            ..Default::default()
        }
    }

    pub(super) fn bottom_height(&self) -> f32 {
        if self.bottom_height > 0. {
            self.bottom_height
                .clamp(TERMINAL_MIN_HEIGHT, TERMINAL_MAX_HEIGHT)
        } else {
            TERMINAL_DEFAULT_HEIGHT
        }
    }
}

mod ai_command;
mod render;
mod session;
mod view;
mod workspace;

#[cfg(test)]
mod tests;

use ai_command::*;
pub(crate) use session::output_color;
use session::*;
pub(crate) use view::TerminalView;
