use super::HttpError;
use crate::{
    domain::{
        project_graph::{GraphDefinition, PublishedGraph},
        workspace::Store,
        AppError,
    },
    infra::database::{
        project_graph::{GraphPointer, GraphRevision},
        Database,
    },
};
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{get, put},
    Json, Router,
};
use ruvent_graph::Plan;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone)]
struct StateData {
    db: Arc<Database>,
    template: fn(&str) -> Plan,
}

pub(super) fn routes(database: Arc<Database>, template: fn(&str) -> Plan) -> Router {
    Router::new()
        .route("/api/projects/{project}/graph/prompts", get(prompts))
        .route("/api/projects/{project}/graph", get(pointer))
        .route(
            "/api/projects/{project}/graph/revisions",
            get(revisions).post(publish),
        )
        .route(
            "/api/projects/{project}/graph/revisions/{revision}",
            get(revision),
        )
        .route("/api/projects/{project}/graph/active", put(activate))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .with_state(StateData {
            db: database,
            template,
        })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Publish {
    expected_generation: i64,
    definition: GraphDefinition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Activate {
    expected_generation: i64,
    target: ActiveTarget,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum ActiveTarget {
    Default,
    Revision { revision: String },
}

#[derive(Deserialize)]
struct Page {
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct Publication {
    pointer: GraphPointer,
    graph: PublishedGraph,
}

async fn prompts(
    State(state): State<StateData>,
    Path(project): Path<String>,
) -> Result<Json<serde_json::Value>, HttpError> {
    use crate::domain::workspace::{evidence, ANSWER_PROMPT};
    let settings = state.db.settings(&project).await?;
    Ok(Json(serde_json::json!({
        "planPrompt": evidence::PLAN_PROMPT,
        "selectPrompt": evidence::SELECT_PROMPT,
        "answerPrompt": ANSWER_PROMPT,
        "evaluatePrompt":settings.config.plan.prompts.evaluate,
    })))
}

async fn pointer(
    State(state): State<StateData>,
    Path(project): Path<String>,
) -> Result<Json<GraphPointer>, HttpError> {
    Ok(Json(state.db.graph_pointer(&project).await?))
}

async fn revisions(
    State(state): State<StateData>,
    Path(project): Path<String>,
    Query(page): Query<Page>,
) -> Result<Json<Vec<GraphRevision>>, HttpError> {
    Ok(Json(
        state
            .db
            .graph_revisions(
                &project,
                page.limit.unwrap_or(50).clamp(1, 100),
                page.offset.unwrap_or(0).clamp(0, 100_000),
            )
            .await?,
    ))
}

async fn revision(
    State(state): State<StateData>,
    Path((project, revision)): Path<(String, String)>,
) -> Result<Json<PublishedGraph>, HttpError> {
    Ok(Json(state.db.graph_revision(&project, &revision).await?))
}

async fn publish(
    State(state): State<StateData>,
    Path(project): Path<String>,
    Json(body): Json<Publish>,
) -> Result<(StatusCode, Json<Publication>), HttpError> {
    let graph = PublishedGraph::compile(body.definition, (state.template)(&project))?;
    let required = graph.definition.researcher_ids();
    if !required.is_empty() {
        let settings = state.db.settings(&project).await?;
        if let Some(id) = required.iter().find(|id| {
            !settings
                .config
                .researchers
                .iter()
                .any(|researcher| researcher.id == **id)
        }) {
            return Err(
                AppError::BadRequest(format!("Unknown researcher in project graph: {id}")).into(),
            );
        }
    }
    let pointer = state
        .db
        .publish_graph(&project, &graph, body.expected_generation)
        .await?;
    Ok((StatusCode::CREATED, Json(Publication { pointer, graph })))
}

async fn activate(
    State(state): State<StateData>,
    Path(project): Path<String>,
    Json(body): Json<Activate>,
) -> Result<Json<GraphPointer>, HttpError> {
    let revision = match &body.target {
        ActiveTarget::Default => None,
        ActiveTarget::Revision { revision } => Some(revision.as_str()),
    };
    Ok(Json(
        state
            .db
            .activate_graph(&project, revision, body.expected_generation)
            .await?,
    ))
}
