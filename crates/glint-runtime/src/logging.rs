use std::{
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};
use tracing::{
    Event, Level, Metadata, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone, Copy)]
struct LogFilters {
    file: Level,
    stderr: Level,
}

impl LogFilters {
    fn from_env() -> Self {
        match std::env::var("GLINT_LOG")
            .ok()
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("trace") => Self {
                file: Level::TRACE,
                stderr: Level::TRACE,
            },
            Some("debug") => Self {
                file: Level::DEBUG,
                stderr: Level::DEBUG,
            },
            Some("info") => Self {
                file: Level::INFO,
                stderr: Level::INFO,
            },
            Some("warn") => Self {
                file: Level::WARN,
                stderr: Level::WARN,
            },
            Some("error") => Self {
                file: Level::ERROR,
                stderr: Level::ERROR,
            },
            _ => Self {
                file: Level::INFO,
                stderr: Level::WARN,
            },
        }
    }

    fn max_level(self) -> Level {
        if self.file > self.stderr {
            self.file
        } else {
            self.stderr
        }
    }
}

struct RotatingFile {
    path: PathBuf,
    file: Option<File>,
    written: u64,
}

impl RotatingFile {
    fn open(path: PathBuf) -> Self {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let written = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self {
            path,
            file,
            written,
        }
    }

    fn write_line(&mut self, line: &str) {
        if self.written >= MAX_LOG_BYTES {
            self.rotate();
        }
        if let Some(file) = self.file.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            self.written += line.len() as u64;
        }
    }

    fn rotate(&mut self) {
        self.file = None;
        let rotated = PathBuf::from(format!("{}.1", self.path.display()));
        let _ = std::fs::remove_file(&rotated);
        let _ = std::fs::rename(&self.path, &rotated);
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
        self.written = 0;
    }
}

struct GlintSubscriber {
    filters: LogFilters,
    sink: Option<Mutex<RotatingFile>>,
    next_span_id: AtomicU64,
}

impl GlintSubscriber {
    fn new(log_path: Option<PathBuf>) -> Self {
        Self {
            filters: LogFilters::from_env(),
            sink: log_path.map(|path| Mutex::new(RotatingFile::open(path))),
            next_span_id: AtomicU64::new(1),
        }
    }
}

struct FieldFormatter {
    message: Option<String>,
    fields: String,
}

impl FieldFormatter {
    fn new() -> Self {
        Self {
            message: None,
            fields: String::new(),
        }
    }
}

impl Visit for FieldFormatter {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = Some(format!("{value:?}"));
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_owned());
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }
}

impl Subscriber for GlintSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= self.filters.max_level()
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span_id.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let level = *event.metadata().level();
        if level > self.filters.max_level() {
            return;
        }
        let mut visitor = FieldFormatter::new();
        event.record(&mut visitor);

        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let target = event.metadata().target();
        let message = visitor.message.as_deref().unwrap_or("");
        let line = format!(
            "[{now}] {level:<5} {target} - {message}{}\n",
            visitor.fields
        );

        if level <= self.filters.stderr {
            let mut stderr = std::io::stderr().lock();
            let _ = stderr.write_all(line.as_bytes());
        }
        if level <= self.filters.file
            && let Some(sink) = &self.sink
            && let Ok(mut guard) = sink.lock()
        {
            guard.write_line(&line);
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn sanitize_app_name(app_name: &str) -> String {
    let cleaned: String = app_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "glint".into()
    } else {
        cleaned
    }
}

/// Returns the default directory used for rolling application logs on the current OS.
pub fn default_log_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Logs/Glint"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(|base| PathBuf::from(base).join("Glint").join("logs"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
            .map(|base| base.join("glint/logs"))
    }
}

/// Returns the log file path for `app_name` inside [`default_log_dir`].
pub fn log_file_path(app_name: &str) -> Option<PathBuf> {
    default_log_dir().map(|dir| dir.join(format!("{}.log", sanitize_app_name(app_name))))
}

/// Initializes process-wide structured logging once; safe to call repeatedly.
pub fn init(app_name: &str) {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        init_with_path(log_file_path(app_name));
    });
}

fn init_with_path(log_path: Option<PathBuf>) {
    let subscriber = GlintSubscriber::new(log_path);
    let _ = tracing::subscriber::set_global_default(subscriber);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_is_idempotent_and_rotating_file_rotates_above_limit() {
        use std::path::Path;
        init("glint-runtime-test");
        init("glint-runtime-test");

        let dir = tempfile::tempdir().unwrap();
        let path: &Path = &dir.path().join("app.log");
        let mut sink = RotatingFile::open(path.to_path_buf());
        sink.written = MAX_LOG_BYTES;
        sink.write_line("[test] INFO glint - rotated\n");
        drop(sink);

        assert!(path.exists());
        assert!(PathBuf::from(format!("{}.1", path.display())).exists());
    }
}
