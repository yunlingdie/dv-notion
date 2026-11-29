use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use tower_sessions::cookie::time::{self, OffsetDateTime};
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

#[cfg(unix)]
fn private_mode(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o077 == 0
}

#[cfg(not(unix))]
fn private_mode(_: &fs::Metadata) -> bool {
    false
}

fn require_directory(path: &Path, private: bool) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    let shared_writes = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o022 != 0
    };
    #[cfg(not(unix))]
    let shared_writes = true;
    if !metadata.is_dir() || shared_writes || (private && !private_mode(&metadata)) {
        return Err(invalid(
            "Expected a real directory with owner-only access for private account data",
        ));
    }
    Ok(())
}

/// Validates real parent directories before creating or checking the log directory.
#[cfg(unix)]
fn private_directory(path: &Path, private: bool) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    // Check every parent before creating anything so a symbolic link cannot redirect output.
    for parent in path.ancestors().skip(1) {
        // Parents must already exist as real directories, including intermediate components.
        if !fs::symlink_metadata(parent)?.is_dir() {
            return Err(invalid(
                "Log directory parents must be real directories, not symbolic links",
            ));
        }
    }
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    require_directory(path, private)
}

#[cfg(not(unix))]
fn private_directory(_: &Path, _: bool) -> io::Result<()> {
    Err(invalid(
        "Automatic account setup requires a Unix filesystem with private permissions",
    ))
}

/// Appends the one-time initial password directly to the selected runtime log.
/// This synchronous write bypasses verbosity filters and is durable before account commit.
pub fn initial_password(
    directory: &Path,
    configured_rotation: Option<&OsStr>,
    account: &str,
    password: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let rotation = rotation(configured_rotation)?;
    // Password-bearing logs require an owner-only directory as well as private files.
    private_directory(directory, true)?;
    let now = OffsetDateTime::now_utc();
    let path = directory.join(filename(&rotation, now));
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(invalid("Expected a regular runtime log file, not a symbolic link").into());
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    let record = serde_json::json!({
        "timestamp": now.format(&time::format_description::well_known::Rfc3339)?,
        "level": "INFO",
        "fields": {
            "event": "initial_password_generated",
            "account": account,
            "initial_password": password,
        },
        "target": TARGET,
    });
    let mut line = serde_json::to_vec(&record)?;
    line.push(b'\n');
    file.write_all(&line)?;
    file.sync_all()?;
    Ok(path)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Matches tracing-appender's UTC filename convention, including Sunday-based weeks.
fn filename(rotation: &Rotation, mut now: OffsetDateTime) -> String {
    if *rotation == Rotation::NEVER {
        return "dv-notion.jsonl".into();
    }
    if *rotation == Rotation::WEEKLY {
        now -= time::Duration::days(now.weekday().number_days_from_sunday().into());
    }
    let mut date = format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day()
    );
    if *rotation == Rotation::HOURLY || *rotation == Rotation::MINUTELY {
        date.push_str(&format!("-{:02}", now.hour()));
    }
    if *rotation == Rotation::MINUTELY {
        date.push_str(&format!("-{:02}", now.minute()));
    }
    format!("dv-notion.{date}.jsonl")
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

/// Parses calendar-based UTC rotation periods without accepting arbitrary directives.
fn rotation(value: Option<&OsStr>) -> Result<Rotation, &'static str> {
    let value = value
        .unwrap_or(OsStr::new(""))
        .to_str()
        .ok_or("DV_NOTION_LOG_ROTATION must be minutely, hourly, daily, weekly, or never")?
        .trim()
        .to_ascii_lowercase();
    match value.as_str() {
        "minutely" => Ok(Rotation::MINUTELY),
        "hourly" => Ok(Rotation::HOURLY),
        "" | "daily" => Ok(Rotation::DAILY),
        "weekly" => Ok(Rotation::WEEKLY),
        "never" => Ok(Rotation::NEVER),
        _ => Err("DV_NOTION_LOG_ROTATION must be minutely, hourly, daily, weekly, or never"),
    }
}

