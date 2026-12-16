mod accounts;
mod store;

use self::accounts::{Accounts, Credentials};
use crate::infra::database::{Database, Failure};
use axum::{
    extract::{DefaultBodyLimit, RawPathParams, Request, State},
    http::{header, uri::Authority, HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use axum_login::{
    tower_sessions::{
        cookie::{time::Duration as CookieDuration, SameSite},
        session_store::ExpiredDeletion,
        Expiry, SessionManagerLayer,
    },
    AuthManagerLayerBuilder,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;
use tower::{service_fn, ServiceExt};

const SECURE_SESSION_COOKIE: &str = "__Host-dc_session";

type AuthSession = axum_login::AuthSession<Accounts>;
type AuthResult = Result<Response, Response>;

#[derive(Clone)]
pub(super) struct SessionAccount(pub String);

pub(super) use accounts::email;

#[derive(Clone)]
struct AuthPolicy {
    external_host: Option<Authority>,
    api_key_hash: Option<[u8; 32]>,
    password_slots: Arc<Semaphore>,
    attempt_window: Arc<Mutex<(Instant, u32)>>,
}

#[derive(Clone, Copy)]
struct Origin {
    secure: bool,
    verified: bool,
}

impl AuthPolicy {
    fn load() -> Result<Self, Failure> {
        let external_host = std::env::var("DC_HTTP_HOST")
            .ok()
            .filter(|value| !value.is_empty())
            .map(|value| value.parse::<Authority>())
            .transpose()?;
        if external_host
            .as_ref()
            .is_some_and(|host| host.as_str().contains('@') || loopback(host))
        {
            return Err(
                "DC_HTTP_HOST must be the public HTTPS hostname, with an optional port".into(),
            );
        }
        let key = std::env::var("DC_HTTP_API_KEY").unwrap_or_default();
        if !key.is_empty() && (key.len() < 32 || !key.bytes().all(|byte| byte.is_ascii_graphic())) {
            return Err("DC_HTTP_API_KEY must contain at least 32 printable ASCII characters without spaces".into());
        }
        Ok(Self {
            external_host,
            api_key_hash: (!key.is_empty()).then(|| Sha256::digest(key.as_bytes()).into()),
            password_slots: Arc::new(Semaphore::new(2)),
            attempt_window: Arc::new(Mutex::new((Instant::now(), 0))),
        })
    }

    fn origin(&self, headers: &HeaderMap) -> Option<Origin> {
        let mut hosts = headers.get_all(header::HOST).iter();
        let host = hosts.next()?.to_str().ok()?.parse::<Authority>().ok()?;
        if hosts.next().is_some() || host.as_str().contains('@') {
            return None;
        }
        let secure = !loopback(&host);
        if secure
            && !self
                .external_host
                .as_ref()
                .is_some_and(|allowed| host.as_str().eq_ignore_ascii_case(allowed.as_str()))
        {
            return None;
        }
        let mut origins = headers.get_all(header::ORIGIN).iter();
        let origin = origins.next();
        if let Some(origin) = origin {
            let scheme = if secure { "https" } else { "http" };
            let expected = format!("{scheme}://{host}");
            if origins.next().is_some()
                || !origin.as_bytes().eq_ignore_ascii_case(expected.as_bytes())
            {
                return None;
            }
        }
        Some(Origin {
            secure,
            verified: origin.is_some(),
        })
    }

    fn bearer_matches(&self, headers: &HeaderMap) -> bool {
        let Some(expected) = &self.api_key_hash else {
            return false;
        };
        let mut values = headers.get_all(header::AUTHORIZATION).iter();
        let Some((scheme, token)) = values
            .next()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
        else {
            return false;
        };
        if values.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") {
            return false;
        }
        let presented: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        bool::from(expected.ct_eq(&presented))
    }

    fn password_permit(&self) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
        let limited = || {
            (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "60")],
                Json(json!({"error": "Too many authentication attempts"})),
            )
                .into_response()
        };
        let permit = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| limited())?;
        let mut window = self.attempt_window.lock().unwrap();
        if window.0.elapsed() >= Duration::from_secs(60) {
            *window = (Instant::now(), 0);
        }
        if window.1 >= 30 {
            return Err(limited());
        }
        window.1 += 1;
        Ok(permit)
    }
}

fn loopback(host: &Authority) -> bool {
    ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|name| host.host().eq_ignore_ascii_case(name))
}

