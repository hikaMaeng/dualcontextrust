use super::{models, routing, telemetry, Config, Models, Researcher, Stage, Step, Store};
use crate::domain::AppError;
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Instant};

pub struct Options {
    pub procedures: bool,
    pub draft_id: Option<i32>,
    pub embedding_only: bool,
}

pub async fn preview(
    store: &dyn Store,
    project: &str,
    config: &Config,
    query: &str,
    options: Options,
) -> Result<Value, AppError> {
    let models = models(store, project, &config.ai)
        .await?
        .tracked()
        .at_node("query");
    let mut response = preview_with_models(store, project, config, query, options, &models).await?;
    response["usage"] = telemetry::request_usage(&models.take_calls(), &[]);
    Ok(response)
}

pub(crate) async fn preview_with_models(
    store: &dyn Store,
    project: &str,
    config: &Config,
    query: &str,
    options: Options,
    models: &Models,
) -> Result<Value, AppError> {
    let mut prepared = config.clone();
    if options.embedding_only {
        if matches!(prepared.routing.split.method, super::SplitMethod::Llm) {
            prepared.routing.split.method = super::SplitMethod::None;
        }
        for stage in prepared
            .routers
            .iter_mut()
            .map(|entry| &mut entry.stage)
            .chain(
                prepared
                    .researchers
                    .iter_mut()
                    .filter_map(|entry| entry.router.as_mut()),
            )
            .chain([&mut prepared.routing.procedure])
        {
            stop_before_llm(stage);
        }
    }
    let started = Instant::now();
    let unready = store.unready(project, &prepared.researchers).await?;
    let (parts, selections, trace) =
        routing::researchers_with_parts(&prepared, models, query, &unready).await;
    let researcher_ms = started.elapsed().as_millis();
    let mut selected = Vec::new();
    let mut procedures = Vec::new();
    for choice in &selections {
        if let Some(researcher) = prepared
            .researchers
            .iter()
            .find(|item| item.id == choice.id)
        {
            selected.push(researcher.name.as_str());
            if options.procedures {
                let mut stages = Vec::new();
                let picked = routing::select_procedures(
                    &prepared,
                    &models
                        .stage("procedure-routing")
                        .researcher(&researcher.name),
                    researcher,
                    query,
                    &mut stages,
                    false,
                )
                .await;
                let steps = stages
                    .pop()
                    .map(|entry| entry["steps"].clone())
                    .unwrap_or_else(|| json!([]));
                procedures.push(json!({"researcher":researcher.name,"mode":mode(&steps),"selected":picked.iter().map(|p| &p.name).collect::<Vec<_>>(),"steps":steps}));
            }
        }
    }
    let ready = prepared
        .researchers
        .iter()
        .filter(|r| r.enabled && !unready.contains(&r.id))
        .collect::<Vec<_>>();
    let mut by_id = BTreeMap::<i32, f64>::new();
    let mut candidates = Vec::new();
    let mut asked = Vec::new();
    for term in std::iter::once(query).chain(parts.iter().map(String::as_str)) {
        let lanes: Vec<_> = trace.iter().filter(|lane| lane["query"] == term).collect();
        let mut groups = Vec::new();
        let mut individual = Vec::new();
        let mut selected_for_term = Vec::new();
        for lane in lanes {
            let group = lane["kind"] == "group";
            let names = array(&lane["selected"]);
            let steps = &lane["steps"];
            if group {
                groups.push(json!({"groupId":lane["groupId"],"group":lane["group"],"router":lane["router"],"mode":mode(steps),"steps":steps,"selected":names}));
            } else {
                individual.push(json!({"researcher":lane["researcher"],"selected":!names.is_empty(),"mode":mode(steps),"steps":steps}));
            }
            for name in names {
                if !selected_for_term.contains(&name) {
                    selected_for_term.push(name);
                }
            }
            let scores = array(steps)
                .iter()
                .find(|step| step["type"] == "embedding" && !array(&step["scores"]).is_empty())
                .map(|step| array(&step["scores"]))
                .unwrap_or(&[]);
            for score in scores {
                if let (Some(id), Some(value)) = (score["id"].as_i64(), score["score"].as_f64()) {
                    by_id
                        .entry(id as i32)
                        .and_modify(|old| *old = old.max(value))
                        .or_insert(value);
                }
            }
            if let Some(draft_id) = options.draft_id {
                let members = ready.iter().copied().filter(|r| {
                    if group {
                        r.router.is_none() && lane["groupId"] == r.group_id
                    } else {
                        r.router.is_some() && lane["researcher"] == r.name
                    }
                });
                let mut rows: Vec<_> = members
                    .map(|r| verdict(r, draft_id, names, scores))
                    .collect();
                rows.sort_by_key(|row| row["rank"].as_u64().unwrap_or(u64::MAX));
                if !rows.is_empty() {
                    let name = if group {
                        &lane["group"]
                    } else {
                        &lane["researcher"]
                    };
                    candidates.push(json!({"asked":term,"group":name,"items":rows}));
                }
            }
        }
        let first = groups.first();
        asked.push(json!({"asked":term,"mode":first.map_or("none",|g|g["mode"].as_str().unwrap_or("none")),
            "selected":selected_for_term,"steps":first.map_or_else(||json!([]),|g|g["steps"].clone()),"groups":groups,"individual":individual}));
    }
    let scores: Vec<_> = by_id.into_iter().filter_map(|(id,score)|prepared.researchers.iter().find(|item|item.id==id)
        .map(|researcher|json!({"name":researcher.name,"score":round(score),"selected":selected.contains(&researcher.name.as_str())}))).collect();
    let top_mode = asked
        .first()
        .and_then(|query| query["mode"].as_str())
        .unwrap_or("none");
    let mut result = json!({"parts":parts,"mode":top_mode,"selected":selected,"asked":asked,"scores":scores,"procedures":procedures,
        "researcherMs":researcher_ms,"ms":started.elapsed().as_millis()});
    if options.draft_id.is_some() {
        result["candidates"] = json!(candidates);
    }
    Ok(result)
}

fn stop_before_llm(stage: &mut Stage) {
    if let Some(position) = stage
        .steps
        .iter()
        .position(|step| matches!(step, Step::Llm { .. }))
    {
        stage.steps.truncate(position);
    }
}

fn verdict(item: &Researcher, draft_id: i32, names: &[Value], scores: &[Value]) -> Value {
    let passed = names.iter().any(|name| *name == item.name);
    let score = scores.iter().find(|score| score["id"] == item.id);
    let reason = if passed {
        None
    } else {
        score.map(|score| score["reason"].as_str().unwrap_or("later-step"))
    };
    json!({"name":item.name,"draft":draft_id==item.id,"score":score.and_then(|score|score["score"].as_f64()).map(round),
        "rank":score.and_then(|score|score["rank"].as_u64()),"passed":passed,"reason":reason})
}

fn mode(steps: &Value) -> String {
    let labels: Vec<_> = array(steps)
        .iter()
        .filter_map(|step| {
            let name = step["type"].as_str()?;
            let note = step["note"]
                .as_str()
                .filter(|note| note.starts_with("failed"));
            Some(note.map_or_else(|| name.to_owned(), |note| format!("{name}-{note}")))
        })
        .collect();
    if labels.is_empty() {
        "none".into()
    } else {
        labels.join(">")
    }
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn round(score: f64) -> f64 {
    (score * 10000.0).round() / 10000.0
}
