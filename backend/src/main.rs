mod account;
mod config;
mod logging;

use std::{fmt, path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use axum_login::{
    AuthManagerLayerBuilder, AuthSession, AuthUser, AuthnBackend, UserId, login_required,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::Semaphore;
use tower_sessions::{
    Expiry, SessionManagerLayer,
    cookie::{SameSite, time},
};
use tower_sessions_sqlx_store::SqliteStore;

#[derive(Clone)]
struct User {
    email: String,
    password_hash: String,
    session_hash: [u8; 32],
}

impl User {
    fn new(email: String, password_hash: String) -> Self {
        // Password changes invalidate sessions without storing the verifier in SQLite.
        let session_hash = Sha256::digest(password_hash.as_bytes()).into();
        Self {
            email,
            password_hash,
            session_hash,
        }
    }
}

impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("User").finish_non_exhaustive()
    }
}

impl AuthUser for User {
    type Id = String;

    fn id(&self) -> String {
        self.email.clone()
    }

    fn session_auth_hash(&self) -> &[u8] {
        &self.session_hash
    }
}

#[derive(Deserialize)]
struct Credentials {
    email: String,
    password: String,
}

#[derive(Clone)]
struct Backend {
    user: User,
    verifier: Arc<Semaphore>,
}

impl AuthnBackend for Backend {
    type User = User;
    type Credentials = Credentials;
    type Error = tokio::task::JoinError;

    async fn authenticate(&self, credentials: Credentials) -> Result<Option<User>, Self::Error> {
        let Ok(permit) = self.verifier.clone().try_acquire_owned() else {
            return Ok(None);
        };
        let user = self.user.clone();
        // Verify even for an incorrect email, and cap concurrent expensive hashes.
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let valid =
                password_auth::verify_password(credentials.password, &user.password_hash).is_ok();
            (valid && user.email.eq_ignore_ascii_case(credentials.email.trim())).then_some(user)
        })
        .await
    }

    async fn get_user(&self, id: &UserId<Self>) -> Result<Option<User>, Self::Error> {
        Ok((id == &self.user.email).then(|| self.user.clone()))
    }
}

#[derive(Serialize)]
struct Profile {
    email: String,
}

