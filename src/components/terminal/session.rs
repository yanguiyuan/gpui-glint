//! Native PTY session lifecycle, terminal palette, monospace font selection,
//! keyboard encoding, and output URL/path link resolution.

use crate::theme::ThemePreset;
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as TermPoint},
    sync::FairMutex,
    term::{Term, cell::Flags},
    tty,
    vte::ansi::{Color, Rgb},
};
use std::{
    borrow::Cow,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

pub(super) const CELL_W: f32 = 8.0;
pub(super) const CELL_H: f32 = 19.0;
pub(super) const FONT_SIZE: f32 = 13.0;

static COMPLETION_SEQ: AtomicU64 = AtomicU64::new(1);

/// Explicit shell executable configuration overriding platform defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalShellConfig {
    pub program: String,
    pub args: Vec<String>,
    pub label: String,
}

impl TerminalShellConfig {
    pub fn new(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            label: label.into(),
        }
    }
}

/// Launch options for a [`super::TerminalView`] PTY session.
#[derive(Clone, Debug, Default)]
pub struct TerminalLaunchConfig {
    pub working_directory: Option<PathBuf>,
    pub command: Option<String>,
    pub env: Vec<(String, String)>,
    pub shell: Option<TerminalShellConfig>,
    pub completion_token: Option<String>,
    pub disable_local_path_links: bool,
}

impl TerminalLaunchConfig {
    pub fn new(working_directory: impl Into<PathBuf>) -> Self {
        Self {
            working_directory: Some(working_directory.into()),
            ..Self::default()
        }
    }

    pub fn command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn shell(mut self, shell: TerminalShellConfig) -> Self {
        self.shell = Some(shell);
        self
    }

    pub fn completion_token(mut self, token: impl Into<String>) -> Self {
        self.completion_token = Some(token.into());
        self
    }

    pub fn disable_local_path_links(mut self, disabled: bool) -> Self {
        self.disable_local_path_links = disabled;
        self
    }
}

/// Snapshot of the current logical terminal line and preceding context lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalLineContext {
    pub current_line: String,
    pub preedit: String,
    pub preceding_lines: Vec<String>,
    pub shell_label: String,
}

/// Resolved terminal palette matching a [`ThemePreset`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalColors {
    pub background: u32,
    pub foreground: u32,
    pub selection: u32,
    pub cursor: u32,
    pub muted: u32,
    pub ansi: [u32; 16],
}

