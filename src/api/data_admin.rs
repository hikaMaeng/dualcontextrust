mod datasets;
mod hf;
mod sources;

use crate::{
    domain::{
        workspace::{self, Ai, Endpoint, Save, Store},
        AppError,
    },
    infra::database::Database,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type DataResult<T> = Result<T, DataError>;

pub(super) fn routes(database: Arc<Database>) -> Router {
    datasets::start_worker(database.clone());
    let admin = Router::new()
        .route("/ai-server", get(read_ai).put(save_ai))
        .route("/ai-server/models", get(list_models))
        .merge(hf::routes())
        .merge(datasets::routes())
        .merge(sources::routes());
    Router::new()
        .nest("/projects/{project}/api/admin", admin)
        .with_state(database)
}

struct DataError(StatusCode, Value);

impl DataError {
    fn message(status: StatusCode, error: impl Into<String>) -> Self {
        Self(status, json!({"error": error.into()}))
    }

    fn bad(error: impl Into<String>) -> Self {
        Self::message(StatusCode::BAD_REQUEST, error)
    }

    fn missing(error: impl Into<String>) -> Self {
        Self::message(StatusCode::NOT_FOUND, error)
    }

    fn conflict(error: impl Into<String>) -> Self {
        Self::message(StatusCode::CONFLICT, error)
    }

    fn unavailable(error: impl Into<String>) -> Self {
        Self::message(StatusCode::BAD_GATEWAY, error)
    }

    fn db(error: impl std::fmt::Display) -> Self {
        eprintln!("dataset/settings database: {error}");
        Self::message(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database operation failed",
        )
    }
}

impl From<AppError> for DataError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::BadRequest(text) => Self::bad(text),
            AppError::NotFound(text) => Self::missing(text),
            AppError::Conflict(text) => Self::conflict(text),
            AppError::Unavailable(text) => Self::unavailable(text),
            AppError::Internal(text) => Self::db(text),
        }
    }
}

impl From<tokio_postgres::Error> for DataError {
    fn from(error: tokio_postgres::Error) -> Self {
        if error.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) {
            return Self::conflict("Dataset name already exists");
        }
        Self::db(error)
    }
}

impl IntoResponse for DataError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

async fn connection(database: &Database, project: &str) -> DataResult<deadpool_postgres::Client> {
    database.pool(project)?.get().await.map_err(DataError::db)
}

fn ai_view(ai: &Ai) -> Value {
    json!({
        "embedding": {
            "baseUrl": ai.embedding.base_url, "model": ai.embedding.model, "hasApiKey": ai.embedding.has_api_key,
        },
        "chat": ai.chat,
    })
}

async fn read_ai(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> DataResult<Json<Value>> {
    Ok(Json(ai_view(&database.settings(&project).await?.config.ai)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EndpointInput {
    base_url: String,
    model: String,
    api_key: Option<String>,
    #[serde(default)]
    clear_api_key: bool,
    context_tokens: Option<usize>,
}

#[derive(Deserialize)]
struct AiInput {
    embedding: EndpointInput,
    chat: EndpointInput,
}

impl EndpointInput {
    fn validate(&self) -> DataResult<()> {
        let url = reqwest::Url::parse(self.base_url.trim())
            .map_err(|_| DataError::bad("Invalid model server URL"))?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(DataError::bad(
                "Model server URL must be HTTP(S) and cannot contain credentials",
            ));
        }
        if self
            .api_key
            .as_ref()
            .is_some_and(|key| key.len() > 4096 || key.contains(['\r', '\n']))
        {
            return Err(DataError::bad("Invalid model API key"));
        }
        Ok(())
    }

    fn key(&self) -> Option<String> {
        if self.clear_api_key {
            Some(String::new())
        } else {
            self.api_key.as_ref().filter(|key| !key.is_empty()).cloned()
        }
    }

    fn endpoint(self, context_tokens: usize) -> Endpoint {
        Endpoint {
            base_url: self.base_url.trim().into(),
            model: self.model.trim().into(),
            context_tokens,
            has_api_key: false,
            reasoning_effort: None,
        }
    }
}

async fn save_ai(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(input): Json<AiInput>,
) -> DataResult<Json<Value>> {
    let mut settings = database.settings(&project).await?;
    input.embedding.validate()?;
    input.chat.validate()?;
    let tokens = input
        .chat
        .context_tokens
        .unwrap_or(settings.config.ai.chat.context_tokens);
    if tokens != 0 && !(4000..=4_000_000).contains(&tokens) {
        return Err(DataError::bad(
            "Context window must be 0 or between 4000 and 4000000 tokens",
        ));
    }
    let embedding_key = input.embedding.key();
    let chat_key = input.chat.key();
    settings.config.ai = Ai {
        embedding: input.embedding.endpoint(0),
        chat: input.chat.endpoint(tokens),
    };
    let saved = database
        .save_workspace(
            &project,
            Save {
                config: settings.config,
                revision: settings.revision,
                embedding_key,
                chat_key,
            },
        )
        .await?;
    Ok(Json(ai_view(&saved.config.ai)))
}

#[derive(Deserialize)]
struct ModelQuery {
    kind: Option<String>,
}

async fn list_models(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<ModelQuery>,
) -> DataResult<Json<Value>> {
    let settings = database.settings(&project).await?;
    let model = workspace::models(&*database, &project, &settings.config.ai).await?;
    Ok(Json(
        json!({"models": model.list(query.kind.as_deref() != Some("chat")).await?}),
    ))
}
