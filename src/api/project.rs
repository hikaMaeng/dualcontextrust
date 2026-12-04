use super::HttpError;
use crate::{
    domain::AppError,
    infra::database::{Database, NewProject, ProjectEntry},
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/api/project-catalog", get(list).post(create))
        .route("/api/project-catalog/{project}", delete(remove))
        .route("/projects/{project}/health", get(health))
        .with_state(database)
}

async fn list(State(database): State<Arc<Database>>) -> Result<Json<Vec<ProjectEntry>>, HttpError> {
    Ok(Json(database.catalog().await?))
}

async fn create(
    State(database): State<Arc<Database>>,
    Json(project): Json<NewProject>,
) -> Result<StatusCode, HttpError> {
    database.create_project(project).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn remove(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let stage = database.delete_project(&project).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"id":project,"stage":stage})),
    ))
}

async fn health(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> Result<Json<Value>, HttpError> {
    let db = database
        .pool(&project)?
        .get()
        .await
        .map_err(|_| AppError::Unavailable("Project database is unavailable".into()))?;
    db.query_one("SELECT 1", &[])
        .await
        .map_err(|_| AppError::Unavailable("Project database is unavailable".into()))?;
    Ok(Json(
        json!({"status":"ok","service":"dualcontextrust","database":"ok"}),
    ))
}