async fn login(mut auth: AuthSession<Backend>, Json(creds): Json<Credentials>) -> Response {
    match auth.authenticate(creds).await {
        Ok(Some(user)) => match auth.login(&user).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
        Ok(None) => StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn profile(auth: AuthSession<Backend>) -> Response {
    match auth.user {
        Some(user) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(Profile { email: user.email }),
        )
            .into_response(),
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}

async fn logout(
    mut auth: AuthSession<Backend>,
    Json(_): Json<serde::de::IgnoredAny>,
) -> StatusCode {
    match auth.logout().await {
        Ok(_) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn app(user: User, store: SqliteStore, secure: bool) -> Router {
    let sessions = SessionManagerLayer::new(store)
        .with_name("dv_notion_session")
        .with_http_only(true)
        .with_same_site(SameSite::Strict)
        .with_secure(secure)
        .with_expiry(Expiry::OnInactivity(time::Duration::hours(8)));
    let backend = Backend {
        user,
        verifier: Arc::new(Semaphore::new(1)),
    };
    let protected = Router::new()
        .route("/api/auth/me", get(profile))
        .route("/api/auth/logout", post(logout))
        .route_layer(login_required!(Backend));
    Router::new()
        .route("/api/auth/login", post(login))
        .merge(protected)
        .layer(DefaultBodyLimit::max(8192))
        .layer(AuthManagerLayerBuilder::new(backend, sessions).build())
}

/// Loads configuration and keeps the log worker alive until the operation finishes.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let command = std::env::args().nth(1);
    // The manual hash command retains its dedicated terminal output without runtime logging.
    if command.as_deref() == Some("hash-password") {
        let first = rpassword::prompt_password("Password: ")?;
        let second = rpassword::prompt_password("Confirm password: ")?;
        // Reject weak or mismatched input before printing a manually requested hash.
        if first.len() < 12 || first != second {
            return Err("Passwords must match and contain at least 12 bytes".into());
        }
        println!("{}", password_auth::generate_hash(first));
        return Ok(());
    }

    let file = config::load(std::path::Path::new(".env"))?;
    let config = |key: &str| file.get(key).map(String::as_str);
    let log_dir = logging::directory(config("DV_NOTION_LOG_DIR"))?;
    // Account initialization writes its initial password synchronously to the runtime log.
    if command.as_deref() == Some("create-account") {
        return run(command.as_deref(), config, &log_dir).await;
    }
    let _log_guard = logging::init(
        &log_dir,
        config("DV_NOTION_LOG_LEVEL"),
        config("DV_NOTION_LOG_ROTATION"),
    )?;
    tracing::info!(target: logging::TARGET, event = "backend_starting");
    let result = run(command.as_deref(), config, &log_dir).await;
    // Report a fixed event so database or authentication errors cannot expose their values.
    if result.is_err() {
        tracing::error!(target: logging::TARGET, event = "backend_failed");
    }
    result
}

/// Runs account setup or the HTTP server using the existing configuration and shared log directory.
async fn run<'a>(
    command: Option<&str>,
    config: impl Fn(&str) -> Option<&'a str>,
    log_dir: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let required_text = |key: &str| config(key).ok_or_else(|| format!("Set {key} in .env"));
    let email = account::email(required_text("DV_NOTION_EMAIL")?)?;
    let manual_hash = config("DV_NOTION_PASSWORD_HASH").filter(|value| !value.trim().is_empty());
    // Only the existing setup command or normal server startup may use account data.
    match command {
        Some("create-account") if manual_hash.is_some() => {
            return Err(
                "An account is already configured by DV_NOTION_PASSWORD_HASH; not replacing it"
                    .into(),
            );
        }
        Some("create-account") | None => {}
        Some(_) => {
            return Err(
                "Expected create-account, hash-password, or no command to run the server".into(),
            );
        }
    }
    let db_path = PathBuf::from(
        config("DV_NOTION_SESSION_DB")
            .filter(|value| !value.is_empty())
            .ok_or("Set DV_NOTION_SESSION_DB to a private SQLite file path")?,
    );
    // Relative database paths could silently open a different account database.
    if !db_path.is_absolute() {
        return Err("DV_NOTION_SESSION_DB must be an absolute path".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&db_path)?;
    }
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(db_path)
                .create_if_missing(true),
        )
        .await?;
    account::migrate(&pool).await?;
    // Generate credentials only for the explicit setup command, outside tracing.
    if command == Some("create-account") {
        let path =
            account::create(log_dir, &pool, &email, config("DV_NOTION_LOG_ROTATION")).await?;
        println!(
            "Account created. Find initial_password in {}.",
            path.display()
        );
        return Ok(());
    }
    let listen_addr = config::listen_addr(config("DV_NOTION_HOST"), config("DV_NOTION_PORT"))?;
    // Prefer the stored account; the manual hash remains a compatibility fallback.
    let password_hash = match account::stored_hash(&pool, &email).await? {
        Some(hash) => hash,
        None => manual_hash
            .ok_or("No account password is configured; run create-account first")?
            .to_owned(),
    };
    // Refuse unsupported password verifiers before accepting login requests.
    if !password_hash.starts_with("$argon2id$") {
        return Err("Configure a valid Argon2id password hash".into());
    }
    if let Some(path) = account::import_initial_password(
        log_dir,
        config("DV_NOTION_LOG_ROTATION"),
        &email,
        &password_hash,
    )? {
        println!("Initial password moved into {}.", path.display());
    }
    tracing::debug!(target: logging::TARGET, event = "account_loaded");
    let store = SqliteStore::new(pool);
    store.migrate().await?;
    let secure = config("DV_NOTION_INSECURE_LOCAL_HTTP") != Some("1");
    let app = app(User::new(email, password_hash), store, secure);
    let listener = tokio::net::TcpListener::bind(listen_addr).await?;
    tracing::info!(target: logging::TARGET, event = "backend_started", address = %listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    tracing::info!(target: logging::TARGET, event = "backend_stopped");
    Ok(())
}

/// Stops accepting requests on Ctrl-C or SIGTERM and lets the server drain before logs flush.
async fn shutdown_signal() {
    // Unix deployments also need graceful shutdown when the host sends SIGTERM.
    #[cfg(unix)]
    let result: std::io::Result<()> = async {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        // Wait for either supported shutdown signal without starting a polling loop.
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    .await;
    // Other platforms use Tokio's portable Ctrl-C handler.
    #[cfg(not(unix))]
    let result = tokio::signal::ctrl_c().await;
    // A handler failure must be visible without printing an arbitrary OS error.
    if result.is_err() {
        tracing::error!(target: logging::TARGET, event = "shutdown_signal_failed");
    }
    tracing::info!(target: logging::TARGET, event = "shutdown_requested");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    #[tokio::test]
    async fn rejects_invalid_hashes_from_database_and_manual_configuration() {
        for stored in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("account.sqlite3");
            let pool = SqlitePoolOptions::new()
                .connect_with(
                    SqliteConnectOptions::new()
                        .filename(&path)
                        .create_if_missing(true),
                )
                .await
                .unwrap();
            account::migrate(&pool).await.unwrap();
            let mut values = std::collections::HashMap::from([
                ("DV_NOTION_EMAIL", "owner@example.test"),
                ("DV_NOTION_SESSION_DB", path.to_str().unwrap()),
            ]);
            if stored {
                sqlx::query("INSERT INTO dv_notion_account VALUES (1, 'owner@example.test', 'invalid-hash-sentinel')")
                    .execute(&pool).await.unwrap();
            } else {
                values.insert("DV_NOTION_PASSWORD_HASH", "invalid-hash-sentinel");
            }
            pool.close().await;
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                run(None, |key| values.get(key).copied(), dir.path()),
            )
            .await
            .unwrap();
            assert_eq!(
                result.unwrap_err().to_string(),
                "Configure a valid Argon2id password hash"
            );
        }
    }

    async fn request(
        app: &Router,
        method: &str,
        path: &str,
        json: Option<Value>,
        cookie: Option<&str>,
    ) -> Response {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(cookie) = cookie {
            req = req.header(header::COOKIE, cookie);
        }
        let body = if let Some(json) = json {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_string())
        } else {
            Body::empty()
        };
        app.clone().oneshot(req.body(body).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn email_login_session_logout_and_no_signup() {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let store = SqliteStore::new(db);
        store.migrate().await.unwrap();
        let app = app(
            User::new(
                "owner@example.test".to_owned(),
                password_auth::generate_hash("disposable test password"),
            ),
            store,
            true,
        );
        let me = "/api/auth/me";
        let login = "/api/auth/login";
        let logout = "/api/auth/logout";
        assert_eq!(
            request(&app, "GET", me, None, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            request(&app, "POST", "/api/auth/register", Some(json!({})), None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        let bad = request(
            &app,
            "POST",
            login,
            Some(json!({"email":"owner@example.test","password":"wrong"})),
            None,
        )
        .await;
        assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);
        assert!(!bad.headers().contains_key(header::SET_COOKIE));
        let good = request(
            &app,
            "POST",
            login,
            Some(json!({"email":"Owner@example.test","password":"disposable test password"})),
            None,
        )
        .await;
        assert_eq!(good.status(), StatusCode::NO_CONTENT);
        let cookie = good
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        for flag in ["; HttpOnly", "; SameSite=Strict", "; Secure"] {
            assert!(cookie.contains(flag), "missing {flag}");
        }
        let cookie = cookie.split(';').next().unwrap();
        let result = request(&app, "GET", me, None, Some(cookie)).await;
        assert_eq!(result.status(), StatusCode::OK);
        let body = to_bytes(result.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"email":"owner@example.test"})
        );
        assert_eq!(
            request(&app, "POST", logout, None, Some(cookie))
                .await
                .status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        assert_eq!(
            request(&app, "POST", logout, Some(json!({})), Some(cookie))
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(&app, "GET", me, None, Some(cookie)).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
}
