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

gpui::actions!(project_terminal, [Paste, Copy, CopyOrInterrupt]);
pub(super) struct StatusChanged;
impl gpui::EventEmitter<StatusChanged> for TerminalView {}
pub(super) struct WorkspaceActivity;
impl gpui::EventEmitter<WorkspaceActivity> for TerminalView {}
/// A resolved terminal output path the host should reveal in its own surfaces.
pub(super) struct OpenFile {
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
pub(super) struct SendToChat {
    pub label: String,
    pub content: String,
}
impl gpui::EventEmitter<SendToChat> for TerminalView {}
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("ctrl-c", CopyOrInterrupt, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-v", Paste, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-shift-v", Paste, Some("ProjectTerminal")),
        gpui::KeyBinding::new("cmd-v", Paste, Some("ProjectTerminal")),
        gpui::KeyBinding::new("ctrl-shift-c", Copy, Some("ProjectTerminal")),
        gpui::KeyBinding::new("cmd-c", Copy, Some("ProjectTerminal")),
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

#[cfg(windows)]
fn git_bash_startup(bash: &Path) -> Result<(Vec<String>, PathBuf), String> {
    let base = bash
        .parent()
        .and_then(Path::parent)
        .ok_or("Git Bash 路径无效")?;
    let git = [
        base.join("cmd/git.exe"),
        base.join("bin/git.exe"),
        base.join("mingw64/bin/git.exe"),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .ok_or("Git Bash 安装中找不到 Git 可执行文件")?;
    let git = crate::executable::resolve(&git.to_string_lossy(), base);
    let directory =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("无法定位本机应用数据目录")?)
            .join("Glint/terminal");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let directory = directory.canonicalize().map_err(|e| e.to_string())?;
    let path = directory.join("git-bash-init.bash");
    let before = crate::atomic_file::current(&path)?;
    let content = include_str!("../assets/git-bash-init.bash");
    if before.as_deref() != Some(content) {
        if let Err(error) = crate::atomic_file::replace(&path, before.as_deref(), content) {
            if crate::atomic_file::current(&path)?.as_deref() != Some(content) {
                return Err(error);
            }
        }
    }
    // Bash accepts DOS paths with forward slashes; strip extended-path prefixes.
    let rc = path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    Ok((
        vec!["--rcfile".into(), rc, "-i".into()],
        git.parent().unwrap().into(),
    ))
}

#[cfg(all(test, windows))]
fn shell_options(root: &Path) -> Result<(tty::Options, String), String> {
    shell_options_with_command(root, None)
}

fn normalize_terminal_working_dir(root: &Path) -> PathBuf {
    let clean = gpui_glint::paths::display_path(root);
    let path = PathBuf::from(clean);
    #[cfg(windows)]
    if let Ok(canon) = path.canonicalize() {
        return PathBuf::from(gpui_glint::paths::display_path(&canon));
    }
    path
}

fn shell_options_with_command(
    root: &Path,
    command: Option<(&str, &str)>,
) -> Result<(tty::Options, String), String> {
    let mut options = tty::Options::default();
    options.drain_on_exit = true;
    options.env.insert("TERM".into(), "xterm-256color".into());
    options.env.insert("COLORTERM".into(), "truecolor".into());
    #[cfg(windows)]
    {
        options.escape_args = true;
    }
    if let Ok(remote) = ssh_project::Remote::from_path(root) {
        let mut args = vec!["-tt".into()];
        if let Some(port) = remote.port {
            args.extend(["-p".into(), port.to_string()]);
        }
        let launch = if let Some((command, token)) = command {
            let command = task_script(command, token, false);
            format!(
                "cd -- {} && exec \"${{SHELL:-/bin/sh}}\" -lic {}",
                ssh_project::quote(&remote.directory),
                ssh_project::quote(&command)
            )
        } else {
            format!(
                "cd -- {} && exec \"${{SHELL:-/bin/sh}}\" -l",
                ssh_project::quote(&remote.directory)
            )
        };
        args.extend([remote.target, launch]);
        options.shell = Some(tty::Shell::new("ssh".into(), args));
        return Ok((options, "SSH".into()));
    }
    options.working_directory = Some(normalize_terminal_working_dir(root));
    #[cfg(windows)]
    {
        let git = crate::executable::resolve("git", root);
        let mut candidates = Vec::new();
        if let Some(base) = git.parent().and_then(Path::parent) {
            candidates.extend([base.join("bin/bash.exe"), base.join("usr/bin/bash.exe")]);
            if let Some(parent) = base.parent() {
                candidates.push(parent.join("bin/bash.exe"));
            }
        }
        for name in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(name) {
                candidates.extend([
                    PathBuf::from(&base).join("Git/bin/bash.exe"),
                    PathBuf::from(base).join("Programs/Git/bin/bash.exe"),
                ]);
            }
        }
        if let Some(bash) = candidates.into_iter().find(|path| path.is_file()) {
            let bash = crate::executable::resolve(&bash.to_string_lossy(), root);
            let (mut args, git_bin) = git_bash_startup(&bash)?;
            if let Some((command, token)) = command {
                args.extend(["-c".into(), task_script(command, token, false)]);
            }
            options.shell = Some(tty::Shell::new(bash.to_string_lossy().into_owned(), args));
            options.env.insert(
                "GLINT_NATIVE_GIT_BIN".into(),
                git_bin.to_string_lossy().into_owned(),
            );
            options.env.insert("CHERE_INVOKING".into(), "1".into());
            options.env.insert("MSYSTEM".into(), "MINGW64".into());
            return Ok((options, "Git Bash".into()));
        }
        let mut args = vec!["-NoLogo".into()];
        if let Some((command, token)) = command {
            args.extend(["-Command".into(), task_script(command, token, true)]);
        }
        options.shell = Some(tty::Shell::new("powershell.exe".into(), args));
        return Ok((options, "PowerShell".into()));
    }
    #[cfg(not(windows))]
    {
        // A Finder-launched instance starts with launchd's PATH, which hides
        // toolchains installed by rustup, Homebrew or mise.
        options.env.insert(
            "PATH".into(),
            crate::user_path::env_value().to_string_lossy().into_owned(),
        );
        if let Some((command, token)) = command {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            options.shell = Some(tty::Shell::new(
                shell,
                vec!["-lic".into(), task_script(command, token, false)],
            ));
        }
        Ok((options, "Shell".into()))
    }
}

// Wait for the terminal parser to acknowledge the completion marker before
// exiting. ConPTY can otherwise close before the final output reaches the view.
fn task_script(command: &str, token: &str, powershell: bool) -> String {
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

#[derive(Clone)]
struct Listener {
    wake: async_channel::Sender<()>,
    sender: Arc<OnceLock<EventLoopSender>>,
    exited: Arc<AtomicBool>,
    exit_code: Arc<Mutex<Option<i32>>>,
    completion: Option<String>,
    size: Arc<Mutex<WindowSize>>,
    colors: Arc<Mutex<TerminalColors>>,
}
impl EventListener for Listener {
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
            // Terminal escape sequences must not read/write the system clipboard.
            _ => None,
        };
        if let (Some(sender), Some(text)) = (self.sender.get(), reply) {
            let _ = sender.send(Msg::Input(text.into_bytes().into()));
        }
        let _ = self.wake.try_send(());
    }
}

struct Size {
    columns: usize,
    rows: usize,
}
impl Dimensions for Size {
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
struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    listener: Listener,
    #[allow(dead_code)] // Read in unit tests.
    label: String,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}
