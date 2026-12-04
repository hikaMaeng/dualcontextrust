use super::HttpError;
use crate::{
    domain::{
        workspace::{self, RunRequest, RunSource, Save, Settings, Store},
        AppError, Application,
    },
    infra::database::{Database, Runs},
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
struct Workspace {
    database: Arc<Database>,
    app: Arc<dyn Application>,
}

pub(super) fn routes(database: Arc<Database>, app: Arc<dyn Application>) -> Router {
    Router::new()
        .route("/api/projects/{project}/settings", get(settings).put(save))
        .route("/api/projects/{project}/models", get(models))
        .route("/api/projects/{project}/datasets", get(datasets))
        .route("/api/projects/{project}/runs", get(history).post(start))
        .route("/api/projects/{project}/runs/{id}", get(detail))
        .route("/api/projects/{project}/runs/{id}/cancel", post(cancel))
        .with_state(Workspace { database, app })
}

async fn settings(
    State(state): State<Workspace>,
    Path(project): Path<String>,
) -> Result<Json<Settings>, HttpError> {
    Ok(Json(state.database.settings(&project).await?))
}

async fn save(
    State(state): State<Workspace>,
    Path(project): Path<String>,
    Json(changes): Json<Save>,
) -> Result<Json<Settings>, HttpError> {
    Ok(Json(
        state.database.save_workspace(&project, changes).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ModelRole {
    Embedding,
    Chat,
}

#[derive(Deserialize)]
struct ModelsQuery {
    kind: ModelRole,
}

async fn models(
    State(state): State<Workspace>,
    Path(project): Path<String>,
    Query(query): Query<ModelsQuery>,
) -> Result<Json<Vec<String>>, HttpError> {
    let ai = state.database.settings(&project).await?.config.ai;
    let models = workspace::models(&*state.database, &project, &ai).await?;
    Ok(Json(
        models
            .list(matches!(query.kind, ModelRole::Embedding))
            .await
            .map_err(|error| AppError::BadRequest(error.to_string()))?,
    ))
}

async fn datasets(
    State(state): State<Workspace>,
    Path(project): Path<String>,
) -> Result<Json<Vec<Value>>, HttpError> {
    Ok(Json(state.database.datasets(&project).await?))
}

async fn start(
    State(state): State<Workspace>,
    Path(project): Path<String>,
    Json(mut request): Json<RunRequest>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    request.source = RunSource::Web;
    let id = state.app.start_context(&project, request).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"runId":id,"status":"running"})),
    ))
}

async fn history(
    State(state): State<Workspace>,
    Path(project): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<Value>>, HttpError> {
    Ok(Json(
        Runs(&state.database)
            .history(
                &project,
                query.q.trim(),
                query.limit.unwrap_or(100).clamp(1, 100),
                query.offset.clamp(0, 100_000),
            )
            .await?,
    ))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct HistoryQuery {
    q: String,
    offset: i64,
    limit: Option<i64>,
}

async fn detail(
    State(state): State<Workspace>,
    Path((project, id)): Path<(String, String)>,
) -> Result<Json<Value>, HttpError> {
    Ok(Json(Runs(&state.database).detail(&project, &id).await?))
}

async fn cancel(
    State(state): State<Workspace>,
    Path((project, id)): Path<(String, String)>,
) -> Result<Json<Value>, HttpError> {
    let runs = Runs(&state.database);
    if !runs.cancel(&project, &id).await? {
        runs.detail(&project, &id).await?;
        return Err(AppError::Conflict("This run is already finished".into()).into());
    }
    Ok(Json(json!({"status":"cancelled"})))
}
