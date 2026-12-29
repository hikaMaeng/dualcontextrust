mod composition;
mod format;
mod history;
mod plans;
mod records;

use crate::{
    domain::{AppError, Application},
    infra::database::Database,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
struct State {
    db: Arc<Database>,
    app: Arc<dyn Application>,
    shared: Arc<records::Shared>,
}

struct AdminError(StatusCode, String);

impl AdminError {
    fn bad(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, message.into())
    }

    fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "not found".into())
    }
}

impl From<AppError> for AdminError {
    fn from(error: AppError) -> Self {
        let status = match error {
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self(status, error.to_string())
    }
}

impl IntoResponse for AdminError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

fn database_error(error: impl std::fmt::Display) -> AdminError {
    eprintln!("run administration: {error}");
    AdminError(
        StatusCode::SERVICE_UNAVAILABLE,
        "Database unavailable".into(),
    )
}

pub(super) fn routes(db: Arc<Database>, app: Arc<dyn Application>) -> Router {
    Router::new()
        .route("/projects/{project}/api/admin/status", get(records::status))
        .route(
            "/projects/{project}/api/admin/plan/config",
            get(plans::get_plan).put(plans::put_plan),
        )
        .route(
            "/projects/{project}/api/admin/plan/defaults",
            get(plans::get_defaults),
        )
        .route(
            "/projects/{project}/api/admin/writers",
            get(plans::get_writers).post(plans::create_writer),
        )
        .route(
            "/projects/{project}/api/admin/writers/{id}",
            axum::routing::put(plans::update_writer).delete(plans::delete_writer),
        )
        .route(
            "/projects/{project}/api/admin/writers/{id}/activate",
            post(plans::activate_writer),
        )
        .route(
            "/projects/{project}/api/admin/augment",
            post(records::augment),
        )
        .route("/projects/{project}/api/admin/runs", get(records::list))
        .route(
            "/projects/{project}/api/admin/runs/filters",
            get(records::filters),
        )
        .route(
            "/projects/{project}/api/admin/runs/composition",
            get(composition::report),
        )
        .route(
            "/projects/{project}/api/admin/runs/{id}",
            get(records::detail).delete(records::delete),
        )
        .route(
            "/projects/{project}/api/admin/runs/{id}/nodes/{key}",
            get(records::node),
        )
        .route(
            "/projects/{project}/api/admin/runs/{id}/events",
            get(records::events),
        )
        .route(
            "/projects/{project}/api/admin/runs/{id}/cancel",
            post(records::cancel),
        )
        .with_state(State {
            db,
            app,
            shared: Arc::default(),
        })
}