impl Session {
    #[cfg(all(test, windows))]
    fn start(
        root: &Path,
        theme: ThemePreset,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        Self::start_command(root, theme, None)
    }
    fn start_command(
        root: &Path,
        theme: ThemePreset,
        command: Option<&str>,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        let (wake, receiver) = async_channel::bounded(1);
        let size = WindowSize {
            num_lines: 28,
            num_cols: 80,
            cell_width: CELL_W as u16,
            cell_height: CELL_H as u16,
        };
        let completion = command.map(|_| format!("glint-action-{}", uuid::Uuid::new_v4()));
        let listener = Listener {
            wake,
            sender: Arc::new(OnceLock::new()),
            exited: Arc::new(AtomicBool::new(false)),
            exit_code: Arc::new(Mutex::new(None)),
            completion: completion.clone(),
            size: Arc::new(Mutex::new(size)),
            colors: Arc::new(Mutex::new(TerminalColors::for_theme(theme))),
        };
        let (mut options, label) =
            shell_options_with_command(root, command.zip(completion.as_deref()))?;
        if label != "SSH" {
            crate::vault_environment::with_variables(|name, value| {
                options.env.insert(name.to_owned(), value.to_owned());
            });
        }
        let pty =
            tty::new(&options, size, 0).map_err(|error| format!("无法启动项目终端：{error}"))?;
        let term = Arc::new(FairMutex::new(Term::new(
            Default::default(),
            &Size {
                columns: 80,
                rows: 28,
            },
            listener.clone(),
        )));
        let event_loop = EventLoop::new(term.clone(), listener.clone(), pty, true, false)
            .map_err(|error| error.to_string())?;
        let sender = event_loop.channel();
        let _ = listener.sender.set(sender.clone());
        let worker = event_loop.spawn();
        // Reap the loop and release its PTY even after the child exits naturally.
        let completed = listener.clone();
        std::thread::spawn(move || {
            // Dropping the returned loop releases the PTY and its child tree.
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
    fn input(&self, bytes: Vec<u8>) {
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        let _ = self.sender.send(Msg::Input(Cow::Owned(bytes)));
    }
    fn resize(&self, columns: usize, rows: usize, cell_width: f32) {
        let mut size = self.listener.size.lock().unwrap();
        let width = cell_width.round().max(1.) as u16;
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
        // The parser may request the size while holding the terminal lock.
        // Release the size mutex before taking that lock on the UI thread.
        drop(size);
        self.term.lock().resize(Size { columns, rows });
        let _ = self.sender.send(Msg::Resize(resized));
    }
}

fn ansi_color(index: usize, colors: TerminalColors) -> u32 {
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
fn color(value: Color, colors: TerminalColors) -> u32 {
    match value {
        Color::Spec(rgb) => u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b),
        Color::Indexed(index) => ansi_color(index as usize, colors),
        Color::Named(name) => ansi_color(name as usize, colors),
    }
}

pub(super) fn output_color(value: Color, theme: ThemePreset) -> u32 {
    color(value, TerminalColors::for_theme(theme))
}

// Use grid cells rather than screen text offsets so wide characters, scrollback,
// ANSI styling and soft-wrapped paths retain the correct click position.
fn terminal_logical_line<T: EventListener>(term: &Term<T>, point: TermPoint) -> (String, usize) {
    let line = terminal_line_snapshot(term, point);
    (line.text, line.offset)
}

struct TerminalLine {
    text: String,
    offset: usize,
    cells: Vec<(TermPoint, Range<usize>)>,
}

fn terminal_line_snapshot<T: EventListener>(term: &Term<T>, point: TermPoint) -> TerminalLine {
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

fn output_path(value: &str, root: &Path) -> Option<(PathBuf, Option<usize>)> {
    let mut value = value;
    // `path:line:column` carries its numbers outside the file name, so strip
    // them right-to-left and keep the last one: a drive letter like `C:` never
    // parses as a number, so native absolute paths survive the strip.
    let mut line = None;
    for _ in 0..2 {
        if let Some((path, number)) = value.rsplit_once(':') {
            if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
                value = path;
                line = number.parse::<usize>().ok();
            }
        }
    }
    if value.starts_with("file://") {
        return Some((reqwest::Url::parse(value).ok()?.to_file_path().ok()?, line));
    }
    if value.contains("://") || !value.contains(['/', '\\', '.']) {
        return None;
    }
    if let Some(relative) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        return Some((
            PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?)
                .join(relative),
            line,
        ));
    }
    // Git Bash emits /c/... alongside native C:\... paths.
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum OutputLink {
    File { path: PathBuf, line: Option<usize> },
    Url(String),
}

fn resolve_output_url(text: &str, offset: usize) -> Option<(String, Range<usize>)> {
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

fn resolve_output_target(
    text: &str,
    offset: usize,
    root: &Path,
) -> Option<(OutputLink, Range<usize>)> {
    if let Some((url, range)) = resolve_output_url(text, offset) {
        return Some((OutputLink::Url(url), range));
    }
    resolve_output_link(text, offset, root)
        .map(|(path, range, line)| (OutputLink::File { path, line }, range))
}

// Resolve on the background executor. Trying bounded, longest-first spans also
// handles unquoted paths containing spaces without guessing where the name ends.
#[cfg(test)]
fn resolve_output_path(text: &str, offset: usize, root: &Path) -> Option<(PathBuf, Option<usize>)> {
    resolve_output_link(text, offset, root).map(|(path, _, line)| (path, line))
}

fn resolve_output_link(
    text: &str,
    offset: usize,
    root: &Path,
) -> Option<(PathBuf, Range<usize>, Option<usize>)> {
    if offset >= text.len() || crate::ssh_project::is_remote(root) {
        return None;
    }
    let boundary = |c: char| c.is_whitespace() || "\"'`<>|=()[]{}，；,;".contains(c);
    let mut starts = vec![0];
    let mut ends = Vec::new();
    for (index, c) in text.char_indices() {
        if boundary(c) {
            if index + c.len_utf8() <= offset {
                starts.push(index + c.len_utf8());
            }
            if index > offset {
                ends.push(index);
            }
        }
    }
    ends.push(text.len());
    let mut spans: Vec<_> = starts
        .into_iter()
        .rev()
        .take(32)
        .flat_map(|start| ends.iter().take(32).map(move |&end| (start, end)))
        .collect();
    spans.sort_by_key(|&(start, end)| std::cmp::Reverse(end - start));
    for (start, end) in spans {
        let raw = &text[start..end];
        for value in [
            raw.trim(),
            raw.trim_start_matches(boundary)
                .trim_end_matches(|c: char| boundary(c) || c == '.' || c == ':'),
        ] {
            if value.is_empty() {
                continue;
            }
            let begin = start + raw.find(value)?;
            if offset < begin || offset >= begin + value.len() {
                continue;
            }
            if let Some((path, line)) = output_path(value, root) {
                if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() || meta.is_dir()) {
                    return Some((path, begin..begin + value.len(), line));
                }
            }
        }
    }
    None
}

struct TerminalContextMenu {
    window_id: gpui::WindowId,
    position: gpui::Point<gpui::Pixels>,
    resolved: Option<OutputLink>,
    selected: Option<String>,
    saved: Vec<(String, String)>,
}

pub(super) struct TerminalView {
    root: PathBuf,
    font: gpui::Font,
    configured_font: SharedString,
    cell_width: f32,
    theme: ThemePreset,
    session: Option<Session>,
    focus: FocusHandle,
    _task: Option<Task<()>>,
    error: Option<String>,
    preedit: String,
    bounds: gpui::Bounds<gpui::Pixels>,
    dragging: bool,
    exit_notified: bool,
    stop_requested: bool,
    command_output: bool,
    hover_point: Option<TermPoint>,
    hover_cells: HashSet<(i32, usize)>,
    hover_revision: u64,
    hover_task: Option<Task<()>>,
    owner: Option<gpui::WeakEntity<AgentWorkspace>>,
    context_menu: Option<TerminalContextMenu>,
}
impl TerminalView {
    fn new(root: PathBuf, theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        Self::new_with_command(root, theme, None, cx)
    }
    pub(super) fn new_action(
        root: PathBuf,
        command: String,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_command(root, theme, Some(command), cx)
    }
    fn new_with_command(
        root: PathBuf,
        theme: ThemePreset,
        command: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let configured_font = gpui_glint::code_font::family();
        let (font, cell_width) = terminal_font(cx.text_system(), &configured_font);
        let command_output = command.is_some();
        let session_root = root.clone();
        let start = cx
            .background_executor()
            .spawn(async move { Session::start_command(&root, theme, command.as_deref()) });
        let task = cx.spawn(async move |weak, cx| {
            let receiver = match start.await {
                Ok((session, receiver)) => {
                    if weak
                        .update(cx, |this, cx| {
                            *session.listener.colors.lock().unwrap() =
                                TerminalColors::for_theme(this.theme);
                            if this.stop_requested {
                                let _ = session.sender.send(Msg::Shutdown);
                            }
                            this.session = Some(session);
                            cx.emit(StatusChanged);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                    receiver
                }
                Err(error) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.error = Some(error);
                        cx.emit(StatusChanged);
                        cx.notify();
                    });
                    return;
                }
            };
            while receiver.recv().await.is_ok() {
                if weak
                    .update(cx, |this, cx| {
                        this.clear_path_hover();
                        if this.command_output {
                            cx.emit(WorkspaceActivity);
                        }
                        if !this.exit_notified
                            && this
                                .session
                                .as_ref()
                                .is_some_and(|s| s.listener.exited.load(Ordering::Acquire))
                        {
                            this.exit_notified = true;
                            cx.emit(StatusChanged);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            root: session_root,
            font,
            configured_font,
            cell_width,
            theme,
            session: None,
            focus: cx.focus_handle(),
            _task: Some(task),
            error: None,
            preedit: String::new(),
            bounds: Default::default(),
            dragging: false,
            exit_notified: false,
            stop_requested: false,
            command_output,
            hover_point: None,
            hover_cells: HashSet::new(),
            hover_revision: 0,
            hover_task: None,
            owner: None,
            context_menu: None,
        }
    }
    pub(super) fn set_owner(&mut self, owner: gpui::WeakEntity<AgentWorkspace>) {
        self.owner = Some(owner);
    }
    fn run_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let command = command.trim();
        if command.is_empty() {
            return;
        }
        self.command_output = true;
        cx.emit(WorkspaceActivity);
        session.input(format!("{command}\r").into_bytes());
        cx.notify();
    }
    pub(super) fn busy(&self) -> bool {
        self.error.is_none()
            && !self
                .session
                .as_ref()
                .is_some_and(|s| s.listener.exited.load(Ordering::Acquire))
    }
    pub(super) fn completed_successfully(&self) -> bool {
        self.error.is_none()
            && !self.stop_requested
            && self.session.as_ref().is_some_and(|session| {
                session.listener.exited.load(Ordering::Acquire)
                    && *session.listener.exit_code.lock().unwrap() == Some(0)
            })
    }
    pub(super) fn background_task_state(&self) -> gpui_glint::components::BackgroundTaskState {
        use gpui_glint::components::BackgroundTaskState as State;
        if self.busy() {
            State::Running
        } else if self.stop_requested {
            State::Cancelled
        } else if self.completed_successfully() {
            State::Completed
        } else if self.error.is_some()
            || self.session.as_ref().is_some_and(|s| {
                s.listener
                    .exit_code
                    .lock()
                    .unwrap()
                    .is_some_and(|code| code != 0)
            })
        {
            State::Failed
        } else {
            State::Finished
        }
    }
    pub(super) fn status(&self) -> String {
        if self.error.is_some() {
            return "启动失败".into();
        }
        if let Some(session) = &self.session {
            if session.listener.exited.load(Ordering::Acquire) {
                if self.stop_requested {
                    return "已停止".into();
                }
                return session
                    .listener
                    .exit_code
                    .lock()
                    .unwrap()
                    .map(|code| {
                        format!(
                            "{} · 退出码 {code}",
                            if code == 0 {
                                "已完成"
                            } else {
                                "运行失败"
                            }
                        )
                    })
                    .unwrap_or_else(|| "已退出".into());
            }
        }
        if self.stop_requested {
            "正在停止…".into()
        } else {
            "运行中…".into()
        }
    }
    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop_requested = true;
        if let Some(session) = &self.session {
            let _ = session.sender.send(Msg::Shutdown);
        }
        cx.notify();
    }
    pub(super) fn copy_output(&self, cx: &mut App) {
        if let Some(session) = &self.session {
            let term = session.term.lock();
            let text = term.bounds_to_string(
                TermPoint::new(term.topmost_line(), Column(0)),
                TermPoint::new(term.bottommost_line(), Column(term.columns() - 1)),
            );
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }
    pub(super) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            if let Some(session) = &self.session {
                *session.listener.colors.lock().unwrap() = TerminalColors::for_theme(theme);
            }
            cx.notify();
        }
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let (Some(session), Some(text)) = (
            &self.session,
            cx.read_from_clipboard().and_then(|item| item.text()),
        ) {
            let text = text.replace('\x1b', "").replace("\r\n", "\n");
            let bracketed = session
                .term
                .lock()
                .mode()
                .contains(TermMode::BRACKETED_PASTE);
            self.command_output = !bracketed && text.contains(['\r', '\n']);
            if self.command_output {
                cx.emit(WorkspaceActivity);
            }
            session.input(if bracketed {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.replace('\n', "\r").into_bytes()
            });
            cx.notify();
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self
            .session
            .as_ref()
            .and_then(|s| s.term.lock().selection_to_string())
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }
    fn copy_or_interrupt(&mut self, _: &CopyOrInterrupt, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let selected = session
                .term
                .lock()
                .selection_to_string()
                .filter(|text| !text.is_empty());
            if let Some(text) = selected {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            } else {
                self.command_output = true;
                cx.emit(WorkspaceActivity);
                session.input(vec![3]);
            }
        }
    }
    fn key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.context_menu.is_some() && event.keystroke.key == "escape" {
            self.context_menu = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !self.preedit.is_empty() {
            cx.propagate();
            return;
        }
        let key = &event.keystroke;
        self.command_output = key.key == "enter";
        if self.command_output {
            cx.emit(WorkspaceActivity);
        }
        if (key.modifiers.platform || key.modifiers.control) && key.key == "v" {
            self.paste(&Paste, window, cx);
            cx.stop_propagation();
            return;
        }
        if (key.modifiers.platform || key.modifiers.control && key.modifiers.shift)
            && key.key == "c"
        {
            self.copy(&Copy, window, cx);
            cx.stop_propagation();
            return;
        }
        if key.modifiers.control && !key.modifiers.shift && !key.modifiers.alt && key.key == "c" {
            self.copy_or_interrupt(&CopyOrInterrupt, window, cx);
            cx.stop_propagation();
            return;
        }
        let application = self
            .session
            .as_ref()
            .is_some_and(|session| session.term.lock().mode().contains(TermMode::APP_CURSOR));
        let bytes = key_bytes(
            &key.key,
            key.modifiers.control,
            key.modifiers.alt,
            key.modifiers.shift,
            application,
        );
        if let Some(bytes) = bytes {
            if let Some(session) = &self.session {
                session.input(bytes);
            }
            cx.stop_propagation();
            cx.notify();
        } else {
            cx.propagate();
        }
    }
    fn grid_point(&self, position: gpui::Point<gpui::Pixels>) -> TermPoint {
        let offset = self
            .session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().display_offset());
        let columns = (f32::from(self.bounds.size.width) / self.cell_width).max(2.) as usize;
        let rows = (f32::from(self.bounds.size.height) / CELL_H).max(1.) as usize;
        let col = ((f32::from(position.x - self.bounds.left()) / self.cell_width).max(0.) as usize)
            .min(columns - 1);
        let row =
            ((f32::from(position.y - self.bounds.top()) / CELL_H).max(0.) as usize).min(rows - 1);
        TermPoint::new(Line(row as i32 - offset as i32), Column(col))
    }

    fn reveal_output_path(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.dragging = false;
        let Some(session) = &self.session else {
            return;
        };
        if !self.bounds.contains(&position) {
            return;
        }
        let point = self.grid_point(position);
        let (text, offset) = terminal_logical_line(&session.term.lock(), point);
        let root = self.root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { resolve_output_target(&text, offset, &root) });
        cx.spawn(async move |weak, cx| {
            if let Some((link, _)) = work.await {
                match link {
                    OutputLink::Url(url) => {
                        let _ = cx.update(|cx| cx.open_url(&url));
                    }
                    OutputLink::File { path, line } => {
                        // The host owns the editor surfaces, so the terminal only
                        // reports what it resolved instead of revealing it directly.
                        let _ = weak.update(cx, |_, cx| cx.emit(OpenFile { path, line }));
                    }
                }
            }
        })
        .detach();
    }

    fn build_context_menu_entries(
        weak: gpui::WeakEntity<Self>,
        root: &Path,
        owner: Option<gpui::WeakEntity<AgentWorkspace>>,
        resolved: Option<OutputLink>,
        selected: Option<String>,
        saved: Vec<(String, String)>,
    ) -> Vec<gpui_glint::components::PopupMenuEntry> {
        use gpui_glint::components::{PopupMenuAction, PopupMenuEntry};
        let mut items: Vec<PopupMenuEntry> = Vec::new();
        let close = |entity: &gpui::WeakEntity<Self>, cx: &mut App| {
            let _ = entity.update(cx, |this, cx| {
                this.context_menu = None;
                cx.notify();
            });
        };
        if let Some(OutputLink::Url(url)) = resolved {
            let open_url = url.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-open-url", "在浏览器中打开", move |_, cx| {
                    close(&entity, cx);
                    cx.open_url(&open_url);
                })
                .into(),
            );
            let copy_url = url;
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-copy-url", "复制链接", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_url.clone()));
                })
                .into(),
            );
        } else if let Some(OutputLink::File { path, line }) = resolved {
            let reveal_path = path.clone();
            let reveal_label = if cfg!(target_os = "macos") {
                "在访达中显示"
            } else if cfg!(target_os = "windows") {
                "在文件资源管理器中显示"
            } else {
                "在文件管理器中显示"
            };
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-reveal", reveal_label, move |_, cx| {
                    close(&entity, cx);
                    cx.reveal_path(&reveal_path);
                })
                .into(),
            );
            let open_file = OpenFile {
                path: path.clone(),
                line,
            };
            if open_file.preview_target(root).is_some() {
                let emit_path = path.clone();
                let entity = weak.clone();
                items.push(
                    PopupMenuAction::new("terminal-ctx-open", "在编辑器中打开", move |_, cx| {
                        let _ = entity.update(cx, |this, cx| {
                            this.context_menu = None;
                            cx.emit(OpenFile {
                                path: emit_path.clone(),
                                line,
                            });
                            cx.notify();
                        });
                    })
                    .into(),
                );
            }
            let copy_path = path.to_string_lossy().into_owned();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-copy-path", "复制路径", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.clone()));
                })
                .into(),
            );
        }
        if let Some(text) = &selected {
            if !items.is_empty() {
                items.push(PopupMenuEntry::Separator);
            }
            let copy_text = text.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-copy", "复制", move |_, cx| {
                    close(&entity, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_text.clone()));
                })
                .into(),
            );
            let send_text = text.clone();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-send-to-chat", "发送到对话", move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.context_menu = None;
                        cx.emit(SendToChat {
                            label: "终端输出.txt".into(),
                            content: send_text.clone(),
                        });
                        cx.notify();
                    });
                })
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(PopupMenuEntry::Separator);
        }
        let entity = weak.clone();
        items.push(
            PopupMenuAction::new("terminal-ctx-paste", "粘贴", move |window, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.context_menu = None;
                    this.paste(&Paste, window, cx);
                    cx.notify();
                });
            })
            .into(),
        );
        if let Some(owner) = owner {
            items.push(PopupMenuEntry::Separator);
            items.push(PopupMenuEntry::Heading("快捷指令".into()));
            for (idx, (name, command)) in saved.into_iter().take(12).enumerate() {
                let entity = weak.clone();
                let run_cmd = command.clone();
                items.push(
                    PopupMenuAction::new(
                        format!("terminal-ctx-quick-run-{idx}"),
                        name,
                        move |_, cx| {
                            let _ = entity.update(cx, |this, cx| {
                                this.context_menu = None;
                                this.run_command(&run_cmd, cx);
                                cx.notify();
                            });
                        },
                    )
                    .detail(command)
                    .into(),
                );
            }
            let single_line = selected
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.contains(['\0', '\n', '\r']))
                .map(str::to_owned);
            let save_label = if single_line.is_some() {
                "保存为快捷指令…"
            } else {
                "新建快捷指令…"
            };
            let prefill = single_line.unwrap_or_default();
            let action_root = root.to_path_buf();
            let entity = weak.clone();
            items.push(
                PopupMenuAction::new("terminal-ctx-quick-save", save_label, move |window, cx| {
                    close(&entity, cx);
                    let _ = owner.update(cx, |host, cx| {
                        host.edit_project_action_with_command(
                            action_root.clone(),
                            prefill.clone(),
                            window,
                            cx,
                        );
                    });
                })
                .into(),
            );
        }
        items
    }

    fn open_context_menu(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_glint::components::open_context_popup;
        let Some(session) = &self.session else {
            return;
        };
        self.context_menu = None;
        // Compute grid_point before locking session.term because grid_point locks it too.
        let point = self
            .bounds
            .contains(&position)
            .then(|| self.grid_point(position));
        let (line_snapshot, selected) = {
            let term = session.term.lock();
            let line_snapshot = point.map(|point| terminal_logical_line(&term, point));
            let selected = term.selection_to_string().filter(|s| !s.is_empty());
            (line_snapshot, selected)
        };
        let root = self.root.clone();
        let owner = self.owner.clone();
        let saved = owner
            .as_ref()
            .and_then(|owner| {
                owner
                    .read_with(cx, |host, _| host.quick_commands_for_project(&root))
                    .ok()
            })
            .unwrap_or_default();
        let handle = window.window_handle();
        let resolve_root = root.clone();
        let work = cx.background_executor().spawn(async move {
            line_snapshot
                .and_then(|(text, offset)| resolve_output_target(&text, offset, &resolve_root))
        });
        cx.spawn(async move |weak, cx| {
            let resolved = work.await.map(|(link, _)| link);
            let _ = cx.update_window(handle, |_, window, cx| {
                let items = Self::build_context_menu_entries(
                    weak.clone(),
                    &root,
                    owner.clone(),
                    resolved.clone(),
                    selected.clone(),
                    saved.clone(),
                );
                if !open_context_popup(items, position, window, cx) {
                    let window_id = window.window_handle().window_id();
                    let _ = weak.update(cx, |this, cx| {
                        this.context_menu = Some(TerminalContextMenu {
                            window_id,
                            position,
                            resolved,
                            selected,
                            saved,
                        });
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn context_menu_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = self.context_menu.as_ref()?;
        if state.window_id != window.window_handle().window_id() {
            return None;
        }
        let items = Self::build_context_menu_entries(
            cx.weak_entity(),
            &self.root,
            self.owner.clone(),
            state.resolved.clone(),
            state.selected.clone(),
            state.saved.clone(),
        );
        let menu = gpui_glint::components::context_menu_surface_with_preferences(
            "terminal-context-menu",
            self.theme,
            240.,
            cx,
        )
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.context_menu = None;
            cx.notify();
        }))
        .children(items.into_iter().map(|entry| entry.render(self.theme)));
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(state.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(80)
            .into_any_element(),
        )
    }

    fn clear_path_hover(&mut self) {
        self.hover_revision = self.hover_revision.wrapping_add(1);
        self.hover_task = None;
        self.hover_point = None;
        self.hover_cells.clear();
    }

    fn update_path_hover(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if !self.bounds.contains(&position) {
            if self.hover_point.is_some() {
                self.clear_path_hover();
                cx.notify();
            }
            return;
        }
        let point = self.grid_point(position);
        if self.hover_point == Some(point)
            || self.hover_cells.contains(&(point.line.0, point.column.0))
        {
            return;
        }
        self.clear_path_hover();
        self.hover_point = Some(point);
        let Some(session) = &self.session else {
            return;
        };
        let snapshot = terminal_line_snapshot(&session.term.lock(), point);
        let root = self.root.clone();
        let revision = self.hover_revision;
        self.hover_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            let cells = cx
                .background_executor()
                .spawn(async move {
                    let Some((_, range)) =
                        resolve_output_target(&snapshot.text, snapshot.offset, &root)
                    else {
                        return HashSet::new();
                    };
                    snapshot
                        .cells
                        .into_iter()
                        .filter_map(|(point, bytes)| {
                            (bytes.start < range.end && bytes.end > range.start)
                                .then_some((point.line.0, point.column.0))
                        })
                        .collect()
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.hover_revision == revision {
                    if let Some(task) = this.hover_task.take() {
                        task.detach();
                    }
                    this.hover_cells = cells;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn paint(
        &mut self,
        bounds: gpui::Bounds<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let configured = gpui_glint::code_font::family();
        if configured != self.configured_font {
            let (font, cell_width) = terminal_font(window.text_system(), &configured);
            self.font = font;
            self.cell_width = cell_width;
            self.configured_font = configured;
        }
        if self.bounds != bounds {
            self.clear_path_hover();
        }
        self.bounds = bounds;
        let colors = TerminalColors::for_theme(self.theme);
        let Some(session) = &self.session else {
            return;
        };
        let cols = ((f32::from(bounds.size.width) / self.cell_width) as usize).clamp(2, 500);
        let rows = ((f32::from(bounds.size.height) / CELL_H) as usize).clamp(1, 300);
        session.resize(cols, rows, self.cell_width);
        let term = session.term.lock();
        let content = term.renderable_content();
        let mut glyphs: Vec<(gpui::Point<gpui::Pixels>, u32, bool, String)> = Vec::new();
        for cell in content.display_iter {
            let row = cell.point.line.0 + content.display_offset as i32;
            if row < 0 || row >= rows as i32 || cell.point.column.0 >= cols {
                continue;
            }
            let origin = point(
                bounds.left() + px(cell.point.column.0 as f32 * self.cell_width),
                bounds.top() + px(row as f32 * CELL_H),
            );
            let selected = content
                .selection
                .is_some_and(|selection| selection.contains(cell.point));
            let (mut fg, mut bg) = (color(cell.fg, colors), color(cell.bg, colors));
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selected {
                bg = colors.selection;
                fg = colors.foreground;
            }
            if bg != colors.background {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(origin, size(px(self.cell_width), px(CELL_H))),
                    rgb(bg),
                ));
            }
            if self
                .hover_cells
                .contains(&(cell.point.line.0, cell.point.column.0))
            {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        origin + point(px(0.), px(CELL_H - 2.)),
                        size(px(self.cell_width), px(1.)),
                    ),
                    rgb(fg),
                ));
            }
            if cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN,
            ) || cell.c == ' ' && cell.zerowidth().is_none()
            {
                continue;
            }
            let mut text = cell.c.to_string();
            if let Some(chars) = cell.zerowidth() {
                text.extend(chars);
            }
            glyphs.push((origin, fg, cell.flags.contains(Flags::BOLD), text));
        }
        // Paint glyphs in a second pass so background quads on WIDE_CHAR_SPACER
        // cells (such as selection highlights) never clip the right half of CJK glyphs.
        for (origin, fg, bold, text) in glyphs {
            let mut font = self.font.clone();
            if bold {
                font.weight = FontWeight::BOLD;
            }
            let run = TextRun {
                len: text.len(),
                font,
                color: gpui::rgb_to_hsla(rgb(fg)),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: None,
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None);
            let _ = line.paint(origin, px(CELL_H), gpui::TextAlign::Left, None, window, cx);
        }
        let cursor = content.cursor.point;
        let row = cursor.line.0 + content.display_offset as i32;
        if row >= 0 && row < rows as i32 && content.mode.contains(TermMode::SHOW_CURSOR) {
            let origin = point(
                bounds.left() + px(cursor.column.0 as f32 * self.cell_width),
                bounds.top() + px(row as f32 * CELL_H),
            );
            if self.focus.is_focused(window) {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(origin, size(px(2.), px(CELL_H))),
                    rgb(colors.cursor),
                ));
            }
            if !self.preedit.is_empty() {
                let run = TextRun {
                    len: self.preedit.len(),
                    font: self.font.clone(),
                    color: gpui::rgb_to_hsla(rgb(colors.cursor)),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                    letter_spacing: None,
                };
                let line = window.text_system().shape_line(
                    self.preedit.clone().into(),
                    px(FONT_SIZE),
                    &[run],
                    None,
                );
                let _ = line.paint(origin, px(CELL_H), gpui::TextAlign::Left, None, window, cx);
            }
        }
    }
}

