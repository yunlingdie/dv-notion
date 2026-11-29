use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use sqlx::SqlitePool;
// Dedicated private output file; never part of the regular runtime logs.
const PASSWORD_FILENAME: &str = "initial-password.txt";

pub fn email(value: &str) -> Result<String, &'static str> {
    let normalized = value.trim().to_ascii_lowercase();
    if !normalized.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && !domain.contains('@')
            && !normalized.chars().any(char::is_whitespace)
    }) {
        return Err("Set a valid DV_NOTION_EMAIL in .env or the process environment");
    }
    Ok(normalized)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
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
fn directory(path: &Path, private: bool) -> io::Result<()> {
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
fn directory(_: &Path, _: bool) -> io::Result<()> {
    Err(invalid(
        "Automatic account setup requires a Unix filesystem with private permissions",
    ))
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

pub async fn create(log_dir: &Path, pool: &SqlitePool, email: &str) -> AccountResult<PathBuf> {
    if sqlx::query_scalar::<_, i64>("SELECT id FROM dv_notion_account WHERE id = 1")
        .fetch_optional(pool)
        .await?
        .is_some()
    {
        return Err(invalid("An account is already configured; not replacing it").into());
    }

    directory(log_dir, false)?;
    let password_path = log_dir.join(PASSWORD_FILENAME);
    if exists(&password_path)? {
        return Err(invalid("The initial password file already exists; not replacing it").into());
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

    let mut secret = tempfile::Builder::new()
        .prefix(".dv-notion-initial-password-")
        .tempfile_in(log_dir)?;
    writeln!(secret, "{password}")?;
    secret.as_file().sync_all()?;
    secret
        .persist_noclobber(&password_path)
        .map_err(|e| e.error)?;

    // Do not delete the only copy of the password if the commit outcome is uncertain.
    if tx.commit().await.is_err() {
        return Err(io::Error::other(
            "SQLite did not confirm account creation. Keep the private password file until you verify whether the account exists.",
        ).into());
    }
    Ok(password_path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    async fn database() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        migrate(&pool).await.unwrap();
        pool
    }

    /// Verifies direct private output and preserves the existing SQLite credentials.
    #[tokio::test]
    async fn creates_private_password_and_refuses_to_replace_it() {
        let pool = database().await;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let email = email(" Owner@example.test ").unwrap();
        let path = create(&root.join("logs"), &pool, &email).await.unwrap();
        let password = fs::read_to_string(&path).unwrap();
        assert_eq!(password.trim().len(), 48);
        let hash = stored_hash(&pool, &email).await.unwrap().unwrap();
        assert!(password_auth::verify_password(password.trim(), &hash).is_ok());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path, root.join("logs/initial-password.txt"));
        assert!(!root.join("logs/account-bootstrap").exists());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(create(&root.join("logs"), &pool, &email).await.is_err());
        assert!(fs::read_to_string(path).unwrap() == password);
        assert!(stored_hash(&pool, "else@example.test").await.is_err());
    }

    /// Refuse a symlink in the parent path before creating files outside the requested tree.
    #[tokio::test]
    async fn rejects_a_symlink_in_the_log_directory_parents() {
        let pool = database().await;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        assert!(
            create(&link.join("logs"), &pool, "owner@example.test")
                .await
                .is_err()
        );
        assert!(!target.join("logs").exists());
        assert!(
            stored_hash(&pool, "owner@example.test")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn rejects_a_symlink_and_preserves_an_existing_secret() {
        let pool = database().await;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::os::unix::fs::symlink(root, root.join("logs")).unwrap();
        assert!(
            create(&root.join("logs"), &pool, "owner@example.test")
                .await
                .is_err()
        );
        assert!(
            stored_hash(&pool, "owner@example.test")
                .await
                .unwrap()
                .is_none()
        );
        fs::remove_file(root.join("logs")).unwrap();
        directory(&root.join("logs"), false).unwrap();
        fs::write(root.join("logs").join(PASSWORD_FILENAME), "existing").unwrap();
        assert!(
            create(&root.join("logs"), &pool, "owner@example.test")
                .await
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(root.join("logs").join(PASSWORD_FILENAME)).unwrap(),
            "existing"
        );
        assert!(
            stored_hash(&pool, "owner@example.test")
                .await
                .unwrap()
                .is_none()
        );
    }
}
