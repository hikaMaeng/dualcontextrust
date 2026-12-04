use super::{database_error, AdminError, State};
use crate::domain::workspace::{Config, PlanConfig, Store, Writer, WriterEngine, WriterMode};
use axum::{
    extract::{Path, State as Extract},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) async fn get_plan(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
) -> Result<Json<PlanConfig>, AdminError> {
    Ok(Json(state.db.settings(&project).await?.config.plan))
}

pub(super) async fn get_defaults() -> Json<Value> {
    let config = crate::domain::workspace::plan_defaults();
    Json(json!({"prompts":config["prompts"],"config":config}))
}

pub(super) async fn put_plan(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
    Json(mut body): Json<Value>,
) -> Result<Json<PlanConfig>, AdminError> {
    let defaults = get_defaults().await.0;
    let missing = |name: &str| AdminError::bad(format!("Missing plan field: {name}"));
    let plan = body
        .as_object_mut()
        .ok_or_else(|| AdminError::bad("Plan must be an object"))?;
    for key in [
        "mode",
        "maxLevels",
        "maxNeedsPerItem",
        "maxItems",
        "maxProvidedChars",
        "dedupe",
        "reevaluate",
        "prompts",
    ] {
        if !plan.contains_key(key) {
            return Err(missing(key));
        }
    }
    plan.entry("gapCheck")
        .or_insert_with(|| defaults["config"]["gapCheck"].clone());
    let reevaluate = plan["reevaluate"]
        .as_object()
        .ok_or_else(|| missing("reevaluate"))?;
    for key in ["maxRounds", "passScore", "maxMissing", "maxNewItems"] {
        if !reevaluate.contains_key(key) {
            return Err(missing(key));
        }
    }
    let prompts = plan
        .get_mut("prompts")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| missing("prompts"))?;
    for key in [
        "analyze",
        "prerequisites",
        "dedupe",
        "evaluate",
        "assess",
        "synthesize",
    ] {
        if matches!(key, "assess" | "synthesize") {
            prompts
                .entry(key)
                .or_insert_with(|| defaults["prompts"][key].clone());
        }
        let prompt = prompts
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| missing(key))?
            .trim();
        if prompt.is_empty() || prompt.chars().count() > 20_000 {
            return Err(AdminError::bad(format!(
                "Prompt {key} must be 1–20000 characters"
            )));
        }
        prompts.insert(key.into(), Value::String(prompt.into()));
    }
    let plan: PlanConfig =
        serde_json::from_value(body).map_err(|e| AdminError::bad(e.to_string()))?;
    plan.validate_limits()?;
    update(&state, &project, |config, _| {
        config.plan = plan.clone();
        Ok(Json(plan))
    })
    .await
}

pub(super) async fn get_writers(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
) -> Result<Json<Vec<Writer>>, AdminError> {
    let mut writers = state.db.settings(&project).await?.config.writers;
    writers.sort_by_key(|writer| writer.id);
    Ok(Json(writers))
}

#[derive(Deserialize)]
pub(super) struct WriterInput {
    name: String,
    engine: WriterEngine,
    mode: WriterMode,
    #[serde(default)]
    prompt: String,
}

impl WriterInput {
    fn into_writer(self, id: i32, active: bool) -> Result<Writer, AdminError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(AdminError::bad("Writer name is required"));
        }
        Ok(Writer {
            id,
            name: name.into(),
            engine: self.engine,
            mode: self.mode,
            prompt: self.prompt,
            active,
        })
    }
}

pub(super) async fn create_writer(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Writer>), AdminError> {
    let body: WriterInput =
        serde_json::from_value(body).map_err(|error| AdminError::bad(error.to_string()))?;
    update(&state, &project, |config, sequence| {
        let next = config
            .writers
            .iter()
            .map(|w| w.id)
            .max()
            .unwrap_or_default()
            .max(*sequence)
            .checked_add(1)
            .ok_or_else(|| AdminError::bad("Writer ID limit reached"))?;
        let writer = body.into_writer(next, false)?;
        unique(config, &writer)?;
        *sequence = next;
        config.writers.push(writer.clone());
        Ok((StatusCode::CREATED, Json(writer)))
    })
    .await
}

pub(super) async fn update_writer(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i32)>,
    Json(body): Json<Value>,
) -> Result<Json<Writer>, AdminError> {
    let body: WriterInput =
        serde_json::from_value(body).map_err(|error| AdminError::bad(error.to_string()))?;
    update(&state, &project, |config, _| {
        let index = config
            .writers
            .iter()
            .position(|writer| writer.id == id)
            .ok_or_else(AdminError::missing)?;
        let writer = body.into_writer(id, config.writers[index].active)?;
        unique(config, &writer)?;
        config.writers[index] = writer.clone();
        Ok(Json(writer))
    })
    .await
}

pub(super) async fn activate_writer(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, AdminError> {
    update(&state, &project, |config, _| {
        if !config.writers.iter().any(|writer| writer.id == id) {
            return Err(AdminError::missing());
        }
        for writer in &mut config.writers {
            writer.active = writer.id == id;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

pub(super) async fn delete_writer(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, AdminError> {
    update(&state, &project, |config, sequence| {
        if config.writers.iter().any(|writer| writer.id == id) {
            *sequence = (*sequence).max(id);
        }
        config.writers.retain(|writer| writer.id != id);
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn unique(config: &Config, writer: &Writer) -> Result<(), AdminError> {
    if config
        .writers
        .iter()
        .any(|other| other.id != writer.id && other.name == writer.name)
    {
        return Err(AdminError(
            StatusCode::CONFLICT,
            "Writer name already exists".into(),
        ));
    }
    Ok(())
}

async fn update<T>(
    state: &State,
    project: &str,
    operation: impl FnOnce(&mut Config, &mut i32) -> Result<T, AdminError>,
) -> Result<T, AdminError> {
    let mut db = state
        .db
        .pool(project)?
        .get()
        .await
        .map_err(database_error)?;
    let tx = db.transaction().await.map_err(database_error)?;
    let current = tx
        .query_one(
            "SELECT config,writer_sequence FROM dc_workspace WHERE id=1 FOR UPDATE",
            &[],
        )
        .await
        .map_err(database_error)?;
    let mut sequence = current.get(1);
    let mut config: Config = serde_json::from_value(current.get(0)).map_err(database_error)?;
    let result = operation(&mut config, &mut sequence)?;
    let updated = serde_json::to_value(&config).map_err(database_error)?;
    // Patch only fields owned by this router. Other management routes may extend the workspace document.
    let new = json!({"writers":updated["writers"],"plan":updated["plan"]});
    tx.execute(
        "UPDATE dc_workspace SET config=config || $1::jsonb, writer_sequence=$2, revision=revision+1 WHERE id=1",
        &[&new,&sequence],
    )
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok(result)
}
