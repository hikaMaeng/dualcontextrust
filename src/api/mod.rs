mod auth;
mod bundles;
mod changes;
mod data_admin;
mod integrations;
mod mcp;
mod project;
mod project_graph;
mod research_admin;
mod run_admin;
mod web;
mod workspace;

use crate::domain::{Answer, AppError, Application, Document, Query};
use crate::infra::database::{Database, Failure};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Extension, Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub use {
    auth::{account_command, assign_project},
    mcp::stdio,
};

pub async fn router(
    app: Arc<dyn Application>,
    default_project: String,
    database: Arc<Database>,
) -> Result<Router, Failure> {
    let public_projects = database.clone();
    let machine = Router::new()
        .route(
            "/api/projects",
            get(
                move |account: Option<Extension<auth::SessionAccount>>| async move {
                    let mut projects = if let Some(Extension(account)) = account {
                        let mut ids = public_projects
                            .catalog(&account.0)
                            .await?
                            .into_iter()
                            .filter(|entry| entry.state == "ready")
                            .map(|entry| entry.id)
                            .collect::<Vec<_>>();
                        ids.sort();
                        ids
                    } else {
                        integrations::legacy_projects(&public_projects).await?
                    };
                    projects.sort_by_key(|project| project != &default_project);
                    Ok::<_, HttpError>(Json(projects))
                },
            ),
        )
        .route("/api/projects/{project}/documents", post(put_document))
        .route("/api/projects/{project}/augment", post(augment))
        .route(
            "/api/projects/{project}/invocations/{key}",
            delete(cancel_invocation),
        )
        .route("/api/projects/{project}/mcp", post(mcp_request))
        .route("/projects/{project}/mcp", post(mcp_request))
        .with_state(app.clone());
    let integration = integrations::routes(database.clone(), app.clone());
    let protected = Router::new()
        .merge(changes::routes(database.clone()))
        .merge(integrations::tokens::routes(database.clone()))
        .merge(project::routes(database.clone()))
        .merge(project_graph::routes(
            database.clone(),
            crate::domain::graph::workspace_plan,
        ))
        .merge(data_admin::routes(database.clone()))
        .merge(research_admin::routes(database.clone()))
        .merge(run_admin::routes(database.clone(), app.clone()))
        .merge(workspace::routes(database.clone(), app));
    let public = web::routes().route("/health", get(|| async { Json(json!({"status": "ok"})) }));
    auth::protect(&database, machine, protected, public, integration).await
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
