use super::{
    auth::{email, SessionAccount},
    HttpError,
};
use crate::{
    domain::AppError,
    infra::database::{Database, MemberChange, NewProject, ProjectEntry},
};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{delete, get},
    Extension, Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route("/api/project-catalog", get(list).post(create))
        .route(
            "/api/project-catalog/import",
            axum::routing::post(import).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/api/project-catalog/{project}/template",
            get(download).post(retry),
        )
        .route(
            "/api/project-catalog/{project}/template/refresh",
            axum::routing::post(refresh).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/api/project-catalog/{project}", delete(remove))
        .route(
            "/api/project-catalog/{project}/members",
            get(members).post(add_member).delete(remove_member),
        )
        .route("/projects/{project}/health", get(health))
        .with_state(database)
}

async fn list(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
) -> Result<Json<Vec<ProjectEntry>>, HttpError> {
    Ok(Json(database.catalog(&account.0).await?))
}

async fn create(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Json(project): Json<NewProject>,
) -> Result<StatusCode, HttpError> {
    database.create_project(project, &account.0, None).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn import(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Query(project): Query<NewProject>,
    bytes: Bytes,
) -> Result<StatusCode, HttpError> {
    database
        .create_project(project, &account.0, Some(&bytes))
        .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn download(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
) -> Result<impl axum::response::IntoResponse, HttpError> {
    let data = database.template_archive(&project, &account.0).await?;
    Ok((
        [
            ("content-type", "application/zip"),
            ("cache-control", "no-store"),
            (
                "content-disposition",
                "attachment; filename=dualcontext-knowledge.zip",
            ),
        ],
        data,
    ))
}

async fn retry(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
) -> Result<StatusCode, HttpError> {
    database.retry_template(&project, &account.0).await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(serde::Deserialize)]
struct Refresh {
    source: String,
}

async fn refresh(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
    Query(request): Query<Refresh>,
    bytes: Bytes,
) -> Result<StatusCode, HttpError> {
    database
        .refresh_template(&project, &account.0, &request.source, &bytes)
        .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn remove(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let stage = database.delete_project(&project, &account.0).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"id":project,"stage":stage})),
    ))
}

#[derive(serde::Deserialize)]
struct Member {
    email: String,
}

impl Member {
    fn address(&self) -> Result<String, AppError> {
        email(&self.email).ok_or_else(|| AppError::BadRequest("Invalid email address".into()))
    }
}

async fn members(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
) -> Result<Json<Vec<String>>, HttpError> {
    Ok(Json(
        database
            .project_members(&project, &account.0, MemberChange::List)
            .await?,
    ))
}

async fn add_member(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
    Json(member): Json<Member>,
) -> Result<Json<Vec<String>>, HttpError> {
    Ok(Json(
        database
            .project_members(&project, &account.0, MemberChange::Add(&member.address()?))
            .await?,
    ))
}

async fn remove_member(
    State(database): State<Arc<Database>>,
    Extension(account): Extension<SessionAccount>,
    Path(project): Path<String>,
    Json(member): Json<Member>,
) -> Result<Json<Vec<String>>, HttpError> {
    Ok(Json(
        database
            .project_members(
                &project,
                &account.0,
                MemberChange::Remove(&member.address()?),
            )
            .await?,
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