pub(super) async fn protect(
    database: &Database,
    machine: Router,
    protected: Router,
    public: Router,
    integration: Router,
) -> Result<Router, Failure> {
    let policy = AuthPolicy::load()?;
    let accounts = Accounts {
        pool: database.control_pool().clone(),
        dummy_hash: accounts::make_hash("DualContext absent account".into()).await?,
    };
    let store = store::PostgresSessions(accounts.pool.clone());
    store.delete_expired().await?;
    tokio::spawn({
        let store = store.clone();
        async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                if let Err(error) = store.delete_expired().await {
                    eprintln!("Session cleanup: {error}");
                }
            }
        }
    });

    let routes = machine
        .route_layer(middleware::from_fn_with_state(
            policy.clone(),
            machine_access,
        ))
        .merge(protected.route_layer(middleware::from_fn(session_access)))
        .merge(public)
        .merge(integration)
        .route("/compact", get(compact))
        .merge(
            Router::new()
                .route("/api/auth/session", get(session))
                .route("/api/auth/login", post(login))
                .route("/api/auth/logout", post(logout))
                .route("/api/auth/password", post(change_password))
                .layer(DefaultBodyLimit::max(4096))
                .route_layer(middleware::from_fn(check_origin))
                .with_state(policy.clone()),
        );

    let secure_routes = policy.external_host.is_some().then(|| {
        routes.clone().layer(
            AuthManagerLayerBuilder::new(
                accounts.clone(),
                SessionManagerLayer::new(store.clone())
                    .with_name(SECURE_SESSION_COOKIE)
                    .with_same_site(SameSite::Strict)
                    .with_expiry(Expiry::OnInactivity(CookieDuration::days(30))),
            )
            .build(),
        )
    });
    let local_routes = routes.layer(
        AuthManagerLayerBuilder::new(
            accounts,
            SessionManagerLayer::new(store)
                .with_name("dc_session")
                .with_same_site(SameSite::Strict)
                .with_expiry(Expiry::OnInactivity(CookieDuration::days(30)))
                .with_secure(false),
        )
        .build(),
    );

    Ok(
        Router::new().fallback_service(service_fn(move |mut request: Request| {
            let origin = policy.origin(request.headers());
            let routes = match origin {
                Some(origin) if origin.secure => secure_routes.clone(),
                Some(_) => Some(local_routes.clone()),
                None => None,
            };
            async move {
                let (Some(routes), Some(origin)) = (routes, origin) else {
                    return Ok::<_, Infallible>(forbidden());
                };
                let path = request.uri().path();
                let private = path == "/compact"
                    || path
                        .split('/')
                        .any(|segment| segment == "api" || segment == "mcp");
                request.extensions_mut().insert(origin);
                let mut response = routes.oneshot(request).await?;
                if origin.secure {
                    secure_cookie_removal(response.headers_mut());
                }
                if private {
                    response
                        .headers_mut()
                        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
                }
                Ok(response)
            }
        })),
    )
}

fn is_read(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
}

fn secure_cookie_removal(headers: &mut HeaderMap) {
    // tower-sessions removes the request cookie with its path, but without its Secure flag.
    // Browsers require Secure even when deleting a cookie with the __Host- prefix.
    if let Some(cookie) = headers.get_mut(header::SET_COOKIE) {
        if cookie.as_bytes().starts_with(b"__Host-dc_session=;") {
            *cookie = header::HeaderValue::from_static(
                "__Host-dc_session=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict",
            );
        }
    }
}

async fn check_origin(
    Extension(origin): Extension<Origin>,
    request: Request,
    next: Next,
) -> Response {
    if !is_read(request.method()) && !origin.verified {
        return forbidden();
    }
    next.run(request).await
}

async fn session_access(
    auth: AuthSession,
    origin: Extension<Origin>,
    params: RawPathParams,
    mut request: Request,
    next: Next,
) -> Response {
    if request
        .headers()
        .get_all(header::AUTHORIZATION)
        .iter()
        .any(|v| {
            v.to_str().is_ok_and(|s| {
                s.split_ascii_whitespace()
                    .nth(1)
                    .is_some_and(|v| v.starts_with("dci_"))
            })
        })
    {
        return unauthorized();
    }
    let Some(user) = auth.user().await else {
        return unauthorized();
    };
    if let Some((_, project)) = params.iter().find(|(name, _)| *name == "project") {
        let db = match auth.backend().pool.get().await {
            Ok(db) => db,
            Err(error) => return internal(error),
        };
        match db
            .query_opt(
                "SELECT FROM dc_project_access JOIN dc_project_registry ON project=id
             WHERE project=$1 AND email=$2 AND state <> 'deleted'
             AND ($3 OR NOT EXISTS (SELECT FROM dc_template_jobs j WHERE j.project=$1 AND j.stage<>'ready'))",
                &[&project, &user.email, &request.uri().path().starts_with("/api/project-catalog/")],
            )
            .await
        {
            Ok(Some(_)) => {}
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({"error":"Unknown project"})),
                )
                    .into_response()
            }
            Err(error) => return internal(error),
        }
    }
    request.extensions_mut().insert(SessionAccount(user.email));
    check_origin(origin, request, next).await
}

