mod authoring;
mod crawler;
mod prompts;
mod validation;

use super::HttpError;
use crate::{
    domain::{
        workspace::{Config, Store},
        AppError,
    },
    infra::database::Database,
};
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route(
            "/projects/{project}/api/admin/researchers",
            get(list).post(create),
        )
        .route(
            "/projects/{project}/api/admin/researchers/{id}",
            delete(remove).put(update),
        )
        .route(
            "/projects/{project}/api/admin/procedures",
            get(list).post(create),
        )
        .route(
            "/projects/{project}/api/admin/procedures/{id}",
            delete(remove).put(update),
        )
        .route(
            "/projects/{project}/api/admin/routers",
            get(list).post(create),
        )
        .route(
            "/projects/{project}/api/admin/routers/{id}",
            delete(remove).put(update),
        )
        .route(
            "/projects/{project}/api/admin/researcher-groups",
            get(list).post(create),
        )
        .route(
            "/projects/{project}/api/admin/researcher-groups/{id}",
            delete(remove).put(update),
        )
        .route(
            "/projects/{project}/api/admin/router",
            get(read_router).put(save_router),
        )
        .route(
            "/projects/{project}/api/admin/router/defaults",
            get(default_settings),
        )
        .route(
            "/projects/{project}/api/admin/router/preview",
            post(preview),
        )
        .merge(authoring::routes())
        .merge(crawler::routes())
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .with_state(database)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Entity {
    Researcher,
    Procedure,
    Group,
    Router,
}

impl Entity {
    fn extract(path: &str) -> Result<Self, AppError> {
        let segment = path
            .split_once("/api/admin/")
            .and_then(|(_, rest)| rest.split('/').next());
        match segment {
            Some("researchers") => Ok(Self::Researcher),
            Some("procedures") => Ok(Self::Procedure),
            Some("researcher-groups") => Ok(Self::Group),
            Some("routers") => Ok(Self::Router),
            _ => Err(missing("Resource not found")),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Researcher => "researchers",
            Self::Procedure => "procedures",
            Self::Group => "groups",
            Self::Router => "routers",
        }
    }
}

async fn list(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    OriginalUri(uri): OriginalUri,
) -> Result<Json<Vec<Value>>, HttpError> {
    let entity = Entity::extract(uri.path())?;
    let config = read_config(&database, &project).await?;
    let mut rows = items(&config[entity.key()]).to_vec();
    let datasets = if entity == Entity::Researcher {
        database.datasets(&project).await?
    } else {
        Vec::new()
    };
    rows.sort_by_key(|row| row["id"].as_i64().unwrap_or_default());
    for row in &mut rows {
        display_row(entity, row, &config, &datasets);
    }
    Ok(Json(rows))
}