impl TerminalColors {
    pub fn for_theme(theme: ThemePreset) -> Self {
        let p = theme.palette();
        let ansi = if theme == ThemePreset::DarkMidnight {
            let t = theme.tokens();
            let code = theme.code_colors();
            [
                t.surface,
                t.danger,
                t.success,
                t.warning_bright,
                t.accent,
                0xffbdc8,
                code.type_name,
                t.text_secondary,
                0x828995,
                t.danger_hover,
                code.string,
                0xffe8a6,
                code.key,
                0xe0c5ff,
                0x9af3ef,
                t.text,
            ]
        } else if theme == ThemePreset::JetBrainsDark {
            let t = theme.tokens();
            let code = theme.code_colors();
            [
                t.surface,
                t.danger,
                code.string,
                t.warning_bright,
                0x56a8f5,
                0xc77dbb,
                code.number,
                t.text_secondary,
                0x6f737a,
                t.danger_hover,
                0x7ec687,
                0xf7d674,
                t.accent_hover,
                0xda9bd0,
                0x4cc9d4,
                t.text,
            ]
        } else if theme == ThemePreset::LiquidGlassDark {
            [
                0x262628, 0xff5e57, 0x32d74b, 0xffd60a, 0x0a84ff, 0xbf5af2, 0x64d2ff, 0xd8d8dc,
                0x6e6e73, 0xff7d77, 0x5be36f, 0xffe24d, 0x409cff, 0xd580ff, 0x8be0ff, 0xf5f5f7,
            ]
        } else if theme == ThemePreset::LiquidGlassLight {
            [
                0x1f242c, 0xc92a22, 0x1a7439, 0x8a5400, 0x0066cc, 0x7e3aa1, 0x006f87, 0x5a6475,
                0x6b778a, 0xd93025, 0x1d7f40, 0x945b00, 0x0060df, 0x8e3ab8, 0x007a94, 0x16191f,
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

pub(super) fn ansi_color(index: usize, colors: TerminalColors) -> u32 {
    match index {
        0..=15 => colors.ansi[index],
        16..=231 => {
            let i = index - 16;
            let v = |n| if n == 0 { 0 } else { 55 + n * 40 };
            (v(i / 36) << 16 | v(i / 6 % 6) << 8 | v(i % 6)) as u32
        }
        232..=255 => {
            let v = 8 + (index - 232) * 10;
            (v << 16 | v << 8 | v) as u32
        }
        257 => colors.background,
        258 => colors.cursor,
        259..=266 => colors.ansi[index - 259],
        268 => colors.muted,
        _ => colors.foreground,
    }
}

pub(super) fn resolve_color(value: Color, colors: TerminalColors) -> u32 {
    match value {
        Color::Spec(rgb) => u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b),
        Color::Indexed(index) => ansi_color(index as usize, colors),
        Color::Named(name) => ansi_color(name as usize, colors),
    }
}

/// Converts an `alacritty_terminal` color value into an RGB hex value for `theme`.
pub fn terminal_output_color(value: Color, theme: ThemePreset) -> u32 {
    resolve_color(value, TerminalColors::for_theme(theme))
}

fn fixed_pitch(widths: &[f32]) -> bool {
    widths.first().is_some_and(|width| {
        width.is_finite()
            && *width > 0.0
            && widths
                .iter()
                .all(|other| other.is_finite() && (*other - *width).abs() < 0.02)
    })
}

pub(super) fn terminal_font(text: &gpui::TextSystem, configured: &str) -> (gpui::Font, f32) {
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
                text.advance(id, gpui::px(FONT_SIZE), ch)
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
        .advance(text.resolve_font(&font), gpui::px(FONT_SIZE), '0')
        .map(|advance| f32::from(advance.width))
        .unwrap_or(CELL_W)
        .max(1.0);
    (font, width)
}

pub(super) fn normalize_working_dir(root: &Path) -> PathBuf {
    let clean = crate::paths::display_path(root);
    let path = PathBuf::from(clean);
    #[cfg(windows)]
    if let Ok(canon) = path.canonicalize() {
        return PathBuf::from(crate::paths::display_path(&canon));
    }
    path
}

#[cfg(not(windows))]
fn enriched_unix_path() -> String {
    let mut parts: Vec<String> = std::env::var_os("PATH")
        .map(|v| {
            std::env::split_paths(&v)
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let mut extras = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/opt/homebrew/sbin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = crate::paths::home_dir() {
        extras.push(home.join(".cargo/bin"));
        extras.push(home.join(".local/bin"));
    }
    for dir in extras {
        if dir.is_dir() {
            let s = dir.to_string_lossy().into_owned();
            if !parts.iter().any(|existing| existing == &s) {
                parts.push(s);
            }
        }
    }
    parts.join(":")
}

/// Wraps `command` so the PTY emits a title completion marker carrying the exit code
/// and waits for acknowledgement before exiting (preventing truncated tail output on ConPTY).
pub fn task_completion_script(command: &str, token: &str, powershell: bool) -> String {
    if powershell {
        format!(
            "& {{ {command} }}; $glintExit = if ($?) {{ if ($null -ne $LASTEXITCODE) {{ $LASTEXITCODE }} else {{ 0 }} }} else {{ if ($LASTEXITCODE) {{ $LASTEXITCODE }} else {{ 1 }} }}; [Console]::Write([char]27 + ']2;{token}:' + $glintExit + [char]7); $null = [Console]::ReadLine(); exit $glintExit"
        )
    } else {
        format!(
            "(\n{command}\n); glint_exit=$?; printf '\\033]2;{token}:%s\\007' \"$glint_exit\"; IFS= read -r glint_ack; exit \"$glint_exit\""
        )
    }
}

pub(super) fn next_completion_token() -> String {
    let seq = COMPLETION_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("glint-term-{}-{seq}", std::process::id())
}

fn build_shell_options(
    config: &TerminalLaunchConfig,
    completion_token: Option<&str>,
) -> Result<(tty::Options, String), String> {
    let mut options = tty::Options::default();
    options.drain_on_exit = true;
    options.env.insert("TERM".into(), "xterm-256color".into());
    options.env.insert("COLORTERM".into(), "truecolor".into());
    #[cfg(windows)]
    {
        options.escape_args = true;
    }
    if let Some(dir) = &config.working_directory {
        options.working_directory = Some(normalize_working_dir(dir));
    }

    if let Some(shell) = &config.shell {
        options.shell = Some(tty::Shell::new(shell.program.clone(), shell.args.clone()));
        for (k, v) in &config.env {
            options.env.insert(k.clone(), v.clone());
        }
        return Ok((options, shell.label.clone()));
    }

    let command_pair = config.command.as_deref().zip(completion_token);

    #[cfg(windows)]
    let label = {
        let mut candidates = Vec::new();
        for name in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(name) {
                candidates.extend([
                    PathBuf::from(&base).join("Git/bin/bash.exe"),
                    PathBuf::from(base).join("Programs/Git/bin/bash.exe"),
                ]);
            }
        }
        if let Some(bash) = candidates.into_iter().find(|path| path.is_file()) {
            let mut args = vec!["-i".into()];
            if let Some((command, token)) = command_pair {
                args.extend(["-c".into(), task_completion_script(command, token, false)]);
            }
            options.shell = Some(tty::Shell::new(bash.to_string_lossy().into_owned(), args));
            options.env.insert("CHERE_INVOKING".into(), "1".into());
            options.env.insert("MSYSTEM".into(), "MINGW64".into());
            "Git Bash".to_owned()
        } else {
            let mut args = vec!["-NoLogo".into()];
            if let Some((command, token)) = command_pair {
                args.extend(["-Command".into(), task_completion_script(command, token, true)]);
            }
            options.shell = Some(tty::Shell::new("powershell.exe".into(), args));
            "PowerShell".to_owned()
        }
    };

    #[cfg(not(windows))]
    let label = {
        options.env.insert("PATH".into(), enriched_unix_path());
        if let Some((command, token)) = command_pair {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            options.shell = Some(tty::Shell::new(
                shell,
                vec!["-lic".into(), task_completion_script(command, token, false)],
            ));
        }
        "Shell".to_owned()
    };

    for (k, v) in &config.env {
        options.env.insert(k.clone(), v.clone());
    }
    Ok((options, label))
}

#[derive(Clone)]
pub(super) struct SessionListener {
    pub wake: async_channel::Sender<()>,
    pub sender: Arc<OnceLock<EventLoopSender>>,
    pub exited: Arc<AtomicBool>,
    pub exit_code: Arc<Mutex<Option<i32>>>,
    pub completion: Option<String>,
    pub size: Arc<Mutex<WindowSize>>,
    pub colors: Arc<Mutex<TerminalColors>>,
}

impl EventListener for SessionListener {
    fn send_event(&self, event: Event) {
        let reply = match event {
            Event::PtyWrite(text) => Some(text),
            Event::Title(title)
                if self
                    .completion
                    .as_ref()
                    .is_some_and(|token| title.starts_with(&format!("{token}:"))) =>
            {
                let code = title
                    .rsplit_once(':')
                    .and_then(|(_, code)| code.parse::<i32>().ok());
                if code.is_some() {
                    *self.exit_code.lock().unwrap() = code;
                    Some("\r".into())
                } else {
                    None
                }
            }
            Event::ColorRequest(index, format) => {
                let color = ansi_color(index, *self.colors.lock().unwrap());
                Some(format(Rgb {
                    r: (color >> 16) as u8,
                    g: (color >> 8) as u8,
                    b: color as u8,
                }))
            }
            Event::TextAreaSizeRequest(format) => Some(format(*self.size.lock().unwrap())),
            Event::ChildExit(status) => {
                *self.exit_code.lock().unwrap() = status.code();
                self.exited.store(true, Ordering::Release);
                None
            }
            Event::Exit => {
                self.exited.store(true, Ordering::Release);
                None
            }
            // Terminal escape sequences must not access the system clipboard.
            _ => None,
        };
        if let (Some(sender), Some(text)) = (self.sender.get(), reply) {
            let _ = sender.send(Msg::Input(text.into_bytes().into()));
        }
        let _ = self.wake.try_send(());
    }
}

struct GridSize {
    columns: usize,
    rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

pub(super) struct TerminalSession {
    pub term: Arc<FairMutex<Term<SessionListener>>>,
    pub sender: EventLoopSender,
    pub listener: SessionListener,
    pub label: String,
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

impl TerminalSession {
    pub(super) fn start(
        config: &TerminalLaunchConfig,
        theme: ThemePreset,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        let (wake, receiver) = async_channel::bounded(1);
        let size = WindowSize {
            num_lines: 28,
            num_cols: 80,
            cell_width: CELL_W as u16,
            cell_height: CELL_H as u16,
        };
        let completion = config
            .completion_token
            .clone()
            .or_else(|| config.command.as_ref().map(|_| next_completion_token()));
        let listener = SessionListener {
            wake,
            sender: Arc::new(OnceLock::new()),
            exited: Arc::new(AtomicBool::new(false)),
            exit_code: Arc::new(Mutex::new(None)),
            completion: completion.clone(),
            size: Arc::new(Mutex::new(size)),
            colors: Arc::new(Mutex::new(TerminalColors::for_theme(theme))),
        };
        let (options, label) = build_shell_options(config, completion.as_deref())?;
        let pty = tty::new(&options, size, 0).map_err(|err| format!("无法启动终端：{err}"))?;
        let term = Arc::new(FairMutex::new(Term::new(
            Default::default(),
            &GridSize {
                columns: 80,
                rows: 28,
            },
            listener.clone(),
        )));
        let event_loop = EventLoop::new(term.clone(), listener.clone(), pty, true, false)
            .map_err(|err| err.to_string())?;
        let sender = event_loop.channel();
        let _ = listener.sender.set(sender.clone());
        let worker = event_loop.spawn();
        let completed = listener.clone();
        std::thread::spawn(move || {
            let _ = worker.join();
            completed.exited.store(true, Ordering::Release);
            let _ = completed.wake.try_send(());
        });
        Ok((
            Self {
                term,
                sender,
                listener,
                label,
            },
            receiver,
        ))
    }

    pub(super) fn input(&self, bytes: Vec<u8>) {
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        let _ = self.sender.send(Msg::Input(Cow::Owned(bytes)));
    }

    pub(super) fn resize(&self, columns: usize, rows: usize, cell_width: f32) {
        let mut size = self.listener.size.lock().unwrap();
        let width = cell_width.round().max(1.0) as u16;
        if usize::from(size.num_cols) == columns
            && usize::from(size.num_lines) == rows
            && size.cell_width == width
        {
            return;
        }
        size.cell_width = width;
        size.num_cols = columns as u16;
        size.num_lines = rows as u16;
        let resized = *size;
        drop(size);
        self.term.lock().resize(GridSize { columns, rows });
        let _ = self.sender.send(Msg::Resize(resized));
    }

    pub(super) fn clear(&self) {
        self.term.lock().selection = None;
        let _ = self.sender.send(Msg::Input(Cow::Borrowed(b"\x0c")));
    }

    pub(super) fn exited(&self) -> bool {
        self.listener.exited.load(Ordering::Acquire)
    }

    pub(super) fn exit_code(&self) -> Option<i32> {
        *self.listener.exit_code.lock().unwrap()
    }

    pub(super) fn capture_line_context(&self, preedit: &str) -> TerminalLineContext {
        let term = self.term.lock();
        let cursor = term.grid().cursor.point;
        let snapshot = terminal_line_snapshot(&term, cursor);
        let first_row = snapshot
            .cells
            .first()
            .map(|(pt, _)| pt.line.0)
            .unwrap_or(cursor.line.0);
        let columns = term.columns();
        let topmost = term.topmost_line().0;
        let start_row = (first_row - 3).max(topmost);
        let mut preceding_lines = Vec::new();
        for row in start_row..first_row {
            let mut text = String::new();
            for col in 0..columns {
                let cell = &term.grid()[Line(row)][Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                text.push(cell.c);
                if let Some(chars) = cell.zerowidth() {
                    text.extend(chars);
                }
            }
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                preceding_lines.push(trimmed.to_owned());
            }
        }
        TerminalLineContext {
            current_line: snapshot.text,
            preedit: preedit.to_owned(),
            preceding_lines,
            shell_label: self.label.clone(),
        }
    }
}

pub(super) struct TerminalLine {
    pub text: String,
    pub offset: usize,
    pub cells: Vec<(TermPoint, Range<usize>)>,
}

pub(super) fn terminal_logical_line<T: EventListener>(
    term: &Term<T>,
    point: TermPoint,
) -> (String, usize) {
    let line = terminal_line_snapshot(term, point);
    (line.text, line.offset)
}

pub(super) fn terminal_line_snapshot<T: EventListener>(
    term: &Term<T>,
    point: TermPoint,
) -> TerminalLine {
    let columns = term.columns();
    let mut first = point.line.0;
    let mut last = first;
    while first > term.topmost_line().0
        && point.line.0 - first < 16
        && term.grid()[Line(first - 1)][Column(columns - 1)]
            .flags
            .contains(Flags::WRAPLINE)
    {
        first -= 1;
    }
    while last < term.bottommost_line().0
        && last - first < 32
        && term.grid()[Line(last)][Column(columns - 1)]
            .flags
            .contains(Flags::WRAPLINE)
    {
        last += 1;
    }
    let mut text = String::new();
    let mut offset = 0;
    let mut cells = Vec::new();
    let mut previous = 0..0;
    for row in first..=last {
        for col in 0..columns {
            let cell = &term.grid()[Line(row)][Column(col)];
            let spacer = cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            if row == point.line.0 && col == point.column.0 {
                offset = if spacer {
                    text.len().saturating_sub(1)
                } else {
                    text.len()
                };
            }
            if !spacer {
                let start = text.len();
                text.push(cell.c);
                if let Some(chars) = cell.zerowidth() {
                    text.extend(chars);
                }
                previous = start..text.len();
            }
            cells.push((TermPoint::new(Line(row), Column(col)), previous.clone()));
        }
    }
    TerminalLine {
        text,
        offset,
        cells,
    }
}

/// Resolved clickable output link inside terminal text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalOutputLink {
    File { path: PathBuf, line: Option<usize> },
    Url(String),
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn file_url_to_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path_part = if let Some(after_host) = rest.strip_prefix("localhost/") {
        format!("/{after_host}")
    } else if rest.starts_with('/') {
        rest.to_owned()
    } else {
        return None;
    };
    let decoded = percent_decode(&path_part);
    #[cfg(windows)]
    if decoded.len() >= 3 && decoded.starts_with('/') && decoded.as_bytes()[2] == b':' {
        return Some(PathBuf::from(&decoded[1..]));
    }
    Some(PathBuf::from(decoded))
}

pub(super) fn output_path(value: &str, root: &Path) -> Option<(PathBuf, Option<usize>)> {
    let mut value = value;
    let mut line = None;
    for _ in 0..2 {
        if let Some((path, number)) = value.rsplit_once(':')
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
        {
            value = path;
            line = number.parse::<usize>().ok();
        }
    }
    if value.starts_with("file://") {
        return Some((file_url_to_path(value)?, line));
    }
    if value.contains("://") || !value.contains(['/', '\\', '.']) {
        return None;
    }
    if let Some(relative) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        return Some((crate::paths::home_dir()?.join(relative), line));
    }
    #[cfg(windows)]
    if value.len() >= 3
        && value.starts_with('/')
        && value.as_bytes()[1].is_ascii_alphabetic()
        && value.as_bytes()[2] == b'/'
    {
        return Some((
            PathBuf::from(format!("{}:{}", &value[1..2], &value[2..])),
            line,
        ));
    }
    let path = PathBuf::from(value);
    Some((
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        },
        line,
    ))
}

pub(super) fn resolve_output_url(text: &str, offset: usize) -> Option<(String, Range<usize>)> {
    if offset >= text.len() {
        return None;
    }
    let mut search = 0;
    while search <= offset && search < text.len() {
        let rest = &text[search..];
        let next_http = rest.find("http://");
        let next_https = rest.find("https://");
        let rel = match (next_http, next_https) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => break,
        };
        let start = search + rel;
        if start > offset {
            break;
        }
        let mut end = start;
        for (i, c) in text[start..].char_indices() {
            if c.is_whitespace()
                || c.is_control()
                || "\"'<>`“”‘’（）【】《》，。；：！？、".contains(c)
            {
                break;
            }
            end = start + i + c.len_utf8();
        }
        while end > start {
            let slice = &text[start..end];
            let Some(last) = slice.chars().next_back() else {
                break;
            };
            let strip = match last {
                '.' | ',' | ';' | ':' | '!' | '?' => true,
                ')' => slice.matches(')').count() > slice.matches('(').count(),
                ']' => slice.matches(']').count() > slice.matches('[').count(),
                '}' => slice.matches('}').count() > slice.matches('{').count(),
                _ => false,
            };
            if strip {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        if offset >= start && offset < end {
            let candidate = &text[start..end];
            let after_scheme = candidate
                .strip_prefix("https://")
                .or_else(|| candidate.strip_prefix("http://"))
                .unwrap_or("");
            if !after_scheme.is_empty()
                && !after_scheme.starts_with('/')
                && !after_scheme.starts_with('?')
            {
                return Some((candidate.to_owned(), start..end));
            }
        }
        search = end.max(start + 7);
    }
    None
}

pub(super) fn resolve_output_link(
    text: &str,
    offset: usize,
    root: &Path,
) -> Option<(PathBuf, Range<usize>, Option<usize>)> {
    if offset >= text.len() {
        return None;
    }
    let boundary = |c: char| c.is_whitespace() || "\"'`<>|=()[]{}，；,;".contains(c);
    let mut starts = vec![0];
    let mut ends = Vec::new();
    for (index, c) in text.char_indices() {
        if boundary(c) {
            if index + c.len_utf8() <= offset {
                starts.push(index + c.len_utf8());
            } else if index > offset {
                ends.push(index);
                if ends.len() >= 8 {
                    break;
                }
            }
        }
    }
    ends.push(text.len());
    starts.retain(|start| offset.saturating_sub(*start) <= 260);
    if starts.len() > 8 {
        starts.drain(..starts.len() - 8);
    }
    let mut candidates = Vec::new();
    for start in starts {
        for &end in &ends {
            if end <= offset || end.saturating_sub(start) > 320 {
                continue;
            }
            let raw = text[start..end].trim_end_matches(['.', '。', '：', ':']);
            if !raw.is_empty() && offset < start + raw.len() {
                candidates.push((start, start + raw.len(), raw));
            }
        }
    }
    candidates.sort_by_key(|(start, end, _)| std::cmp::Reverse(end - start));
    for (start, end, raw) in candidates {
        if let Some((path, line)) = output_path(raw, root)
            && path.exists()
        {
            return Some((path, start..end, line));
        }
    }
    None
}

pub(super) fn resolve_output_target(
    text: &str,
    offset: usize,
    root: &Path,
    allow_local_paths: bool,
) -> Option<(TerminalOutputLink, Range<usize>)> {
    if let Some((url, range)) = resolve_output_url(text, offset) {
        return Some((TerminalOutputLink::Url(url), range));
    }
    if !allow_local_paths {
        return None;
    }
    resolve_output_link(text, offset, root)
        .map(|(path, range, line)| (TerminalOutputLink::File { path, line }, range))
}

/// Encodes a GPUI key name and modifier state into terminal VT/ANSI input bytes.
pub(super) fn key_bytes(
    key: &str,
    control: bool,
    alt: bool,
    shift: bool,
    application: bool,
) -> Option<Vec<u8>> {
    let sequence = match key {
        "enter" => "\r",
        "backspace" => {
            if alt {
                "\x1b\x7f"
            } else {
                "\x7f"
            }
        }
        "escape" => "\x1b",
        "tab" => {
            if shift {
                "\x1b[Z"
            } else {
                "\t"
            }
        }
        "up" => {
            if application {
                "\x1bOA"
            } else {
                "\x1b[A"
            }
        }
        "down" => {
            if application {
                "\x1bOB"
            } else {
                "\x1b[B"
            }
        }
        "right" => {
            if application {
                "\x1bOC"
            } else {
                "\x1b[C"
            }
        }
        "left" => {
            if application {
                "\x1bOD"
            } else {
                "\x1b[D"
            }
        }
        "home" => "\x1b[H",
        "end" => "\x1b[F",
        "delete" => "\x1b[3~",
        "pageup" => "\x1b[5~",
        "pagedown" => "\x1b[6~",
        _ if control && key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => {
            return Some(vec![key.as_bytes()[0].to_ascii_lowercase() - b'a' + 1]);
        }
        "space" if control => return Some(vec![0]),
        _ if alt && key.chars().count() == 1 => return Some(format!("\x1b{key}").into_bytes()),
        _ => return None,
    };
    Some(sequence.as_bytes().to_vec())
}
