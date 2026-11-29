use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use tracing::Subscriber;
use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{RollingFileAppender, Rotation},
};
use tracing_subscriber::{
    filter::{self, LevelFilter},
    prelude::*,
};

/// The only accepted tracing target; dependency logs and their sensitive fields stay disabled.
pub const TARGET: &str = "dv_notion::runtime";

/// Resolves the shared log directory from the startup directory, defaulting to its logs subdirectory.
pub fn directory(configured: Option<&OsStr>) -> std::io::Result<PathBuf> {
    // Missing or empty settings use logs/; absolute paths stay absolute and other paths use the cwd.
    let path = configured
        .filter(|value| !value.is_empty())
        .unwrap_or(OsStr::new("logs"));
    Ok(std::env::current_dir()?.join(path))
}

/// Parses only a level, preventing environment directives from enabling dependency logging.
fn level(value: Option<&OsStr>) -> Result<LevelFilter, Box<dyn std::error::Error>> {
    let value = value
        .unwrap_or(OsStr::new("info"))
        .to_str()
        .ok_or("DV_NOTION_LOG_LEVEL must be valid text")?
        .trim();
    // An empty optional setting has the same default as an absent setting.
    if value.is_empty() {
        return Ok(LevelFilter::INFO);
    }
    value
        .parse()
        .map_err(|_| "DV_NOTION_LOG_LEVEL must be trace, debug, info, warn, error, or off".into())
}

/// Builds a daily JSON writer with exact target filtering and no inherited span fields.
fn subscriber(
    directory: &Path,
    level: LevelFilter,
) -> Result<(impl Subscriber + Send + Sync, WorkerGuard), Box<dyn std::error::Error>> {
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("dv-notion")
        .filename_suffix("jsonl")
        .build(directory)
        .map_err(|_| "Unable to open the runtime log directory")?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let subscriber = tracing_subscriber::registry()
        .with(level)
        .with(filter::filter_fn(|metadata| metadata.target() == TARGET))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_ansi(false)
                .with_current_span(false)
                .with_span_list(false)
                .with_writer(writer),
        );
    Ok((subscriber, guard))
}

/// Installs runtime logging and returns the guard that must live until program exit.
pub fn init(
    directory: &Path,
    configured_level: Option<&OsStr>,
) -> Result<WorkerGuard, Box<dyn std::error::Error>> {
    let (subscriber, guard) = subscriber(directory, level(configured_level)?)?;
    subscriber
        .try_init()
        .map_err(|_| "Unable to install runtime logging")?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks defaults and rejects directives that could enable sensitive dependency events.
    #[test]
    fn defaults_and_level_validation() {
        assert_eq!(level(None).unwrap(), LevelFilter::INFO);
        assert_eq!(level(Some(OsStr::new(" "))).unwrap(), LevelFilter::INFO);
        assert_eq!(
            level(Some(OsStr::new("DEBUG"))).unwrap(),
            LevelFilter::DEBUG
        );
        assert!(level(Some(OsStr::new("sqlx=trace"))).is_err());
        assert!(level(Some(OsStr::new("invalid"))).is_err());
        let default_dir = std::env::current_dir().unwrap().join("logs");
        assert_eq!(directory(None).unwrap(), default_dir);
        assert_eq!(directory(Some(OsStr::new(""))).unwrap(), default_dir);
        assert_eq!(
            directory(Some(OsStr::new("relative-logs"))).unwrap(),
            std::env::current_dir().unwrap().join("relative-logs")
        );
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(
            directory(Some(temp.path().as_os_str())).unwrap(),
            temp.path()
        );
    }

    /// Verifies file output, filtering, queue flushing, and isolation from the password file.
    #[test]
    fn writes_json_filters_levels_and_excludes_dependency_secrets() {
        // Exercise each verbosity boundary using independent subscribers and temporary directories.
        for (level, expected) in [
            (LevelFilter::INFO, vec!["info", "warn", "error"]),
            (LevelFilter::DEBUG, vec!["debug", "info", "warn", "error"]),
            (
                LevelFilter::TRACE,
                vec!["trace", "debug", "info", "warn", "error"],
            ),
            (LevelFilter::WARN, vec!["warn", "error"]),
            (LevelFilter::ERROR, vec!["error"]),
            (LevelFilter::OFF, vec![]),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let password_path = temp.path().join("initial-password.txt");
            std::fs::write(&password_path, "private-password-sentinel").unwrap();
            let (subscriber, guard) = subscriber(temp.path(), level).unwrap();
            tracing::subscriber::with_default(subscriber, || {
                let _span = tracing::info_span!(target: "dependency", "request", cookie = "cookie-sentinel").entered();
                tracing::error!(target: "sqlx::query", password = "password-sentinel", hash = "$argon2id$hash-sentinel", cookie = "cookie-sentinel", authorization = "Bearer auth-sentinel", session_id = "session-sentinel", body = "body-sentinel", env = "env-sentinel");
                tracing::error!(target: "dv_notion::runtime_extra", secret = "prefix-sentinel");
                tracing::trace!(target: TARGET, event = "trace");
                tracing::debug!(target: TARGET, event = "debug");
                tracing::info!(target: TARGET, event = "info");
                tracing::warn!(target: TARGET, event = "warn");
                tracing::error!(target: TARGET, event = "error");
            });
            drop(guard);
            // Inspect only the runtime files, leaving the separate password file untouched.
            let files: Vec<_> = std::fs::read_dir(temp.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension() == Some(OsStr::new("jsonl")))
                .collect();
            assert_eq!(files.len(), 1);
            let name = files[0].file_name().unwrap().to_str().unwrap();
            assert!(name.starts_with("dv-notion."));
            assert_eq!(name.len(), "dv-notion.YYYY-MM-DD.jsonl".len());
            let contents = std::fs::read_to_string(&files[0]).unwrap();
            assert!(!contents.contains("sentinel"));
            // Decode each written line and compare the emitted events with this level boundary.
            let events: Vec<serde_json::Value> = contents
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let actual: Vec<_> = events
                .iter()
                .map(|event| event["fields"]["event"].as_str().unwrap())
                .collect();
            assert_eq!(actual, expected);
            assert_eq!(
                std::fs::read_to_string(password_path).unwrap(),
                "private-password-sentinel"
            );
        }
    }
}
