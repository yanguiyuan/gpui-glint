use super::*;

#[cfg(windows)]
pub(super) fn git_bash_startup(bash: &Path) -> Result<(Vec<String>, PathBuf), String> {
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
    let content = include_str!("../../assets/git-bash-init.bash");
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
pub(super) fn shell_options(root: &Path) -> Result<(tty::Options, String), String> {
    shell_options_with_command(root, None)
}

pub(super) fn normalize_terminal_working_dir(root: &Path) -> PathBuf {
    let clean = gpui_glint::paths::display_path(root);
    let path = PathBuf::from(clean);
    #[cfg(windows)]
    if let Ok(canon) = path.canonicalize() {
        return PathBuf::from(gpui_glint::paths::display_path(&canon));
    }
    path
}

pub(super) fn shell_options_with_command(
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
pub(super) fn task_script(command: &str, token: &str, powershell: bool) -> String {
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
pub(super) struct Listener {
    pub(super) wake: async_channel::Sender<()>,
    pub(super) sender: Arc<OnceLock<EventLoopSender>>,
    pub(super) exited: Arc<AtomicBool>,
    pub(super) exit_code: Arc<Mutex<Option<i32>>>,
    pub(super) completion: Option<String>,
    pub(super) size: Arc<Mutex<WindowSize>>,
    pub(super) colors: Arc<Mutex<TerminalColors>>,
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

pub(super) struct Size {
    pub(super) columns: usize,
    pub(super) rows: usize,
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
pub(super) struct Session {
    pub(super) term: Arc<FairMutex<Term<Listener>>>,
    pub(super) sender: EventLoopSender,
    pub(super) listener: Listener,
    #[allow(dead_code)] // Read in unit tests.
    pub(super) label: String,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}
impl Session {
    #[cfg(all(test, windows))]
    pub(super) fn start(
        root: &Path,
        theme: ThemePreset,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        Self::start_command(root, theme, None)
    }
    pub(super) fn start_command(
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
    pub(super) fn input(&self, bytes: Vec<u8>) {
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        let _ = self.sender.send(Msg::Input(Cow::Owned(bytes)));
    }
    pub(super) fn resize(&self, columns: usize, rows: usize, cell_width: f32) {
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
pub(super) fn color(value: Color, colors: TerminalColors) -> u32 {
    match value {
        Color::Spec(rgb) => u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b),
        Color::Indexed(index) => ansi_color(index as usize, colors),
        Color::Named(name) => ansi_color(name as usize, colors),
    }
}

pub(crate) fn output_color(value: Color, theme: ThemePreset) -> u32 {
    color(value, TerminalColors::for_theme(theme))
}

// Use grid cells rather than screen text offsets so wide characters, scrollback,
// ANSI styling and soft-wrapped paths retain the correct click position.
pub(super) fn terminal_logical_line<T: EventListener>(term: &Term<T>, point: TermPoint) -> (String, usize) {
    let line = terminal_line_snapshot(term, point);
    (line.text, line.offset)
}

pub(super) struct TerminalLine {
    pub(super) text: String,
    pub(super) offset: usize,
    pub(super) cells: Vec<(TermPoint, Range<usize>)>,
}

pub(super) fn terminal_line_snapshot<T: EventListener>(term: &Term<T>, point: TermPoint) -> TerminalLine {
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

pub(super) fn output_path(value: &str, root: &Path) -> Option<(PathBuf, Option<usize>)> {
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
pub(super) enum OutputLink {
    File { path: PathBuf, line: Option<usize> },
    Url(String),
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

pub(super) fn resolve_output_target(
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
pub(super) fn resolve_output_path(text: &str, offset: usize, root: &Path) -> Option<(PathBuf, Option<usize>)> {
    resolve_output_link(text, offset, root).map(|(path, _, line)| (path, line))
}

pub(super) fn resolve_output_link(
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