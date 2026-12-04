use axum::{
    extract::Path,
    http::{
        header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE},
        StatusCode,
    },
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/", get(index))
        .route("/compact", get(compact))
        .route("/projects/{project}", get(index))
        .route("/projects/{project}/", get(index))
        .route("/workspace-assets/{asset}", get(asset))
        .route(
            "/assets/workspace.css",
            get(|| async {
                (
                    [(CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("web/workspace.css"),
                )
            }),
        )
        .route(
            "/assets/workspace.js",
            get(|| async {
                (
                    [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("web/workspace.js"),
                )
            }),
        )
}

async fn index() -> Response {
    match tokio::fs::read_to_string(ui_root().join("index.html")).await {
        Ok(html) => page(html).into_response(),
        Err(error) => {
            eprintln!("workspace UI: {error}");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Workspace UI assets are unavailable",
            )
                .into_response()
        }
    }
}

async fn compact() -> impl IntoResponse {
    page(include_str!("web/index.html").to_owned())
}

fn page(html: String) -> impl IntoResponse {
    (
        [(
            CONTENT_SECURITY_POLICY,
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
        ),(CACHE_CONTROL,"no-cache")],
        Html(html),
    )
}

async fn asset(Path(asset): Path<String>) -> Response {
    if !asset
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || asset.starts_with('.')
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = match asset.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match tokio::fs::read(ui_root().join("workspace-assets").join(asset)).await {
        Ok(data) => (
            [
                (CONTENT_TYPE, mime),
                (CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            data,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn ui_root() -> std::path::PathBuf {
    std::env::var_os("DC_WEB_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/opt/dualcontext/workspace-ui"))
}
