use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use crate::logging;
use sqlx::SqlitePool;

pub fn email(value: &str) -> Result<String, &'static str> {
    let normalized = value.trim().to_ascii_lowercase();
    if !normalized.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && !domain.contains('@')
            && !normalized.chars().any(char::is_whitespace)
    }) {
        return Err("Set a valid DV_NOTION_EMAIL in .env");
    }
    Ok(normalized)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

type AccountResult<T> = Result<T, Box<dyn std::error::Error>>;

pub async fn migrate(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS dv_notion_account (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            email TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn stored_hash(pool: &SqlitePool, email: &str) -> AccountResult<Option<String>> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT email, password_hash FROM dv_notion_account WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    match row {
        Some((stored_email, hash)) if stored_email == email && hash.starts_with("$argon2id$") => {
            Ok(Some(hash))
        }
        Some(_) => Err(invalid(
            "The SQLite account does not match the configured email or has an invalid hash",
        )
        .into()),
        None => Ok(None),
    }
}

pub async fn create(
    log_dir: &Path,
    pool: &SqlitePool,
    email: &str,
    configured_rotation: Option<&OsStr>,
) -> AccountResult<PathBuf> {
    if sqlx::query_scalar::<_, i64>("SELECT id FROM dv_notion_account WHERE id = 1")
        .fetch_optional(pool)
        .await?
        .is_some()
    {
        return Err(invalid("An account is already configured; not replacing it").into());
    }

    let mut entropy = [0u8; 24];
    getrandom::fill(&mut entropy)
        .map_err(|_| io::Error::other("Cannot obtain secure randomness"))?;
    let mut password = String::with_capacity(entropy.len() * 2);
    for b in entropy {
        use std::fmt::Write as _;
        write!(&mut password, "{b:02x}").unwrap();
    }

    let hash = password_auth::generate_hash(&password);
    let mut tx = pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO dv_notion_account (id, email, password_hash) VALUES (1, ?, ?) ON CONFLICT(id) DO NOTHING",
    )
    .bind(email)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(invalid("An account is already configured; not replacing it").into());
    }

    let path = logging::initial_password(log_dir, configured_rotation, email, &password)?;
    // Keep the only durable copy even when SQLite cannot confirm the commit outcome.
    if tx.commit().await.is_err() {
        return Err(io::Error::other(
            "SQLite did not confirm account creation. Keep the runtime log until you verify whether the account exists.",
        ).into());
    }
    Ok(path)
}

/// Moves a verified legacy password into the runtime log once, without changing the account.
pub fn import_initial_password(
    log_dir: &Path,
    configured_rotation: Option<&OsStr>,
    email: &str,
    hash: &str,
) -> AccountResult<Option<PathBuf>> {
    let legacy = log_dir.join("initial-password.txt");
    match fs::symlink_metadata(&legacy) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(metadata) if !metadata.is_file() => {
            return Err(invalid("Expected a regular legacy initial password file").into());
        }
        Ok(_) => {}
    }
    let password = fs::read_to_string(&legacy)?;
    let password = password.trim_end_matches(['\r', '\n']);
    password_auth::verify_password(password, hash)
        .map_err(|_| "Legacy initial password does not match the account; not importing it")?;
    let path = logging::initial_password(log_dir, configured_rotation, email, password)?;
    fs::remove_file(legacy)?;
    Ok(Some(path))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    async fn database() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        migrate(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn logs_initial_password_and_refuses_to_replace_account() {
        let pool = database().await;
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        let email = email(" Owner@example.test ").unwrap();
        let path = create(&logs, &pool, &email, None).await.unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        let event: serde_json::Value = serde_json::from_str(contents.trim()).unwrap();
        assert_eq!(event["fields"]["event"], "initial_password_generated");
        assert_eq!(event["fields"]["account"], email);
        let password = event["fields"]["initial_password"].as_str().unwrap();
        assert_eq!(password.len(), 48);
        let hash = stored_hash(&pool, &email).await.unwrap().unwrap();
        assert!(password_auth::verify_password(password, &hash).is_ok());
        assert!(!contents.contains(&hash));
        assert!(!logs.join("initial-password.txt").exists());
        assert_eq!(fs::read_dir(&logs).unwrap().count(), 1);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(create(&logs, &pool, &email, None).await.is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
        assert!(stored_hash(&pool, "else@example.test").await.is_err());
    }

    #[tokio::test]
    async fn rejects_symlink_directories_and_rolls_back_on_log_errors() {
        let pool = database().await;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        for logs in [link.clone(), link.join("logs")] {
            assert!(
                create(&logs, &pool, "owner@example.test", None)
                    .await
                    .is_err()
            );
            assert!(
                stored_hash(&pool, "owner@example.test")
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert!(!target.join("logs").exists());
        let blocked = dir.path().join("blocked");
        fs::create_dir(&blocked).unwrap();
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(blocked.join("dv-notion.jsonl")).unwrap();
        assert!(
            create(
                &blocked,
                &pool,
                "owner@example.test",
                Some(OsStr::new("never"))
            )
            .await
            .is_err()
        );
        assert!(
            stored_hash(&pool, "owner@example.test")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn imports_verified_legacy_password_once_and_preserves_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let legacy = dir.path().join("initial-password.txt");
        let password = "disposable legacy test password";
        let hash = password_auth::generate_hash(password);
        fs::write(&legacy, "wrong password\n").unwrap();
        assert!(import_initial_password(dir.path(), None, "owner@example.test", &hash).is_err());
        assert!(legacy.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        fs::write(&legacy, format!("{password}\n")).unwrap();
        let path = import_initial_password(dir.path(), None, "owner@example.test", &hash)
            .unwrap()
            .unwrap();
        assert!(!legacy.exists());
        let contents = fs::read_to_string(&path).unwrap();
        let event: serde_json::Value = serde_json::from_str(contents.trim()).unwrap();
        assert_eq!(event["fields"]["initial_password"], password);
        assert!(
            import_initial_password(dir.path(), None, "owner@example.test", &hash)
                .unwrap()
                .is_none()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
    }
}