/// Builds a rotating JSON writer with exact target filtering and no inherited span fields.
fn subscriber(
    directory: &Path,
    level: LevelFilter,
    rotation: Rotation,
) -> Result<(impl Subscriber + Send + Sync, WorkerGuard), Box<dyn std::error::Error>> {
    let appender = RollingFileAppender::builder()
        .rotation(rotation)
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
    configured_rotation: Option<&OsStr>,
) -> Result<WorkerGuard, Box<dyn std::error::Error>> {
    let (subscriber, guard) = subscriber(
        directory,
        level(configured_level)?,
        rotation(configured_rotation)?,
    )?;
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

    #[test]
    fn validates_rotation_and_uses_daily_by_default() {
        assert_eq!(rotation(None).unwrap(), Rotation::DAILY);
        assert_eq!(rotation(Some(OsStr::new(" "))).unwrap(), Rotation::DAILY);
        for (value, expected) in [
            ("minutely", Rotation::MINUTELY),
            ("hourly", Rotation::HOURLY),
            ("DAILY", Rotation::DAILY),
            ("weekly", Rotation::WEEKLY),
            (" never ", Rotation::NEVER),
        ] {
            assert_eq!(rotation(Some(OsStr::new(value))).unwrap(), expected);
        }
        for value in ["monthly", "1h", "invalid-rotation-sentinel"] {
            let error = rotation(Some(OsStr::new(value))).unwrap_err();
            assert!(!error.contains(value));
        }
    }

    #[test]
    fn writes_each_rotation_to_the_expected_filename() {
        for (value, pattern) in [
            ("minutely", "dv-notion.YYYY-MM-DD-HH-MM.jsonl"),
            ("hourly", "dv-notion.YYYY-MM-DD-HH.jsonl"),
            ("daily", "dv-notion.YYYY-MM-DD.jsonl"),
            ("weekly", "dv-notion.YYYY-MM-DD.jsonl"),
            ("never", "dv-notion.jsonl"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let period = rotation(Some(OsStr::new(value))).unwrap();
            let (subscriber, guard) = subscriber(temp.path(), LevelFilter::INFO, period).unwrap();
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: TARGET, event = "rotation_test");
            });
            drop(guard);
            let files: Vec<_> = std::fs::read_dir(temp.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            // A minute boundary can create a second file; all output must use the chosen format.
            assert!(!files.is_empty());
            let mut events = Vec::new();
            for path in files {
                let name = path.file_name().unwrap().to_str().unwrap();
                assert_eq!(name.len(), pattern.len());
                assert!(name.starts_with("dv-notion."));
                assert!(name.ends_with(".jsonl"));
                if value == "never" {
                    assert_eq!(name, pattern);
                }
                for line in std::fs::read_to_string(path).unwrap().lines() {
                    events.push(serde_json::from_str::<serde_json::Value>(line).unwrap());
                }
            }
            assert_eq!(events.len(), 1);
            assert_eq!(events[0]["fields"]["event"], "rotation_test");
        }
    }

    #[cfg(unix)]
    #[test]
    fn initial_password_joins_runtime_logs_and_bypasses_level_filters() {
        use std::os::unix::fs::PermissionsExt;
        for period in ["minutely", "hourly", "daily", "weekly", "never"] {
            let temp = tempfile::tempdir().unwrap();
            let directory = temp.path().join("logs");
            let off = tracing_subscriber::registry().with(LevelFilter::OFF);
            let path = tracing::subscriber::with_default(off, || {
                initial_password(
                    &directory,
                    Some(OsStr::new(period)),
                    "owner@example.test",
                    "disposable-password-sentinel",
                )
                .unwrap()
            });
            let configured = rotation(Some(OsStr::new(period))).unwrap();
            let (subscriber, guard) =
                subscriber(&directory, LevelFilter::INFO, configured).unwrap();
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: TARGET, event = "runtime_test");
            });
            drop(guard);
            assert_eq!(
                fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert!(!directory.join("initial-password.txt").exists());
            let mut events = Vec::new();
            for entry in fs::read_dir(&directory).unwrap() {
                let path = entry.unwrap().path();
                assert_eq!(path.extension(), Some(OsStr::new("jsonl")));
                for line in fs::read_to_string(path).unwrap().lines() {
                    events.push(serde_json::from_str::<serde_json::Value>(line).unwrap());
                }
            }
            assert_eq!(events.len(), 2);
            let initial = events
                .iter()
                .find(|event| event["fields"]["event"] == "initial_password_generated")
                .unwrap();
            assert_eq!(
                initial["fields"]["initial_password"],
                "disposable-password-sentinel"
            );
            assert!(
                events
                    .iter()
                    .any(|event| event["fields"]["event"] == "runtime_test")
            );
        }
    }

    /// Verifies runtime output, level filtering, queue flushing, and dependency isolation.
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
            let (subscriber, guard) = subscriber(temp.path(), level, Rotation::DAILY).unwrap();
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
            // Inspect the runtime output without enabling sensitive dependency events.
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
        }
    }
}
