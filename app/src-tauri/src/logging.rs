//! File logging, the in-memory list of recent errors and the panic hook.
//!
//! Logs go to `%LOCALAPPDATA%\KodaFX\logs`, one file per day, keeping the last
//! [`MAX_LOG_FILES`]. Writes are synchronous (the volume is low and control-thread only) so that a
//! panic is on disk before the process aborts. The real-time audio threads never log.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

/// Environment variable holding the log filter (`EnvFilter` syntax, for example `debug` or
/// `info,fs_core_service=trace`).
pub const LOG_FILTER_ENV: &str = "KODA_FX_LOG";
/// Filter used when the variable is absent or invalid; the windowing crates are chatty.
const DEFAULT_FILTER: &str = "info,tao=warn,wry=warn";
const LOG_DIR_APP: &str = "KodaFX";
const LOG_DIR_NAME: &str = "logs";
const LOG_FILE_PREFIX: &str = "koda-fx";
const LOG_FILE_SUFFIX: &str = "log";
/// Daily files kept; older ones are deleted on rotation.
pub const MAX_LOG_FILES: usize = 7;
/// Warnings and errors kept in memory for the diagnostic report.
const RECENT_ERRORS_CAPACITY: usize = 50;

/// The last warnings and errors, oldest first, shared with the diagnostic report.
#[derive(Clone, Default)]
pub struct RecentErrors(Arc<Mutex<VecDeque<String>>>);

impl RecentErrors {
    fn push(&self, line: String) {
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() == RECENT_ERRORS_CAPACITY {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    pub fn lines(&self) -> Vec<String> {
        let lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lines.iter().cloned().collect()
    }
}

/// What the rest of the application needs from the logging setup (managed Tauri state).
pub struct Logging {
    /// Where the log files are; `None` if the folder is unknown or could not be created.
    pub dir: Option<PathBuf>,
    pub recent: RecentErrors,
}

/// Installs the global subscriber and the panic hook. Call once, first thing at start-up.
pub fn init() -> Logging {
    let recent = RecentErrors::default();
    let (dir, appender) = match open_appender() {
        Ok((dir, appender)) => (Some(dir), Some(appender)),
        Err(error) => {
            eprintln!("file logging is disabled: {error}");
            (None, None)
        }
    };
    let filter =
        EnvFilter::try_from_env(LOG_FILTER_ENV).unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let file_layer = appender.map(|appender| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(appender)
    });
    let console_layer = cfg!(debug_assertions)
        .then(|| tracing_subscriber::fmt::layer().with_writer(std::io::stderr));
    let installed = tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(console_layer)
        .with(RecentErrorsLayer(recent.clone()))
        .try_init();
    if let Err(error) = installed {
        eprintln!("could not install the logger: {error}");
    }
    install_panic_hook();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "Koda FX starting; log filter from {LOG_FILTER_ENV} or `{DEFAULT_FILTER}`"
    );
    Logging { dir, recent }
}

fn log_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty())?;
    Some(PathBuf::from(base).join(LOG_DIR_APP).join(LOG_DIR_NAME))
}

fn open_appender() -> Result<(PathBuf, RollingFileAppender), String> {
    let dir = log_dir().ok_or("LOCALAPPDATA is not set")?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let appender = rolling_appender(&dir).map_err(|error| error.to_string())?;
    Ok((dir, appender))
}

fn rolling_appender(
    dir: &std::path::Path,
) -> Result<RollingFileAppender, tracing_appender::rolling::InitError> {
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .filename_suffix(LOG_FILE_SUFFIX)
        .max_log_files(MAX_LOG_FILES)
        .build(dir)
}

/// Logs every panic (thread, location, message, backtrace) before the default handling, which
/// aborts in release builds.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-text panic payload".to_owned());
        let current = std::thread::current();
        let thread = current.name().unwrap_or("unnamed");
        let location = info
            .location()
            .map(|location| location.to_string())
            .unwrap_or_default();
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            target: "panic",
            thread,
            location,
            "panic: {message}\n{backtrace}"
        );
        previous(info);
    }));
}

/// Keeps a one-line copy of every warning and error for the diagnostic report.
struct RecentErrorsLayer(RecentErrors);

impl<S: Subscriber> Layer<S> for RecentErrorsLayer {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        let level = *event.metadata().level();
        if level > Level::WARN {
            return;
        }
        let mut line = String::new();
        let _ = SystemTime.format_time(&mut Writer::new(&mut line));
        let _ = write!(line, " {level} {}:", event.metadata().target());
        event.record(&mut LineVisitor(&mut line));
        self.0.push(line);
    }
}

struct LineVisitor<'a>(&'a mut String);

impl Visit for LineVisitor<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            // A panic message carries its backtrace (kept in the file); one line is enough here.
            let message = format!("{value:?}");
            let first = message.lines().next().unwrap_or_default();
            let _ = write!(self.0, " {first}");
        } else {
            let _ = write!(self.0, " {}={value:?}", field.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::subscriber::with_default;

    #[test]
    fn recent_errors_keep_warnings_and_errors_only_and_are_bounded() {
        let recent = RecentErrors::default();
        let subscriber = tracing_subscriber::registry().with(RecentErrorsLayer(recent.clone()));
        with_default(subscriber, || {
            tracing::info!("not kept");
            tracing::warn!(code = 7, "first problem");
            for index in 0..RECENT_ERRORS_CAPACITY {
                tracing::error!(index, "later\nsecond line");
            }
        });
        let lines = recent.lines();
        assert_eq!(lines.len(), RECENT_ERRORS_CAPACITY);
        assert!(lines.iter().all(|line| !line.contains("not kept")));
        assert!(lines.iter().all(|line| !line.contains("first problem")));
        let last = lines.last().unwrap();
        assert!(last.contains("ERROR"), "{last}");
        assert!(last.contains("later"), "{last}");
        assert!(last.contains(&format!("index={}", RECENT_ERRORS_CAPACITY - 1)));
        assert!(!last.contains("second line"));
    }

    #[test]
    fn recent_errors_format_fields() {
        let recent = RecentErrors::default();
        let subscriber = tracing_subscriber::registry().with(RecentErrorsLayer(recent.clone()));
        with_default(subscriber, || tracing::warn!(code = 7, "device lost"));
        let line = &recent.lines()[0];
        assert!(line.contains(" WARN "), "{line}");
        assert!(line.contains("device lost code=7"), "{line}");
    }

    #[test]
    fn rolling_appender_writes_daily_files_in_the_folder() {
        let dir = std::env::temp_dir().join(format!("koda-fx-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let appender = rolling_appender(&dir).unwrap();
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(appender),
        );
        with_default(subscriber, || tracing::warn!("written to disk"));
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with(LOG_FILE_PREFIX) && name.ends_with(LOG_FILE_SUFFIX),
            "{name}"
        );
        let text = std::fs::read_to_string(&files[0]).unwrap();
        assert!(text.contains("written to disk"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
