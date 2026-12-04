mod data_admin;
mod mcp;
mod project;
mod project_graph;
mod research_admin;
mod run_admin;
mod web;
mod workspace;

use crate::domain::{Answer, AppError, Application, Document, Query};
use crate::infra::database::Database;
use axum::{
    extract::{Path, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub use mcp::stdio;

pub fn router(
    app: Arc<dyn Application>,
    default_project: String,
    database: Arc<Database>,
) -> Router {
    let public_projects = database.clone();
    Router::new()
        .merge(web::routes())
        .route("/health", get(|| async { Json(json!({"status": "ok"})) }))
        .route(
            "/api/projects",
            get(move || async move {
                let mut projects = public_projects.project_ids();
                projects.sort_by_key(|project| project != &default_project);
                Json(projects)
            }),
        )
        .route("/api/projects/{project}/documents", post(put_document))
        .route("/api/projects/{project}/augment", post(augment))
        .route(
            "/api/projects/{project}/invocations/{key}",
            delete(cancel_invocation),
        )
        .route("/api/projects/{project}/mcp", post(mcp_request))
        .route("/projects/{project}/mcp", post(mcp_request))
        .with_state(app.clone())
        .merge(project::routes(database.clone()))
        .merge(project_graph::routes(
            database.clone(),
            crate::domain::graph::workspace_plan,
        ))
        .merge(data_admin::routes(database.clone()))
        .merge(research_admin::routes(database.clone()))
        .merge(run_admin::routes(database.clone(), app.clone()))
        .merge(workspace::routes(database, app))
        .layer(middleware::from_fn(local_origin))
}

async fn local_origin(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|host| host.parse::<axum::http::uri::Authority>().ok());
    let header_origin = headers.get(header::ORIGIN);
    let origin = header_origin
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<axum::http::Uri>().ok());
    let local = host.as_ref().is_some_and(|host| {
        matches!(host.host(), "localhost" | "127.0.0.1" | "[::1]")
            || std::env::var("DC_HTTP_HOST")
                .is_ok_and(|allowed| host.host().eq_ignore_ascii_case(&allowed))
    });
    let same_origin = header_origin.is_none()
        || origin.and_then(|uri| uri.authority().cloned()).as_ref() == host.as_ref();
    if !local || !same_origin {
        return (StatusCode::FORBIDDEN, "Invalid request origin").into_response();
    }
    next.run(request).await
}

async fn put_document(
    State(app): State<Arc<dyn Application>>,
    Path(project): Path<String>,
    Json(document): Json<Document>,
) -> Result<StatusCode, HttpError> {
    app.put(&project, document).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn augment(
    State(app): State<Arc<dyn Application>>,
    Path(project): Path<String>,
    headers: HeaderMap,
    Json(query): Json<Query>,
) -> Result<Json<Answer>, HttpError> {
    if let Some(header) = headers.get("x-dualcontext-invocation") {
        let key = header
            .to_str()
            .map_err(|_| HttpError(AppError::BadRequest("Invalid invocation header".into())))?;
        let key = crate::domain::invocation_key(key).map_err(HttpError)?;
        return app
            .context_invocation(
                &project,
                crate::domain::workspace::RunRequest::api(query),
                None,
                Some(&key),
            )
            .await
            .map(|result| Json(result.answer))
            .map_err(HttpError);
    }
    app.augment(&project, query)
        .await
        .map(Json)
        .map_err(HttpError)
}

async fn mcp_request(
    State(app): State<Arc<dyn Application>>,
    Path(project): Path<String>,
    Json(message): Json<Value>,
) -> Response {
    match mcp::dispatch(&*app, &project, message).await {
        Some(response) => Json(response).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn cancel_invocation(
    State(app): State<Arc<dyn Application>>,
    Path((project, key)): Path<(String, String)>,
) -> Result<StatusCode, HttpError> {
    let key = crate::domain::invocation_key(&key).map_err(HttpError)?;
    app.cancel_invocation(&project, &key)
        .await
        .map_err(HttpError)?;
    Ok(StatusCode::NO_CONTENT)
}

struct HttpError(AppError);

impl From<AppError> for HttpError {
    fn from(error: AppError) -> Self {
        Self(error)
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let (status, message) = match &self.0 {
            AppError::BadRequest(message) => (StatusCode::BAD_REQUEST, message.as_str()),
            AppError::NotFound(message) => (StatusCode::NOT_FOUND, message.as_str()),
            AppError::Conflict(message) => (StatusCode::CONFLICT, message.as_str()),
            AppError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "service is unavailable"),
            AppError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal service error"),
        };
        (status, Json(json!({"error": message}))).into_response()
    }
}