fn key_bytes(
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

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = TerminalColors::for_theme(self.theme);
        let context_menu = self.context_menu_view(window, cx);
        let input = cx.entity();
        let paint = input.clone();
        let focus = self.focus.clone();
        div()
            .id("project-terminal-input")
            .debug_selector(|| "project-terminal-input".into())
            .size_full()
            .min_h_0()
            .p(px(8.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(colors.background))
            .when(!self.hover_cells.is_empty(), |d| {
                d.cursor(gpui::CursorStyle::PointingHand)
            })
            .key_context("ProjectTerminal")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::copy_or_interrupt))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if event.modifiers.shift
                        || event.modifiers.control
                        || event.modifiers.platform
                    {
                        this.reveal_output_path(event.position, cx);
                        cx.stop_propagation();
                        return;
                    }
                    this.clear_path_hover();
                    this.dragging = true;
                    let point = this.grid_point(event.position);
                    let selection_type = match event.click_count {
                        0 | 1 => SelectionType::Simple,
                        2 => SelectionType::Semantic,
                        _ => SelectionType::Lines,
                    };
                    if let Some(session) = &this.session {
                        session.term.lock().selection =
                            Some(Selection::new(selection_type, point, Side::Left));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.open_context_menu(event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if this.dragging {
                    let point = this.grid_point(event.position);
                    if let Some(session) = &this.session {
                        if let Some(selection) = &mut session.term.lock().selection {
                            selection.update(point, Side::Right);
                        }
                    }
                    cx.notify();
                } else {
                    this.update_path_hover(event.position, cx);
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.hover_point.is_some() {
                    this.clear_path_hover();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                this.clear_path_hover();
                if let Some(session) = &this.session {
                    let delta = event.delta.pixel_delta(px(CELL_H));
                    session.term.lock().scroll_display(Scroll::Delta(
                        (f32::from(delta.y) / CELL_H).round() as i32,
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .when_some(self.error.clone(), |view, error| {
                view.child(div().p_3().text_color(rgb(colors.ansi[1])).child(error))
            })
            .when(self.session.is_none() && self.error.is_none(), |view| {
                view.child(
                    div()
                        .p_3()
                        .text_color(rgb(colors.foreground))
                        .child("正在启动终端…"),
                )
            })
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, input.clone()),
                            cx,
                        );
                        paint.update(cx, |this, cx| this.paint(bounds, window, cx));
                    },
                )
                .w_full()
                .flex_1()
                .min_h_0(),
            )
            .children(context_menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[gpui::test]
    fn git_log_switches_to_new_and_existing_terminal_without_reentering_files(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        cx.update(|cx| cx.set_reduce_motion(true));
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        host.update_in(window, |host, window, cx| {
            host.set_host_theme(ThemePreset::JetBrainsLight, cx);
            host.navigate(crate::Page::Projects, window, cx);
            host.choose_project(root.clone(), cx);
            host.toggle_project_git_log(window, cx);
        });
        let mut first = None;
        for (selector, terminal_open) in [
            ("project-bottom-switch-terminal", true),
            ("project-terminal-switch-git-log", false),
            ("project-bottom-switch-terminal", true),
        ] {
            window.run_until_parked();
            let button = window.debug_bounds(selector).expect(selector);
            window.update(|window, cx| window.simulate_mouse_move(button.center(), cx));
            window.simulate_click(button.center(), Default::default());
            window.run_until_parked();
            host.read_with(window, |host, cx| {
                assert_eq!(host.project_terminal_open(), terminal_open, "{selector}");
                assert_eq!(host.project_git_log_open(cx), !terminal_open);
                let id = host.terminal_ui.terminals[&root].entity_id();
                assert_eq!(*first.get_or_insert(id), id);
            });
        }
    }

    #[gpui::test]
    fn project_page_terminal_stays_below_files_for_command_and_shortcut(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("browse");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        host.update_in(window, |host, window, cx| {
            host.history.active_mut().project = Some(dir.path().to_path_buf());
            host.navigate(crate::Page::Projects, window, cx);
            host.choose_project(root.clone(), cx);
            host.commands.pending = Some("project-terminal".into());
            host.execute_pending_command(window, cx);
            assert_eq!(host.page, crate::Page::Projects);
            assert!(host.terminal_ui.bottom);
            assert!(host.terminal_ui.terminals.contains_key(&root));
            host.terminal_ui.open = false;
            window.focus(&host.focus, cx);
        });
        window.simulate_keystrokes("ctrl-`");
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert_eq!(host.page, crate::Page::Projects);
            assert!(host.terminal_ui.open && host.terminal_ui.bottom);
            assert!(host.terminal_ui.terminals.contains_key(&root));
        });
        let terminal = window.debug_bounds("project-terminal-sidebar").unwrap();
        assert!(terminal.origin.y > px(300.));
    }

    #[gpui::test]
    fn terminal_tabs_keep_sessions_when_switching_hiding_and_closing(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.history.active_mut().project = Some(root.clone());
                host.open_project_terminal(window, cx);
                let first = host.terminal_ui.terminals[&root].clone();
                host.new_terminal_tab(root.clone(), window, cx);
                let tabs = host.terminal_tabs(&root);
                assert_eq!(tabs.len(), 2);
                let second = tabs[1].1.clone();
                assert_ne!(first.entity_id(), second.entity_id());
                assert_eq!(host.terminal_ui.active[&root], second.entity_id());
                host.terminal_ui.open = false;
                host.open_project_terminal(window, cx);
                assert_eq!(host.terminal_ui.active[&root], second.entity_id());
                assert_eq!(host.terminal_ui.terminals[&root], first);
                host.select_terminal_tab(root.clone(), first.entity_id());
                host.close_terminal_tab(&root, second.entity_id(), window, cx);
                assert_eq!(host.terminal_ui.active[&root], first.entity_id());
                assert!(!first.read(cx).stop_requested);
                assert!(second.read(cx).stop_requested);
                host.new_terminal_tab(root.clone(), window, cx);
                let extra = host.terminal_tabs(&root)[1].1.clone();
                host.close_terminal_tab(&root, first.entity_id(), window, cx);
                assert_eq!(host.terminal_ui.active[&root], extra.entity_id());
                host.open_project_terminal(window, cx);
                assert_eq!(host.terminal_tabs(&root).len(), 1);
                assert_eq!(host.terminal_ui.active[&root], extra.entity_id());
            })
        });
        window.run_until_parked();
        assert!(window.debug_bounds("project-terminal-sidebar").is_some());
        assert!(window.debug_bounds("project-terminal-input").is_some());
        let header = window.debug_bounds("closable-tabs-header").unwrap();
        let input = window.debug_bounds("project-terminal-input").unwrap();
        let hide = window.debug_bounds("project-terminal-hide").unwrap();
        assert!(header.size.height <= px(48.));
        assert!((input.top() - header.bottom()).abs() <= px(1.));
        assert!(hide.top() >= header.top() && hide.bottom() <= header.bottom());
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                let remaining = host.terminal_tabs(&root)[0].1.entity_id();
                host.close_terminal_tab(&root, remaining, window, cx);
                assert!(host.terminal_tabs(&root).is_empty());
                assert!(!host.terminal_ui.open);
            })
        });
    }

    #[test]
    fn terminal_path_resolves_native_quoted_relative_and_location_paths() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("产物 spaces (x64).exe");
        std::fs::write(&file, "installer").unwrap();
        for text in [
            format!("Installer: {}", file.display()),
            format!("Installer: \"{}\"", file.display()),
            "Result: './产物 spaces (x64).exe:12:3'".to_owned(),
            "Result: ./产物 spaces (x64).exe.".to_owned(),
            reqwest::Url::from_file_path(&file).unwrap().to_string(),
        ] {
            let offset = text
                .find("spaces")
                .unwrap_or_else(|| text.find("%20").unwrap());
            let resolved =
                resolve_output_path(&text, offset, dir.path()).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(
                resolved.0.canonicalize().unwrap(),
                file.canonicalize().unwrap()
            );
        }
        assert!(resolve_output_path("Installer: missing.exe", 15, dir.path()).is_none());
        let text = format!("Installer: {}", file.display());
        assert!(resolve_output_path(&text, 1, dir.path()).is_none());
        assert!(
            resolve_output_path(&text, text.len() - 2, Path::new("ssh://host/project")).is_none()
        );
        #[cfg(windows)]
        {
            let native = file.to_string_lossy().replace('\\', "/");
            // Temp paths normally include a drive prefix; Git Bash uses /c/...
            let bash = format!("/{}{}", native[..1].to_lowercase(), &native[2..]);
            let offset = bash.find("spaces").unwrap();
            assert_eq!(
                resolve_output_path(&bash, offset, dir.path())
                    .unwrap()
                    .0
                    .canonicalize()
                    .unwrap(),
                file.canonicalize().unwrap()
            );
        }
    }

    #[test]
    fn terminal_path_keeps_location_numbers_for_the_reveal_line() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("defaults.go");
        std::fs::write(&file, "package editiondefaults\n").unwrap();
        let text = format!(
            "{}:11:12: pattern editions_defaults.binpb: no matching files found",
            file.display()
        );
        let offset = text.find("defaults.go").unwrap();
        let (path, range, line) = resolve_output_link(&text, offset, dir.path()).unwrap();
        assert_eq!(path, file);
        assert_eq!(line, Some(11));
        assert!(text[range].starts_with(&*file.to_string_lossy()));
        // A bare path still resolves, just without a line to reveal.
        let plain = format!("Installer: {}", file.display());
        let offset = plain.find("defaults.go").unwrap();
        assert_eq!(
            resolve_output_link(&plain, offset, dir.path()).unwrap().2,
            None
        );
    }

    #[test]
    fn terminal_output_resolves_http_and_https_urls() {
        let url = "https://git.example.com/org/repo/-/merge_requests/new?merge_request%5Bsource_branch%5D=feat-example-branch";
        let line = format!("remote:   {url}");
        let offset = line.find("merge_requests").unwrap();
        let (link, range) =
            resolve_output_target(&line, offset, Path::new("ssh://host/project")).unwrap();
        assert_eq!(link, OutputLink::Url(url.to_owned()));
        assert_eq!(&line[range], url);

        // Trailing punctuation outside the URL is trimmed while balanced parens are kept.
        let wrapped = "See (https://example.com/a_(b)?x=1&y=2).";
        let offset = wrapped.find("example.com").unwrap();
        let (link, range) = resolve_output_target(wrapped, offset, Path::new(".")).unwrap();
        assert_eq!(
            link,
            OutputLink::Url("https://example.com/a_(b)?x=1&y=2".to_owned())
        );
        assert_eq!(&wrapped[range], "https://example.com/a_(b)?x=1&y=2");

        // Offsets outside the URL span do not match.
        assert!(resolve_output_target(&line, 1, Path::new(".")).is_none());
    }

    #[test]
    fn terminal_output_executables_are_revealed_instead_of_previewed() {
        let root = Path::new("output");
        for name in ["Setup.EXE", "Installer.dmg", "Package.pkg", "App.app"] {
            let executable = OpenFile {
                path: root.join(name),
                line: None,
            };
            assert!(
                executable.preview_target(root).is_none(),
                "{name} should be revealed instead of previewed"
            );
        }

        let source = OpenFile {
            path: root.join("main.rs"),
            line: Some(12),
        };
        let preview = source.preview_target(root).unwrap();
        assert_eq!(preview.root.as_deref(), Some(root));
        assert_eq!(Path::new(&preview.path), source.path);
        assert_eq!(preview.line, Some(12));
    }

    #[test]
    fn terminal_path_reassembles_soft_wraps_and_unicode_cell_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("产物 artifact.exe");
        std::fs::write(&file, "installer").unwrap();
        let mut term = Term::new(
            Default::default(),
            &Size {
                columns: 24,
                rows: 20,
            },
            alacritty_terminal::event::VoidListener,
        );
        let text = format!("产物: \x1b[32m{}\x1b[0m", file.display());
        let mut parser: alacritty_terminal::vte::ansi::Processor =
            alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut term, text.as_bytes());
        let point = term
            .grid()
            .display_iter()
            .find(|cell| cell.c == 'x')
            .unwrap()
            .point;
        let (line, offset) = terminal_logical_line(&term, point);
        assert_eq!(line.as_bytes()[offset], b'x');
        let (_, range, line_number) = resolve_output_link(&line, offset, dir.path()).unwrap();
        assert_eq!(line_number, None);
        assert_eq!(&line[range.clone()], file.to_string_lossy());
        let snapshot = terminal_line_snapshot(&term, point);
        let linked: Vec<_> = snapshot
            .cells
            .iter()
            .filter(|(_, bytes)| bytes.start < range.end && bytes.end > range.start)
            .collect();
        assert!(
            linked.len() > file.to_string_lossy().chars().count(),
            "wide characters include their spacer cells"
        );
        assert!(
            linked
                .iter()
                .all(|(_, bytes)| bytes.start >= range.start && bytes.end <= range.end)
        );
        assert!(
            linked.first().unwrap().0.line < linked.last().unwrap().0.line,
            "underline spans wrapped rows"
        );
        assert_eq!(
            resolve_output_path(&line, offset, dir.path())
                .unwrap()
                .0
                .canonicalize()
                .unwrap(),
            file.canonicalize().unwrap()
        );
        parser.advance(&mut term, b"\r\nmissing.exe");
        let (line, offset) = terminal_logical_line(&term, term.grid().cursor.point);
        assert!(resolve_output_path(&line, offset, dir.path()).is_none());
    }

    #[test]
    #[cfg(windows)]
    fn action_terminal_uses_same_git_bash_initialization_and_preserves_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project spaces");
        std::fs::create_dir_all(&root).unwrap();
        if shell_options(&root).unwrap().1 != "Git Bash" {
            return;
        }
        std::fs::write(root.join("Makefile"), include_str!("../../../Makefile")).unwrap();
        let (session, _) =
            Session::start_command(&root, ThemePreset::Moonstone, Some("make -- help")).unwrap();
        session.resize(180, 45, CELL_W);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let text: String = session
                .term
                .lock()
                .grid()
                .display_iter()
                .map(|cell| cell.c)
                .collect();
            if session.listener.exited.load(Ordering::Acquire)
                && text.contains("Windows overrides: VERSION=")
            {
                assert_eq!(
                    *session.listener.exit_code.lock().unwrap(),
                    Some(0),
                    "{text}"
                );
                assert!(!text.contains("Shim:"), "{text}");
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "action did not complete (exited={}, code={:?}): {text}",
                session.listener.exited.load(Ordering::Acquire),
                session.listener.exit_code.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(30));
        }
        let (failed, _) =
            Session::start_command(&root, ThemePreset::Moonstone, Some("exit 7")).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !failed.listener.exited.load(Ordering::Acquire) {
            assert!(
                std::time::Instant::now() < deadline,
                "failed action did not exit"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(*failed.listener.exit_code.lock().unwrap(), Some(7));
        let (stopped, _) =
            Session::start_command(&root, ThemePreset::Moonstone, Some("sleep 30")).unwrap();
        stopped.sender.send(Msg::Shutdown).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !stopped.listener.exited.load(Ordering::Acquire) {
            assert!(
                std::time::Instant::now() < deadline,
                "stopped action did not release PTY"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    #[gpui::test]
    fn docking_terminal_keeps_the_same_session_and_only_renders_one_position(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.history.active_mut().project = Some(dir.path().into());
                host.open_project_terminal(window, cx);
            })
        });
        window.run_until_parked();
        let original = host.read_with(window, |host, _| {
            host.terminal_ui.terminals[dir.path()].entity_id()
        });
        // Let the panel's reveal animation finish before measuring it.
        std::thread::sleep(std::time::Duration::from_millis(250));
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        let side = window.debug_bounds("project-terminal-sidebar").unwrap();
        let button = window.debug_bounds("project-terminal-dock").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        // Let the panel's reveal animation finish before measuring it.
        std::thread::sleep(std::time::Duration::from_millis(250));
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        let bottom = window.debug_bounds("project-terminal-sidebar").unwrap();
        assert!(bottom.size.width > side.size.width);
        assert!(bottom.size.height < side.size.height);
        host.read_with(window, |host, _| {
            assert!(host.terminal_ui.bottom);
            assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
        });
        // Let the panel's reveal animation finish before clicking its controls.
        std::thread::sleep(std::time::Duration::from_millis(250));
        window.update(|window, _| window.refresh());
        window.run_until_parked();
        let button = window.debug_bounds("project-terminal-dock").unwrap();
        window.simulate_click(button.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(!host.terminal_ui.bottom);
            assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
        });
    }

    #[gpui::test]
    fn agentspace_terminal_switch_keeps_each_repository_shell(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let home = tempfile::tempdir().unwrap();
        let linked = tempfile::tempdir().unwrap();
        let linked_root = linked.path().canonicalize().unwrap();
        std::fs::write(
            home.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        std::fs::write(
            home.path().join(crate::agentspace::CONFIG_FILE),
            format!(
                "[[repositories]]\nname='backend'\npath='{}'\n",
                linked.path().to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        std::fs::write(
            home.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(home.path().join("sessions.json"), cx)
        });
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.history.active_mut().project = Some(home.path().into());
                host.open_project_terminal(window, cx);
            })
        });
        window.run_until_parked();
        let original = host.read_with(window, |host, _| {
            host.terminal_ui.terminals[home.path()].entity_id()
        });
        let select = host.update(window, |host, cx| {
            host.repository_select(crate::panel_repositories::Panel::Terminal, cx)
                .unwrap()
        });
        select.update(window, |_, cx| {
            cx.emit(gpui_glint::components::SelectEvent::Changed(
                linked_root.to_string_lossy().into_owned().into(),
            ))
        });
        window.run_until_parked();
        let backend = host.read_with(window, |host, _| {
            assert_eq!(host.history.active().project.as_deref(), Some(home.path()));
            assert_eq!(host.terminal_ui.terminals.len(), 2);
            assert_eq!(
                host.terminal_ui.terminals[home.path()].entity_id(),
                original
            );
            host.terminal_ui.terminals[&linked_root].entity_id()
        });
        for value in [
            home.path().to_string_lossy().into_owned(),
            linked_root.to_string_lossy().into_owned(),
        ] {
            select.update(window, |_, cx| {
                cx.emit(gpui_glint::components::SelectEvent::Changed(value.into()))
            });
            window.run_until_parked();
        }
        for root in [home.path(), linked_root.as_path()] {
            window.update(|window, cx| {
                host.update(cx, |host, cx| {
                    host.focus_background_task(
                        &format!("terminal:{}", root.to_string_lossy()),
                        window,
                        cx,
                    );
                    assert_eq!(
                        host.panel_repository_root(crate::panel_repositories::Panel::Terminal)
                            .as_deref(),
                        Some(root)
                    );
                    assert_eq!(host.history.active().project.as_deref(), Some(home.path()));
                })
            });
        }
        host.read_with(window, |host, _| {
            assert_eq!(
                host.terminal_ui.terminals[home.path()].entity_id(),
                original
            );
            assert_eq!(
                host.terminal_ui.terminals[&linked_root].entity_id(),
                backend
            );
        });
    }

    #[gpui::test]
    fn completed_terminal_task_restores_original_output_view(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        host.update(window, |host, cx| {
            let terminal = cx.new(|cx| TerminalView::new(dir.path().into(), host.theme, cx));
            let original = terminal.entity_id();
            terminal.update(cx, |terminal, cx| terminal.stop(cx));
            host.terminal_ui
                .finished
                .insert(dir.path().into(), terminal);
            host.restore_completed_terminal(dir.path());
            assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
            assert!(!host.terminal_ui.finished.contains_key(dir.path()));
            host.restore_completed_terminal(dir.path());
            assert_eq!(host.terminal_ui.terminals[dir.path()].entity_id(), original);
        });
    }

    #[test]
    fn terminal_font_requires_a_finite_fixed_pitch() {
        assert!(fixed_pitch(&[7.826, 7.826, 7.826, 7.826, 7.826, 7.826]));
        assert!(!fixed_pitch(&[8., 3., 12., 10., 4., 4.]));
        assert!(!fixed_pitch(&[0.; 6]));
        assert!(!fixed_pitch(&[8., f32::NAN]));
        assert!(!fixed_pitch(&[]));
    }

    #[test]
    fn terminal_palettes_follow_every_app_theme_and_keep_text_readable() {
        fn luminance(color: u32) -> f64 {
            let channel = |value: u32| {
                let c = value as f64 / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color >> 16 & 255)
                + 0.7152 * channel(color >> 8 & 255)
                + 0.0722 * channel(color & 255)
        }
        let contrast = |a, b| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for theme in ThemePreset::ALL {
            let colors = TerminalColors::for_theme(theme);
            assert_eq!(colors.background, theme.palette().workspace);
            assert_eq!(ansi_color(256, colors), theme.palette().text);
            assert_eq!(ansi_color(257, colors), colors.background);
            assert_eq!(ansi_color(258, colors), theme.palette().accent);
            assert!(
                contrast(colors.foreground, colors.background) >= 4.5,
                "{theme:?}"
            );
            assert!(
                contrast(colors.foreground, colors.selection) >= 4.5,
                "{theme:?}"
            );
            for index in [2, 3, 5, 10, 11, 13] {
                assert!(
                    contrast(colors.ansi[index], colors.background) >= 4.5,
                    "{theme:?} ANSI {index}"
                );
            }
            assert_eq!(
                color(
                    Color::Spec(Rgb {
                        r: 12,
                        g: 34,
                        b: 56
                    }),
                    colors
                ),
                0x0c2238
            );
        }
        let light = TerminalColors::for_theme(ThemePreset::Moonstone);
        let dark = TerminalColors::for_theme(ThemePreset::DarkObsidian);
        for index in 16..=255 {
            assert_eq!(ansi_color(index, light), ansi_color(index, dark));
        }
    }

    #[cfg(windows)]
    #[test]
    fn git_bash_profiles_cannot_redirect_make_shell_through_scoop_shims() {
        let dir = tempfile::tempdir().unwrap();
        let git = crate::executable::resolve("git", dir.path());
        let Some(base) = git.parent().and_then(Path::parent) else {
            return;
        };
        let bash = base.join("bin/bash.exe");
        let make = crate::executable::resolve("make", dir.path());
        if !bash.is_file() || !make.is_file() {
            return;
        }
        let home = dir.path().join("home");
        let shims = home.join("scoop/shims");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::write(shims.join("sh.exe"), "broken shim must never execute").unwrap();
        std::fs::write(
            home.join(".bash_profile"),
            format!(
                "export PATH=\"$(/usr/bin/cygpath -u -- {}):$PATH\"\nexport SHELL=sh\n",
                ssh_project::quote(&shims.to_string_lossy().replace('\\', "/"))
            ),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Makefile"),
            format!(
                "{}\nprint-shell:\n\t@echo $(SHELL)\n",
                include_str!("../../../Makefile")
            ),
        )
        .unwrap();
        let (args, git_bin) = git_bash_startup(&bash).unwrap();
        let output = crate::child_process::command(&bash)
            .current_dir(dir.path())
            .args(args)
            .args([
                "-c",
                &format!(
                    "{} -- help print-shell",
                    ssh_project::quote(&make.to_string_lossy().replace('\\', "/"))
                ),
            ])
            .env("HOME", home.to_string_lossy().replace('\\', "/"))
            .env("CHERE_INVOKING", "1")
            .env("MSYSTEM", "MINGW64")
            .env("GLINT_NATIVE_GIT_BIN", &git_bin)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert!(stdout.contains("Windows overrides: VERSION="), "{stdout}");
        assert!(
            stdout.lines().any(
                |line| line.ends_with("/usr/bin/bash.exe") || line.ends_with("/usr/bin/sh.exe")
            ),
            "{stdout}"
        );
        assert!(!stdout.contains("scoop/shims"), "{stdout}");
        assert!(!stderr.contains("Shim:"), "{stderr}");
    }

    #[cfg(windows)]
    #[test]
    fn git_bash_profiles_cannot_redirect_go_children_through_scoop_shims() {
        let dir = tempfile::tempdir().unwrap();
        let git = crate::executable::resolve("git", dir.path());
        let bash = git
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join("bin/bash.exe");
        if !bash.is_file() {
            return;
        }
        let go = crate::executable::resolve("go", dir.path());
        if !go.is_file() {
            return;
        }
        let source = dir.path().join("probe.go");
        std::fs::write(
            &source,
            r#"package main
import ("fmt"; "os"; "os/exec")
func main() {
 p, err := exec.LookPath("git"); if err != nil { panic(err) }
 fmt.Println("GLINT_NATIVE_GIT=" + p)
 fmt.Println("GLINT_PROFILE=" + os.Getenv("GLINT_PROFILE_SOURCED"))
 out, err := exec.Command("git", "--version").CombinedOutput()
 fmt.Print(string(out)); if err != nil { panic(err) }
}
"#,
        )
        .unwrap();
        let probe = dir.path().join("probe.exe");
        let built = crate::child_process::command(go)
            .current_dir(dir.path())
            .env("GO111MODULE", "off")
            .env("GOTOOLCHAIN", "local")
            .arg("build")
            .arg("-o")
            .arg(&probe)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let home = dir.path().join("home");
        let shims = home.join("scoop/shims");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::write(shims.join("git.exe"), "broken shim must never execute").unwrap();
        std::fs::write(
            home.join(".bash_profile"),
            format!(
            "export GLINT_PROFILE_SOURCED=1\nexport PATH=\"$(/usr/bin/cygpath -u -- {}):$PATH\"\n",
                ssh_project::quote(&shims.to_string_lossy().replace('\\', "/"))
            ),
        )
        .unwrap();
        let (args, git_bin) = git_bash_startup(&bash).unwrap();
        let output = crate::child_process::command(&bash)
            .current_dir(dir.path())
            .args(args)
            .args([
                "-c",
                &format!(
                    "exec {}",
                    ssh_project::quote(&probe.to_string_lossy().replace('\\', "/"))
                ),
            ])
            .env("HOME", home.to_string_lossy().replace('\\', "/"))
            .env("CHERE_INVOKING", "1")
            .env("MSYSTEM", "MINGW64")
            .env("GLINT_NATIVE_GIT_BIN", &git_bin)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(stdout.contains("GLINT_PROFILE=1"), "{stdout}");
        assert!(stdout.contains("git version"), "{stdout}");
        let executable = stdout
            .lines()
            .find_map(|line| line.strip_prefix("GLINT_NATIVE_GIT="))
            .unwrap();
        assert_eq!(Path::new(executable).parent().unwrap(), git_bin);
        assert!(!executable.contains("shims"));
    }

    #[gpui::test]
    fn terminal_command_reuses_project_shell_and_accepts_keyboard_paste(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.simulate_resize(size(px(1440.), px(900.)));
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.open_project_terminal(window, cx);
                assert!(!host.terminal_ui.open);
                host.history.active_mut().project = Some(dir.path().into());
                host.commands.pending = Some("project-terminal".into());
                host.execute_pending_command(window, cx);
            })
        });
        window.run_until_parked();
        let view = host.read_with(window, |host, _| {
            host.terminal_ui.terminals[dir.path()].clone()
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !view.read_with(window, |view, _| view.session.is_some()) {
            assert!(
                std::time::Instant::now() < deadline,
                "terminal startup timed out"
            );
            std::thread::sleep(Duration::from_millis(20));
            window.run_until_parked();
        }
        view.read_with(window, |view, _| {
            assert!(view.cell_width.is_finite() && view.cell_width > 0.);
            assert_ne!(view.font.family.as_ref(), "monospace");
            let session = view.session.as_ref().unwrap();
            let expected =
                ((f32::from(view.bounds.size.width) / view.cell_width) as usize).clamp(2, 500);
            assert_eq!(session.term.lock().columns(), expected);
            assert_eq!(
                session.listener.size.lock().unwrap().cell_width,
                view.cell_width.round() as u16
            );
            let position = point(
                view.bounds.left() + px(view.cell_width * 4.5),
                view.bounds.top() + px(CELL_H * 2.5),
            );
            assert_eq!(
                view.grid_point(position).column.0,
                4,
                "selection must follow the measured glyph width"
            );
        });
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.terminal_ui.open = false;
                host.open_project_terminal(window, cx);
                assert_eq!(
                    host.terminal_ui.terminals[dir.path()].entity_id(),
                    view.entity_id()
                );
                assert_eq!(host.terminal_ui.terminals.len(), 1);
            })
        });
        let label = view.read_with(window, |view, _| {
            view.session.as_ref().unwrap().label.clone()
        });
        let term = view.read_with(window, |view, _| {
            view.session.as_ref().unwrap().term.clone()
        });
        let original_theme = host.read_with(window, |host, _| host.theme);
        for theme in [ThemePreset::DarkObsidian, original_theme] {
            host.update(window, |host, cx| {
                host.theme = theme;
                cx.notify();
            });
            window.run_until_parked();
            view.read_with(window, |view, _| {
                let session = view.session.as_ref().unwrap();
                assert!(
                    Arc::ptr_eq(&term, &session.term),
                    "theme changes must preserve the running shell"
                );
                assert_eq!(
                    *session.listener.colors.lock().unwrap(),
                    TerminalColors::for_theme(theme)
                );
                assert_eq!(view.theme, theme);
            });
        }
        if label == "Git Bash" {
            window.update(|window, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    "printf '\\n\\120\\101\\123\\124\\105\\137\\117\\113\\075\\061\\n'".into(),
                ));
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
            });
            window.simulate_keystrokes("ctrl-v enter");
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                window.run_until_parked();
                let text = view.read_with(window, |view, _| {
                    view.session
                        .as_ref()
                        .map(|s| {
                            s.term
                                .lock()
                                .grid()
                                .display_iter()
                                .map(|c| c.c)
                                .collect::<String>()
                        })
                        .unwrap_or_default()
                });
                if text.contains("PASTE_OK=1") {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "terminal keyboard/paste did not reach shell: {text}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            window.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.replace_and_mark_text_in_range(None, "中", None, window, cx);
                    assert_eq!(view.preedit, "中");
                    view.unmark_text(window, cx);
                    assert!(view.preedit.is_empty());
                })
            });
            window.simulate_input(
                "printf '\\n\\124\\131\\120\\105\\104\\137\\117\\113\\075\\061\\n'; : 中文",
            );
            window.simulate_keystrokes("enter");
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                window.run_until_parked();
                let text: String = view.read_with(window, |view, _| {
                    view.session
                        .as_ref()
                        .unwrap()
                        .term
                        .lock()
                        .grid()
                        .display_iter()
                        .map(|cell| cell.c)
                        .collect()
                });
                if text.contains("TYPED_OK=1") {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "typed text did not reach shell: {text}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            view.update(window, |view, _| {
                let mut term = view.session.as_ref().unwrap().term.lock();
                let cells: Vec<_> = term
                    .grid()
                    .display_iter()
                    .map(|cell| (cell.point, cell.c))
                    .collect();
                let marker: Vec<_> = "TYPED_OK=1".chars().collect();
                let start = cells
                    .windows(marker.len())
                    .position(|cells| cells.iter().map(|(_, c)| *c).eq(marker.iter().copied()))
                    .unwrap();
                let mut selection =
                    Selection::new(SelectionType::Simple, cells[start].0, Side::Left);
                selection.update(cells[start + marker.len() - 1].0, Side::Right);
                term.selection = Some(selection);
            });
            window.simulate_keystrokes("ctrl-c");
            window.update(|_, cx| {
                assert_eq!(
                    cx.read_from_clipboard()
                        .and_then(|item| item.text())
                        .as_deref(),
                    Some("TYPED_OK=1")
                )
            });
            view.update(window, |view, _| {
                view.session.as_ref().unwrap().term.lock().selection = None
            });
            window.simulate_input("touch glint_ctrl_c_should_not_run");
            window.simulate_keystrokes("ctrl-c enter");
            window.simulate_input("printf '\\nINTERRUPT_%s=1\\n' OK");
            window.simulate_keystrokes("enter");
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                window.run_until_parked();
                let text: String = view.read_with(window, |view, _| {
                    view.session
                        .as_ref()
                        .unwrap()
                        .term
                        .lock()
                        .grid()
                        .display_iter()
                        .map(|cell| cell.c)
                        .collect()
                });
                if text.contains("INTERRUPT_OK=1") {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "Ctrl+C did not return to shell: {text}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!dir.path().join("glint_ctrl_c_should_not_run").exists());
        }
    }

    #[test]
    fn terminal_keys_preserve_interrupts_and_application_cursor_mode() {
        assert_eq!(key_bytes("c", true, false, false, false).unwrap(), vec![3]);
        assert_eq!(
            key_bytes("up", false, false, false, true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            key_bytes("up", false, false, false, false).unwrap(),
            b"\x1b[A"
        );
        assert_eq!(
            key_bytes("tab", false, false, true, false).unwrap(),
            b"\x1b[Z"
        );
        assert_eq!(key_bytes("中", false, false, false, false), None);
    }

    #[test]
    #[cfg(windows)]
    fn git_bash_starts_in_project_and_keeps_shell_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project spaces");
        std::fs::create_dir_all(root.join("child")).unwrap();
        let (options, label) = shell_options(&root).unwrap();
        assert_eq!(options.working_directory.as_ref(), Some(&root));
        if label != "Git Bash" {
            return;
        }
        assert_eq!(
            options.env.get("CHERE_INVOKING").map(String::as_str),
            Some("1")
        );
        let (session, _) = Session::start(&root, ThemePreset::Moonstone).unwrap();
        session.resize(160, 45, CELL_W);
        session.input(
            b"printf '\\nROOT_CHECK='; pwd -W\rcd child\rprintf '\\nSTATE_CHECK='; pwd -W\r"
                .to_vec(),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let text: String = session
                .term
                .lock()
                .grid()
                .display_iter()
                .map(|cell| cell.c)
                .collect();
            let root_text = root.to_string_lossy().replace('\\', "/");
            if text.contains(&format!("STATE_CHECK={root_text}/child")) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "shell cwd/state not received: {text}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(session.term.lock().columns(), 160);
        session.input(b"exit\r".to_vec());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !session.listener.exited.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline, "shell did not exit");
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = Some(range.clone());
        Some(String::from_utf16_lossy(
            &self
                .preedit
                .encode_utf16()
                .skip(range.start)
                .take(range.len())
                .collect::<Vec<_>>(),
        ))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.preedit.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.preedit.is_empty()).then(|| 0..self.preedit.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        if let Some(session) = &self.session {
            self.command_output = text.contains(['\r', '\n']);
            if self.command_output {
                cx.emit(WorkspaceActivity);
            }
            session.input(text.as_bytes().to_vec());
        }
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit = text.into();
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: gpui::Bounds<gpui::Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        let caret = self
            .session
            .as_ref()
            .map(|s| s.term.lock().grid().cursor.point)
            .unwrap_or_default();
        Some(gpui::Bounds::new(
            point(
                bounds.left() + px(caret.column.0 as f32 * self.cell_width),
                bounds.top() + px(caret.line.0.max(0) as f32 * CELL_H),
            ),
            size(px(self.cell_width), px(CELL_H)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: gpui::Point<gpui::Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}

impl AgentWorkspace {
    pub(super) fn running_terminal_tasks(&self, cx: &App) -> Vec<(PathBuf, String)> {
        let roots: std::collections::HashSet<_> = self
            .terminal_ui
            .terminals
            .keys()
            .chain(self.terminal_ui.extra.keys())
            .collect();
        let mut tasks: Vec<_> = roots
            .into_iter()
            .filter_map(|root| {
                self.terminal_tabs(root)
                    .into_iter()
                    .filter(|(_, terminal)| {
                        !self
                            .project_action_terminal(root)
                            .is_some_and(|(_, action)| action == *terminal)
                    })
                    .find(|(_, terminal)| terminal.read(cx).busy())
                    .map(|(_, terminal)| (root.clone(), terminal.read(cx).status()))
            })
            .collect();
        tasks.sort_by(|a, b| a.0.cmp(&b.0));
        tasks
    }
    pub(super) fn terminal_task_outcome(
        &self,
        root: &std::path::Path,
        cx: &App,
    ) -> gpui_glint::components::BackgroundTaskState {
        use gpui_glint::components::BackgroundTaskState as State;
        let states: Vec<_> = self
            .terminal_ui
            .terminals
            .get(root)
            .into_iter()
            .chain(
                self.terminal_ui
                    .extra
                    .get(root)
                    .into_iter()
                    .flatten()
                    .map(|(_, terminal)| terminal),
            )
            .map(|terminal| terminal.read(cx).background_task_state())
            .collect();
        for state in [
            State::Running,
            State::Failed,
            State::Cancelled,
            State::Completed,
        ] {
            if states.contains(&state) {
                return state;
            }
        }
        self.terminal_ui
            .terminals
            .get(root)
            .or_else(|| self.terminal_ui.finished.get(root))
            .map(|terminal| terminal.read(cx).background_task_state())
            .unwrap_or(gpui_glint::components::BackgroundTaskState::Finished)
    }
    pub(super) fn restore_completed_terminal(&mut self, root: &std::path::Path) {
        if !self.terminal_ui.terminals.contains_key(root) {
            if let Some(terminal) = self.terminal_ui.finished.remove(root) {
                self.terminal_ui.terminals.insert(root.to_owned(), terminal);
            }
        }
    }
    pub(super) fn expanded_project_panel(
        &self,
        panel: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(panel),
            )
            .when(
                self.show_bottom_terminal() && self.page != crate::Page::Projects,
                |body| body.child(self.project_terminal_sidebar(cx)),
            )
    }

    pub(super) fn set_terminal_position(&mut self, position: Position) {
        self.terminal_ui.bottom =
            self.page == crate::Page::Projects || position == Position::Bottom;
        if self.terminal_ui.open {
            if self.terminal_ui.bottom {
                self.project_actions.panel = false;
            } else {
                self.file_preview.open = false;
                self.edits_ui.open = false;
                self.git_ui.open = false;
            }
        }
    }

    pub fn project_terminal_running(&self, cx: &App) -> bool {
        self.terminal_ui
            .terminals
            .values()
            .chain(
                self.terminal_ui
                    .extra
                    .values()
                    .flatten()
                    .map(|(_, terminal)| terminal),
            )
            .any(|terminal| terminal.read(cx).busy())
    }

    pub(super) fn sync_terminal_theme(&self, cx: &mut Context<Self>) {
        for terminal in self.terminal_ui.terminals.values().chain(
            self.terminal_ui
                .extra
                .values()
                .flatten()
                .map(|(_, terminal)| terminal),
        ) {
            terminal.update(cx, |terminal, cx| terminal.set_theme(self.theme, cx));
        }
    }
    pub(super) fn open_terminal_output(
        &mut self,
        root: &Path,
        event: &OpenFile,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = event.preview_target(root) {
            if self.page == crate::Page::Projects {
                let path = event.path.to_string_lossy().into_owned();
                let line = event.line;
                self.project_files
                    .update(cx, |files, cx| files.open_at(path, line, cx));
            } else {
                self.open_file_preview(target, cx);
            }
        } else {
            cx.reveal_path(&event.path);
        }
    }
    pub(super) fn open_project_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.panel_repository_root(crate::panel_repositories::Panel::Terminal)
        else {
            return;
        };
        if !self.terminal_ui.terminals.contains_key(&root)
            && self.terminal_ui.extra.get(&root).is_none_or(Vec::is_empty)
        {
            if self.terminal_ui.terminals.len()
                + self.terminal_ui.extra.values().map(Vec::len).sum::<usize>()
                >= 16
            {
                self.git_ui.toasts.update(cx, |toasts, cx| {
                    toasts.push(
                        gpui_glint::components::Toast::new("项目终端已达到 16 个")
                            .description("请先结束不再使用的项目终端。")
                            .kind(gpui_glint::components::ToastKind::Error),
                        cx,
                    );
                });
                cx.notify();
                return;
            }
            let owner = cx.entity().downgrade();
        let terminal = cx.new(|cx| {
            let mut view = TerminalView::new(root.clone(), self.theme, cx);
            view.set_owner(owner);
            view
        });
            cx.subscribe(&terminal, |_, _, _: &StatusChanged, cx| cx.notify())
                .detach();
            let project = root.clone();
            cx.subscribe(&terminal, move |this, _, _: &WorkspaceActivity, cx| {
                this.workspace_terminal_activity(&project, cx)
            })
            .detach();
            let project = root.clone();
            cx.subscribe(&terminal, move |this, _, event: &OpenFile, cx| {
                this.open_terminal_output(&project, event, cx)
            })
            .detach();
            cx.subscribe(&terminal, |this, _, event: &SendToChat, cx| {
                this.send_context_to_chat(event.label.clone(), event.content.clone(), cx);
            })
            .detach();
            self.terminal_ui.terminals.insert(root.clone(), terminal);
            self.background_tasks(cx);
        }
        if self.page == crate::Page::Projects {
            self.terminal_ui.bottom = true;
        } else {
            self.page = crate::Page::Chat;
        }
        // Expanded project views keep their content above the terminal, even
        // when the user's usual terminal position is the right sidebar.
        if (self.file_preview.open && self.file_preview.expanded)
            || (self.edits_ui.open && self.edits_ui.expanded)
        {
            self.terminal_ui.bottom = true;
        }
        if !self.terminal_ui.bottom {
            self.file_preview.open = false;
            self.edits_ui.open = false;
        } else {
            self.project_files
                .update(cx, |files, cx| files.close_git_log_bottom(cx));
        }
        self.git_ui.open = false;
        self.terminal_ui.open = true;
        self.project_actions.panel = false;
        self.layout.right_sidebar_width = self.layout.right_sidebar_width.max(500.);
        let tabs = self.terminal_tabs(&root);
        let terminal = self
            .terminal_ui
            .active
            .get(&root)
            .and_then(|id| {
                tabs.iter()
                    .find(|(_, terminal)| terminal.entity_id() == *id)
            })
            .map(|(_, terminal)| terminal)
            .unwrap_or(
                &tabs
                    .first()
                    .expect("an open terminal has at least one tab")
                    .1,
            );
        window.focus(&terminal.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    pub(super) fn select_terminal_tab(&mut self, root: PathBuf, id: gpui::EntityId) {
        self.terminal_ui.active.insert(root, id);
    }

    fn terminal_tabs(&self, root: &Path) -> Vec<(String, Entity<TerminalView>)> {
        let mut tabs = Vec::new();
        if let Some(terminal) = self.terminal_ui.terminals.get(root) {
            tabs.push(("终端 1".into(), terminal.clone()));
        }
        if let Some(extra) = self.terminal_ui.extra.get(root) {
            tabs.extend(
                extra
                    .iter()
                    .map(|(number, terminal)| (format!("终端 {number}"), terminal.clone())),
            );
        }
        tabs.extend(self.project_action_terminal(root));
        tabs
    }

    pub(super) fn new_terminal_tab(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.terminal_ui.terminals.len()
            + self.terminal_ui.extra.values().map(Vec::len).sum::<usize>();
        if count >= 16 {
            self.git_ui.toasts.update(cx, |toasts, cx| {
                toasts.push(
                    gpui_glint::components::Toast::new(
                        "终端已达到 16 个，请先关闭不再使用的终端。",
                    ),
                    cx,
                );
            });
            return;
        }
        let owner = cx.entity().downgrade();
        let terminal = cx.new(|cx| {
            let mut view = TerminalView::new(root.clone(), self.theme, cx);
            view.set_owner(owner);
            view
        });
        cx.subscribe(&terminal, |_, _, _: &StatusChanged, cx| cx.notify())
            .detach();
        let project = root.clone();
        cx.subscribe(&terminal, move |this, _, _: &WorkspaceActivity, cx| {
            this.workspace_terminal_activity(&project, cx)
        })
        .detach();
        let project = root.clone();
        cx.subscribe(&terminal, move |this, _, event: &OpenFile, cx| {
            this.open_terminal_output(&project, event, cx)
        })
        .detach();
        cx.subscribe(&terminal, |this, _, event: &SendToChat, cx| {
            this.send_context_to_chat(event.label.clone(), event.content.clone(), cx);
        })
        .detach();
        if self.terminal_ui.terminals.contains_key(&root) {
            self.terminal_ui.next_number = self.terminal_ui.next_number.max(1) + 1;
            self.terminal_ui
                .extra
                .entry(root.clone())
                .or_default()
                .push((self.terminal_ui.next_number, terminal.clone()));
        } else {
            self.terminal_ui
                .terminals
                .insert(root.clone(), terminal.clone());
        }
        self.select_terminal_tab(root, terminal.entity_id());
        window.focus(&terminal.read(cx).focus_handle(cx), cx);
        self.background_tasks(cx);
        cx.notify();
    }

    fn close_terminal_tab(
        &mut self,
        root: &Path,
        id: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.terminal_tabs(root);
        let Some(index) = tabs.iter().position(|(_, view)| view.entity_id() == id) else {
            return;
        };
        tabs[index].1.update(cx, |terminal, cx| terminal.stop(cx));
        if self
            .terminal_ui
            .terminals
            .get(root)
            .is_some_and(|terminal| terminal.entity_id() == id)
        {
            if let Some(terminal) = self.terminal_ui.terminals.remove(root) {
                self.terminal_ui.finished.insert(root.to_owned(), terminal);
            }
        } else if self
            .project_action_terminal(root)
            .is_some_and(|(_, terminal)| terminal.entity_id() == id)
        {
            self.close_project_action_terminal(root);
        } else if let Some(extra) = self.terminal_ui.extra.get_mut(root) {
            extra.retain(|(_, terminal)| terminal.entity_id() != id);
        }
        let remaining = self.terminal_tabs(root);
        if remaining.is_empty() {
            self.terminal_ui.active.remove(root);
            self.terminal_ui.open = false;
            self.project_actions.panel = false;
            window.focus(&self.focus, cx);
        } else if self.terminal_ui.active.get(root) == Some(&id) {
            let next = &remaining[index.min(remaining.len() - 1)].1;
            self.select_terminal_tab(root.to_owned(), next.entity_id());
            window.focus(&next.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn tabbed_terminal_panel(
        &self,
        root: Option<PathBuf>,
        action_panel: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let tabs = root
            .as_deref()
            .map(|root| self.terminal_tabs(root))
            .unwrap_or_default();
        let selected = root
            .as_ref()
            .and_then(|root| self.terminal_ui.active.get(root))
            .and_then(|id| {
                tabs.iter()
                    .find(|(_, terminal)| terminal.entity_id() == *id)
            })
            .or_else(|| {
                if action_panel {
                    tabs.last()
                } else {
                    tabs.first()
                }
            });
        let terminal = selected.map(|(_, terminal)| terminal.clone());
        let owner = cx.entity().downgrade();
        let close_owner = owner.clone();
        let add_owner = owner.clone();
        let select_root = root.clone();
        let close_root = root.clone();
        let add_root = root.clone();
        let mut tab_bar =
            gpui_glint::components::ClosableTabs::new(tabs.iter().map(|(label, view)| {
                let view_state = view.read(cx);
                let running = view_state.busy() && !view_state.stop_requested;
                let tab_label = if running {
                    label.clone()
                } else if terminal.as_ref() == Some(view) {
                    format!("{label} · {}", view_state.status())
                } else {
                    label.clone()
                };
                let tab =
                    gpui_glint::components::ClosableTab::new(view.entity_id().as_u64(), tab_label);
                if running {
                    tab.status_dot(0x22c55e)
                } else if view_state.completed_successfully() {
                    tab.icon(Icon::CheckCircle)
                } else {
                    tab.icon(Icon::Shell)
                }
            }))
            .selected(terminal.as_ref().map(|view| view.entity_id().as_u64()))
            .pills(true)
            .theme(self.theme)
            .fill_height()
            .content_padding(0.)
            .on_select(move |id, window, app| {
                let _ = owner.update(app, |this, cx| {
                    if let Some(root) = &select_root {
                        if let Some((_, view)) = this
                            .terminal_tabs(root)
                            .into_iter()
                            .find(|(_, view)| view.entity_id().as_u64() == id)
                        {
                            this.select_terminal_tab(root.clone(), view.entity_id());
                            window.focus(&view.read(cx).focus_handle(cx), cx);
                            cx.notify();
                        }
                    }
                });
            })
            .on_close(move |id, window, app| {
                let _ = close_owner.update(app, |this, cx| {
                    if let Some(root) = &close_root {
                        this.close_terminal_tab(root, id.into(), window, cx);
                    }
                });
            })
            .on_add(move |window, app| {
                let _ = add_owner.update(app, |this, cx| {
                    if let Some(root) = &add_root {
                        this.new_terminal_tab(root.clone(), window, cx);
                    }
                });
            });
        if let Some(view) = &terminal {
            tab_bar = tab_bar.content(view.entity_id().as_u64(), view.clone());
        }
        let copy_terminal = terminal.clone();
        let controls = div()
            .flex()
            .items_center()
            .gap_2()
            .when(!action_panel, |controls| {
                controls
                    .children(
                        self.repository_select(crate::panel_repositories::Panel::Terminal, cx),
                    )
                    .child(self.project_action_trigger(cx))
            })
            .child(
                IconButton::new(Icon::Copy, "复制输出")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(terminal) = &copy_terminal {
                            terminal.update(cx, |terminal, cx| terminal.copy_output(cx));
                        }
                    })),
            )
            .when(
                !action_panel && self.terminal_ui.bottom && self.page == crate::Page::Projects,
                |controls| {
                    controls.child(
                        gpui_glint::components::Tooltip::new(
                            IconButton::new(Icon::Workflow, "切换到 Git 日志")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "project-terminal-switch-git-log".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.terminal_ui.open = false;
                                    this.terminal_ui.bottom_closing_until = None;
                                    this.terminal_ui.bottom_closing_task = None;
                                    this.project_files.update(cx, |files, cx| {
                                        if !files.is_git_log_bottom_open() {
                                            files.toggle_git_log_bottom(cx);
                                        }
                                    });
                                    cx.notify();
                                })),
                            "切换到 Git 日志",
                        )
                        .theme(self.theme)
                        .render(cx),
                    )
                },
            )
            .when(!action_panel, |controls| {
                controls.child(
                    IconButton::new(
                        if self.terminal_ui.bottom {
                            Icon::Sidebar
                        } else {
                            Icon::ChevronDown
                        },
                        "切换终端位置",
                    )
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-terminal-dock".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_terminal_position(if this.terminal_ui.bottom {
                            Position::Right
                        } else {
                            Position::Bottom
                        });
                        cx.notify();
                    })),
                )
            })
            .child(
                IconButton::new(Icon::Close, "隐藏终端（继续运行）")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "project-terminal-hide".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if action_panel {
                            this.project_actions.panel = false;
                        } else {
                            this.terminal_ui.open = false;
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    })),
            );
        let bottom = action_panel || self.terminal_ui.bottom;
        let height = self.terminal_ui.bottom_height();
        let dragging = self.terminal_ui.bottom_resize.is_some();
        let islands = self.theme.is_jetbrains_islands();
        let resize_handle = bottom.then(|| {
            let p = self.theme.palette();
            div()
                .id("project-terminal-resize")
                .debug_selector(|| "project-terminal-resize".into())
                .group("project-terminal-resize-group")
                .w_full()
                .h(px(if islands { 6. } else { TERMINAL_DIVIDER_HEIGHT }))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor(gpui::CursorStyle::ResizeUpDown)
                .child(
                    div()
                        .w_full()
                        .h(px(if dragging { 2. } else { 1. }))
                        .when(dragging, |el| el.bg(rgb(p.accent)))
                        .when(!dragging && !islands, |el| el.bg(rgb(p.border)))
                        .group_hover("project-terminal-resize-group", move |style| {
                            style.h(px(2.)).bg(rgb(p.accent))
                        }),
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        this.terminal_ui.bottom_resize =
                            Some((event.position.y, this.terminal_ui.bottom_height()));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
        });
        terminal_panel(
            tab_bar.trailing(controls).render(),
            self.theme,
            bottom,
            self.layout.right_sidebar_width,
            height,
            resize_handle,
            if action_panel {
                self.project_actions.panel
            } else {
                self.terminal_ui.open
            },
        )
    }

    pub(super) fn sync_bottom_terminal_animation(&mut self, cx: &mut Context<Self>) {
        const CLOSE: std::time::Duration = std::time::Duration::from_millis(200);
        let open_bottom = self.terminal_ui.open && self.terminal_ui.bottom;
        if open_bottom {
            self.terminal_ui.was_bottom_open = true;
            self.terminal_ui.bottom_closing_until = None;
            self.terminal_ui.bottom_closing_task = None;
            return;
        }
        self.terminal_ui.bottom_resize = None;
        if self.terminal_ui.was_bottom_open {
            self.terminal_ui.was_bottom_open = false;
            if self.terminal_ui.bottom {
                self.terminal_ui.bottom_closing_until = Some(std::time::Instant::now() + CLOSE);
                self.terminal_ui.bottom_closing_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(CLOSE).await;
                    let _ = this.update(cx, |this, cx| {
                        this.terminal_ui.bottom_closing_until = None;
                        cx.notify();
                    });
                }));
            } else {
                self.terminal_ui.bottom_closing_until = None;
                self.terminal_ui.bottom_closing_task = None;
            }
        }
    }

    pub(super) fn hide_bottom_terminal_immediately(&mut self) {
        if self.terminal_ui.bottom && self.terminal_ui.open {
            self.terminal_ui.open = false;
            self.terminal_ui.bottom_closing_until = None;
            self.terminal_ui.bottom_closing_task = None;
        }
    }

    pub(super) fn show_bottom_terminal(&self) -> bool {
        self.terminal_ui.bottom
            && (self.terminal_ui.open
                || self
                    .terminal_ui
                    .bottom_closing_until
                    .is_some_and(|until| until > std::time::Instant::now()))
    }

    pub(super) fn project_terminal_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.tabbed_terminal_panel(
            self.panel_repository_root(crate::panel_repositories::Panel::Terminal),
            false,
            cx,
        )
        .debug_selector(|| "project-terminal-sidebar".into())
    }
}