async fn create(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    OriginalUri(uri): OriginalUri,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let entity = Entity::extract(uri.path())?;
    let result = mutate(&database, &project, entity, None, Some(body)).await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn update(
    State(database): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    OriginalUri(uri): OriginalUri,
    Json(body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    let entity = Entity::extract(uri.path())?;
    Ok(Json(
        mutate(&database, &project, entity, Some(id), Some(body)).await?,
    ))
}

async fn remove(
    State(database): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    OriginalUri(uri): OriginalUri,
) -> Result<StatusCode, HttpError> {
    let entity = Entity::extract(uri.path())?;
    mutate(&database, &project, entity, Some(id), None).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn mutate(
    database: &Database,
    project: &str,
    entity: Entity,
    id: Option<i32>,
    body: Option<Value>,
) -> Result<Value, AppError> {
    let datasets = if entity == Entity::Researcher && body.is_some() {
        database.datasets(project).await?
    } else {
        Vec::new()
    };
    let mut conn = database.pool(project)?.get().await.map_err(db_error)?;
    let tx = conn.transaction().await.map_err(db_error)?;
    let mut config: Value = tx
        .query_one("SELECT config FROM dc_workspace WHERE id=1 FOR UPDATE", &[])
        .await
        .map_err(db_error)?
        .get(0);
    ensure_defaults(&mut config);
    let key = entity.key();
    let existing = id.and_then(|id| {
        items(&config[key])
            .iter()
            .find(|row| row["id"] == id)
            .cloned()
    });
    let mut answer = if let Some(body) = body {
        if id.is_some() && existing.is_none() {
            return Err(missing("not found"));
        }
        let mut row = validation::entity(entity, body, existing.as_ref(), &config, &datasets)?;
        let rows = config[key]
            .as_array_mut()
            .ok_or_else(|| failed("Invalid workspace collection"))?;
        if let Some(id) = id {
            row["id"] = json!(id);
            let target = rows
                .iter_mut()
                .find(|current| current["id"] == id)
                .ok_or_else(|| missing("not found"))?;
            *target = row.clone();
        } else {
            let max_id = rows
                .iter()
                .filter_map(|current| integer(&current["id"]))
                .max()
                .unwrap_or(0);
            let generated = tx
                .query_one(
                    "INSERT INTO dc_research_admin_ids (collection,last_id) VALUES ($1,$2+1)
                 ON CONFLICT(collection) DO UPDATE
                 SET last_id=greatest(dc_research_admin_ids.last_id,$2)+1 RETURNING last_id",
                    &[&key, &max_id],
                )
                .await
                .map_err(db_error)?
                .get::<_, i32>(0);
            row["id"] = json!(generated);
            rows.push(row.clone());
        }
        row
    } else {
        let id = id.ok_or_else(|| bad("Missing resource ID"))?;
        match entity {
            Entity::Group if id == 1 => {
                return Err(conflict("the default group cannot be deleted"))
            }
            Entity::Group
                if items(&config["researchers"])
                    .iter()
                    .any(|row| row["groupId"] == id) =>
            {
                return Err(conflict("group still has researchers"));
            }
            Entity::Router
                if items(&config["groups"])
                    .iter()
                    .any(|row| row["routerId"] == id || row["procedureRouterId"] == id) =>
            {
                return Err(conflict("router is assigned to a researcher group"));
            }
            Entity::Procedure => {
                for researcher in config["researchers"]
                    .as_array_mut()
                    .ok_or_else(|| failed("Invalid researchers"))?
                {
                    if let Some(ids) = researcher["procedureIds"].as_array_mut() {
                        ids.retain(|linked| *linked != id);
                    }
                    if researcher["defaultProcedureId"] == id {
                        researcher["defaultProcedureId"] = Value::Null;
                    }
                }
            }
            Entity::Researcher => {
                tx.execute("DELETE FROM dc_routing_authoring WHERE (collection IN ('queries','checks') AND body->>'researcherId'=$1)
                    OR (collection='crawl' AND id=$2)", &[&id.to_string(), &id]).await.map_err(db_error)?;
            }
            _ => {}
        }
        config[key]
            .as_array_mut()
            .ok_or_else(|| failed("Invalid workspace collection"))?
            .retain(|row| row["id"] != id);
        Value::Null
    };
    validate_config(&config)?;
    tx.execute(
        "UPDATE dc_workspace SET config=$1::jsonb, revision=revision+1 WHERE id=1",
        &[&config],
    )
    .await
    .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    if !answer.is_null() {
        display_row(entity, &mut answer, &config, &datasets);
    }
    Ok(answer)
}

async fn read_router(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> Result<Json<Value>, HttpError> {
    Ok(Json(
        read_config(&database, &project).await?["routing"].clone(),
    ))
}

async fn save_router(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(mut body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    validation::common_router(&mut body)?;
    let mut conn = database.pool(&project)?.get().await.map_err(db_error)?;
    let tx = conn.transaction().await.map_err(db_error)?;
    let mut config: Value = tx
        .query_one("SELECT config FROM dc_workspace WHERE id=1 FOR UPDATE", &[])
        .await
        .map_err(db_error)?
        .get(0);
    ensure_defaults(&mut config);
    config["routing"] = body.clone();
    validate_config(&config)?;
    tx.execute(
        "UPDATE dc_workspace SET config=$1::jsonb, revision=revision+1 WHERE id=1",
        &[&config],
    )
    .await
    .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(body))
}

async fn default_settings() -> Json<Value> {
    Json(defaults())
}

async fn preview(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    Ok(Json(preview_value(&database, &project, body, false).await?))
}

async fn preview_value(
    database: &Database,
    project: &str,
    mut body: Value,
    embedding_only: bool,
) -> Result<Value, AppError> {
    let query = required_text(&body, "query")?;
    if query.len() > 8192 {
        return Err(bad("Query exceeds 8192 bytes"));
    }
    let mut config = read_config(database, project).await?;
    if let Some(routing) = body.get_mut("config") {
        validation::common_router(routing)?;
        config["routing"] = routing.clone();
    }
    for patch in items(&body["routers"]) {
        let mut stage = patch["stage"].clone();
        validation::stage(&mut stage)?;
        let id = integer(&patch["id"]).ok_or_else(|| bad("Invalid router ID"))?;
        if let Some(row) = config["routers"]
            .as_array_mut()
            .and_then(|rows| rows.iter_mut().find(|row| row["id"] == id))
        {
            row["stage"] = stage;
        }
    }
    let mut config: Config = serde_json::from_value(config).map_err(invalid_config)?;
    for patch in items(&body["routingOverrides"]) {
        let id = integer(&patch["id"]).ok_or_else(|| bad("Invalid researcher ID"))?;
        if let Some(row) = config.researchers.iter_mut().find(|row| row.id == id) {
            row.routing =
                serde_json::from_value(patch["routing"].clone()).map_err(invalid_config)?;
        }
    }
    let draft_id = if let Some(draft) = body.get("draft") {
        Some(apply_draft(&mut config, draft)?)
    } else {
        None
    };
    let options = crate::domain::workspace::research_preview::Options {
        procedures: body["procedures"].as_bool().unwrap_or(true),
        draft_id,
        embedding_only,
    };
    crate::domain::workspace::research_preview::preview(database, project, &config, &query, options)
        .await
}

fn apply_draft(config: &mut Config, draft: &Value) -> Result<i32, AppError> {
    if !draft.is_object() {
        return Err(bad("Expected researcher draft"));
    }
    let id = integer(&draft["id"]).unwrap_or(-1);
    let mut draft = draft.clone();
    let saved = config.researchers.iter().find(|r| r.id == id);
    draft["id"] = json!(id);
    draft["name"] = json!(draft["name"].as_str().unwrap_or_default().trim());
    draft["enabled"] = json!(draft["enabled"].as_bool().unwrap_or(true));
    draft["groupId"] = json!(integer(&draft["groupId"]).unwrap_or(1));
    draft["procedureIds"] = json!(saved
        .map(|item| item.procedure_ids.as_slice())
        .unwrap_or(&[]));
    draft["defaultProcedureId"] = json!(saved.and_then(|item| item.default_procedure_id));
    let researcher = serde_json::from_value(draft).map_err(invalid_config)?;
    if let Some(row) = config.researchers.iter_mut().find(|r| r.id == id) {
        *row = researcher;
    } else {
        config.researchers.push(researcher);
    }
    Ok(id)
}

async fn read_config(database: &Database, project: &str) -> Result<Value, AppError> {
    let mut config =
        serde_json::to_value(database.settings(project).await?.config).map_err(invalid_config)?;
    ensure_defaults(&mut config);
    Ok(config)
}

fn ensure_defaults(config: &mut Value) {
    if items(&config["groups"]).is_empty() && items(&config["routers"]).is_empty() {
        let defaults = defaults();
        config["routers"] = json!([{"id":1,"name":"전역 라우터","stage":defaults["stage"]}]);
        config["groups"] =
            json!([{"id":1,"name":"전역","description":"","routerId":1,"procedureRouterId":null}]);
        if config["routing"]["split"]["prompt"]
            .as_str()
            .is_none_or(str::is_empty)
        {
            config["routing"] = defaults["config"].clone();
        }
    }
    validation::display_stage(&mut config["routing"]["procedure"]);
    if let Some(routers) = config["routers"].as_array_mut() {
        for router in routers {
            validation::display_stage(&mut router["stage"]);
        }
    }
}

fn validate_config(config: &Value) -> Result<(), AppError> {
    serde_json::from_value::<Config>(config.clone())
        .map_err(invalid_config)?
        .validate()
}

fn display_row(entity: Entity, row: &mut Value, config: &Value, datasets: &[Value]) {
    let id = row["id"].clone();
    match entity {
        Entity::Researcher => {
            validation::display_stage(&mut row["router"]);
            row["datasetReadiness"] = Value::Null;
            if let Some(dataset) = integer(&row["config"]["datasetId"]) {
                row["datasetReadiness"] = json!(datasets
                    .iter()
                    .find(|item| item["id"] == dataset)
                    .and_then(|item| item["status"].as_str())
                    .map_or("empty", |status| match status {
                        "ready" => "ready",
                        "queued" | "running" | "building" => "building",
                        "error" | "failed" => "failed",
                        _ => "empty",
                    }));
            }
        }
        Entity::Group => {
            row["researcherCount"] = json!(items(&config["researchers"])
                .iter()
                .filter(|entry| entry["groupId"] == id)
                .count())
        }
        Entity::Router => {
            row["groups"] = json!(items(&config["groups"])
                .iter()
                .filter(|entry| entry["routerId"] == id || entry["procedureRouterId"] == id)
                .filter_map(|entry| entry["name"].as_str())
                .collect::<Vec<_>>())
        }
        Entity::Procedure => {}
    }
}

fn defaults() -> Value {
    use prompts::{INDIVIDUAL, PROCEDURE, RESEARCHER, SPLIT};
    json!({
        "config":{"split":{"method":"none","maxParts":4,"minChars":12,"partTopK":1,"prompt":SPLIT},
            "procedure":{"steps":[{"type":"embedding","topK":1,"minScore":0,"margin":1,"parts":true,"onError":"keyword"}]}},
        "stage":{"steps":[{"type":"embedding","topK":6,"minScore":0.6,"margin":1,"parts":true,"onError":"keyword"},
            {"type":"llm","topK":4,"prompt":RESEARCHER,"showScores":true,"allowNone":true,"parts":false,"onError":"skip"}]},
        "prompts":{"researcher":RESEARCHER,"procedure":PROCEDURE,"split":SPLIT,"individual":INDIVIDUAL}
    })
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn integer(value: &Value) -> Option<i32> {
    value.as_i64().and_then(|id| i32::try_from(id).ok())
}

fn required_text(body: &Value, field: &str) -> Result<String, AppError> {
    body[field]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| bad(format!("{field} is required")))
}

fn bad(message: impl Into<String>) -> AppError {
    AppError::BadRequest(message.into())
}
fn missing(message: impl Into<String>) -> AppError {
    AppError::NotFound(message.into())
}
fn conflict(message: impl Into<String>) -> AppError {
    AppError::Conflict(message.into())
}
fn failed(message: impl Into<String>) -> AppError {
    AppError::Internal(message.into())
}
fn invalid_config(error: serde_json::Error) -> AppError {
    bad(error.to_string())
}
fn db_error(error: impl std::fmt::Display) -> AppError {
    eprintln!("research admin database: {error}");
    AppError::Unavailable("Research admin data is unavailable".into())
}