async fn machine_access(
    State(policy): State<AuthPolicy>,
    auth: AuthSession,
    origin: Extension<Origin>,
    params: RawPathParams,
    request: Request,
    next: Next,
) -> Response {
    if policy.bearer_matches(request.headers()) {
        if let Some((_, project)) = params.iter().find(|(name, _)| *name == "project") {
            let db = match auth.backend().pool.get().await {
                Ok(db) => db,
                Err(error) => return internal(error),
            };
            match db.query_opt("SELECT FROM dc_project_registry WHERE id=$1 AND state='ready' AND NOT integration_only
                AND NOT EXISTS (SELECT FROM dc_template_jobs j WHERE j.project=$1 AND j.stage<>'ready')", &[&project]).await {
                Ok(Some(_)) => {},
                Ok(None) => return StatusCode::NOT_FOUND.into_response(),
                Err(error) => return internal(error),
            }
        }
        return next.run(request).await;
    }
    session_access(auth, origin, params, request, next).await
}

async fn compact(auth: AuthSession) -> Response {
    if auth.user().await.is_some() {
        super::web::compact().await.into_response()
    } else {
        super::web::index().await
    }
}

async fn session(auth: AuthSession) -> Response {
    auth.user().await.map_or_else(unauthorized, |user| {
        Json(json!({"email": user.email})).into_response()
    })
}

async fn login(
    State(policy): State<AuthPolicy>,
    auth: AuthSession,
    Json(mut input): Json<Credentials>,
) -> AuthResult {
    if auth.user().await.is_some() {
        return Err(StatusCode::CONFLICT.into_response());
    }
    let Some(email) = accounts::email(&input.email) else {
        return Err(unauthorized());
    };
    if !accounts::valid_password_input(&input.password) {
        return Err(unauthorized());
    }
    input.email = email;
    let permit = policy.password_permit()?;
    let user = tokio::spawn({
        let auth = auth.clone();
        async move {
            let _permit = permit;
            auth.authenticate(input).await
        }
    })
    .await
    .map_err(internal)?
    .map_err(internal)?
    .ok_or_else(unauthorized)?;
    auth.login(&user).await.map_err(internal)?;
    Ok(Json(json!({"email": user.email})).into_response())
}

async fn logout(auth: AuthSession) -> AuthResult {
    auth.logout().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PasswordChange {
    current_password: String,
    new_password: String,
}

async fn change_password(
    State(policy): State<AuthPolicy>,
    auth: AuthSession,
    Json(input): Json<PasswordChange>,
) -> AuthResult {
    let user = auth.user().await.ok_or_else(unauthorized)?;
    if !accounts::valid_password_input(&input.current_password)
        || !accounts::valid_new_password(&input.new_password)
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": accounts::PASSWORD_REQUIREMENTS})),
        )
            .into_response());
    }
    let permit = policy.password_permit()?;
    let accounts = auth.backend().clone();
    let changed = tokio::spawn(async move {
        let _permit = permit;
        accounts::update_password(&accounts, user, input.current_password, input.new_password).await
    })
    .await
    .map_err(internal)?
    .map_err(internal)?;
    if !changed {
        return Err(unauthorized());
    }
    auth.logout().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "Authentication required or credentials invalid"})),
    )
        .into_response()
}

fn forbidden() -> Response {
    (
        StatusCode::FORBIDDEN,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"error": "Invalid request origin"})),
    )
        .into_response()
}

fn internal(error: impl std::fmt::Display) -> Response {
    eprintln!("Authentication: {error}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

pub async fn account_command(operation: &str, email: &str) -> Result<(), Failure> {
    let database = Database::connect()?;
    accounts::account_command(database.control_pool(), operation, email).await
}

pub async fn assign_project(address: &str, project: &str) -> Result<(), Failure> {
    let email = email(address).ok_or("Invalid email address")?;
    let database = Database::connect()?;
    let mut db = database.control_pool().get().await?;
    let tx = db.transaction().await?;
    tx.query_opt(
        "SELECT FROM dc_project_registry WHERE id=$1 AND state <> 'deleted' FOR UPDATE",
        &[&project],
    )
    .await?
    .ok_or("Unknown project")?;
    let assigned = tx.execute(
        "INSERT INTO dc_project_owners(project,email)
         SELECT $1,email FROM dc_auth_users WHERE email=$2
         ON CONFLICT(project) DO UPDATE SET email=EXCLUDED.email WHERE dc_project_owners.email IS NULL",
        &[&project,&email]).await?;
    if assigned == 0 {
        return Err("Unknown account or project already has an owner".into());
    }
    tx.execute(
        "DELETE FROM dc_project_members WHERE project=$1 AND email=$2",
        &[&project, &email],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