/// Both dock positions and project actions use this same PTY view and frame.
pub(super) fn terminal_panel(
    tabs: gpui::Div,
    theme: ThemePreset,
    bottom: bool,
    width: f32,
    height: f32,
    resize_handle: Option<gpui::Stateful<gpui::Div>>,
    open: bool,
) -> gpui::Div {
    use gpui::AnimationExt as _;
    let p = theme.palette();
    let has_resize = resize_handle.is_some();
    let islands = theme.is_jetbrains_islands();
    let (outer_resize, inner_resize) = if islands && bottom {
        (resize_handle, None)
    } else {
        (None, resize_handle)
    };
    let panel_card = div()
        .min_h_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .bg(rgb(p.panel))
        .when(islands && bottom, |view| {
            let card_h = (height - if has_resize { 6. } else { 0. }).max(80.);
            view.w_full()
                .h(px(card_h))
                .rounded(px(10.))
                .border_1()
                .border_color(gpui::rgba(theme.glass_line()))
                .overflow_hidden()
        })
        .when(!islands && bottom, |view| {
            view.w_full()
                .h(px(height))
                .border_color(rgb(p.border))
                .when(!has_resize, |view| view.border_t_1())
        })
        .when(!bottom, |view| {
            view.w(px(width))
                .h_full()
                .border_color(rgb(p.border))
                .when(islands, |view| {
                    view.rounded(px(10.))
                        .border_1()
                        .border_color(gpui::rgba(theme.glass_line()))
                        .overflow_hidden()
                })
                .when(!islands, |view| view.border_l_1())
        })
        .children(inner_resize)
        .child(tabs)
        .when(islands, |el| el.child(gpui_glint::components::island_corners(theme)));
    let panel = if islands && bottom {
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .children(outer_resize)
            .child(panel_card)
    } else {
        panel_card
    };
    // Element state starts when the panel first appears or starts closing, so
    // opening slides it in once and closing slides it back down before unmount.
    let reveal = div()
        .overflow_hidden()
        .flex_shrink_0()
        .when(bottom, |view| view.w_full())
        .when(!bottom, |view| view.h_full())
        .child(panel)
        .with_animation(
            if bottom {
                if open {
                    "terminal-panel-enter-bottom"
                } else {
                    "terminal-panel-exit-bottom"
                }
            } else {
                "terminal-panel-enter-side"
            },
            gpui::Animation::new(std::time::Duration::from_millis(200))
                .with_easing(gpui::ease_out_quint()),
            move |view, t| {
                let factor = if bottom && !open { 1. - t } else { t };
                if bottom {
                    view.h(px(height * factor))
                } else {
                    view.w(px(width * factor))
                }
            },
        );
    div()
        .min_h_0()
        .flex_shrink_0()
        .when(bottom, |view| view.w_full())
        .when(!bottom, |view| view.h_full())
        .child(reveal)
}
