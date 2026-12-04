use super::{
    assist::{round, stage_for},
    bad, db_error, insert_queries, integer, items, missing, normalize_query, queries, read_config,
    HttpError,
};
use crate::{domain::AppError, infra::database::Database};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Filter {
    researcher_id: i32,
    limit: Option<usize>,
    runs: Option<usize>,
}

struct Run {
    id: i64,
    created: Value,
    query: String,
    status: String,
    plan: bool,
    item: bool,
    selected: BTreeSet<String>,
    scores: BTreeMap<String, f64>,
    materials: BTreeMap<String, usize>,
    routing: Value,
}

impl Run {
    fn new(id: i64, created: Value, query: String, status: &str, plan: bool) -> Self {
        Self {
            id,
            created,
            query,
            status: status.into(),
            plan,
            item: false,
            selected: BTreeSet::new(),
            scores: BTreeMap::new(),
            materials: BTreeMap::new(),
            routing: Value::Null,
        }
    }

    fn fold(&mut self, scores: &[Value], pairs: &[Value]) {
        for row in scores {
            let Some(name) = row["name"].as_str() else {
                continue;
            };
            if let Some(score) = row["score"].as_f64() {
                self.scores
                    .entry(name.into())
                    .and_modify(|current| *current = current.max(score))
                    .or_insert(score);
            }
            if row["selected"] == true {
                self.selected.insert(name.into());
            }
        }
        for pair in pairs {
            let Some(name) = pair["researcher"].as_str() else {
                continue;
            };
            self.selected.insert(name.into());
            let count = pair["materialCount"]
                .as_u64()
                .map(|count| count as usize)
                .unwrap_or_else(|| items(&pair["materials"]).len());
            *self.materials.entry(name.into()).or_default() += count;
        }
    }

    fn near(
        &self,
        target: &str,
        minimum: f64,
        margin: f64,
        lane: &BTreeSet<&str>,
    ) -> Option<(f64, f64)> {
        let &score = self.scores.get(target)?;
        let top = lane
            .iter()
            .filter_map(|name| self.scores.get(*name))
            .fold(score, |top, &score| top.max(score));
        let threshold = minimum.max(top - margin);
        (score < threshold && threshold - score <= 0.05).then_some((score, threshold))
    }
}

pub(super) async fn candidates(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, HttpError> {
    let limit = filter.limit.unwrap_or(30);
    if filter.researcher_id < 1 || !(1..=100).contains(&limit) {
        return Err(bad("Invalid researcherId or limit").into());
    }
    let config = read_config(&db, &project).await?;
    let Some(target) = items(&config["researchers"])
        .iter()
        .find(|r| r["id"] == filter.researcher_id)
    else {
        return Ok(Json(json!([])));
    };
    let name = target["name"].as_str().unwrap_or_default();
    let stage = stage_for(&config, target);
    let rule = items(&stage["steps"])
        .iter()
        .find(|step| step["type"] == "embedding")
        .and_then(|step| Some((step["minScore"].as_f64()?, step["margin"].as_f64()?)));
    let lane = if target["router"].is_object() {
        BTreeSet::from([name])
    } else {
        items(&config["researchers"])
            .iter()
            .filter(|peer| {
                peer["enabled"] == true
                    && peer["router"].is_null()
                    && peer["groupId"] == target["groupId"]
            })
            .filter_map(|peer| peer["name"].as_str())
            .collect()
    };
    let labeled = queries(&db, &project, Some(filter.researcher_id), false).await?;
    let skip = labeled
        .iter()
        .filter_map(|row| row["text"].as_str())
        .collect::<BTreeSet<_>>();
    let runs = observed(&db, &project, 500, true).await?;
    let mut seen = BTreeSet::new();
    let mut chosen = Vec::new();
    for run in runs
        .iter()
        .filter(|r| r.status == "ok" && (!r.plan || r.item))
    {
        if skip.contains(run.query.as_str()) || seen.contains(run.query.as_str()) {
            continue;
        }
        let near = if run.selected.contains(name) {
            None
        } else {
            rule.and_then(|(min, margin)| run.near(name, min, margin, &lane))
        };
        let (order, reason) = if run.selected.is_empty() {
            (0, "no-researcher")
        } else if run.materials.get(name) == Some(&0) {
            (1, "no-material")
        } else if near.is_some() {
            (2, "near-threshold")
        } else {
            continue;
        };
        let mut row = json!({"runId":run.id,"createdAt":run.created,"query":run.query,"reason":reason,
            "selected":run.selected,"planItem":run.item});
        if let Some((score, threshold)) = near.filter(|_| order == 2) {
            row["score"] = json!(score);
            row["threshold"] = json!(threshold);
        }
        chosen.push((order, run.id, row));
        seen.insert(run.query.as_str());
    }
    chosen.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    Ok(Json(json!(chosen
        .into_iter()
        .take(limit)
        .map(|(_, _, value)| value)
        .collect::<Vec<_>>())))
}

pub(super) async fn stats(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, HttpError> {
    let limit = filter.runs.unwrap_or(200);
    if filter.researcher_id < 1 || !(1..=500).contains(&limit) {
        return Err(bad("Invalid researcherId or runs").into());
    }
    let config = read_config(&db, &project).await?;
    let target = items(&config["researchers"])
        .iter()
        .find(|r| r["id"] == filter.researcher_id)
        .ok_or_else(|| missing("Researcher not found"))?;
    let name = target["name"].as_str().unwrap_or_default();
    let runs = observed(&db, &project, limit, false).await?;
    let mut selected = 0;
    let mut empty = 0;
    let mut near = Vec::new();
    for run in &runs {
        if let Some(materials) = run.materials.get(name) {
            selected += 1;
            if *materials == 0 {
                empty += 1;
            }
            continue;
        }
        let Some(score) = run.scores.get(name).copied() else {
            continue;
        };
        let stage = stage_for(
            if run.routing["groups"].is_array() {
                &run.routing
            } else {
                &config
            },
            target,
        );
        let score_rule = items(&stage["steps"])
            .iter()
            .find(|step| step["type"] == "embedding")
            .and_then(|step| step["minScore"].as_f64());
        if let Some(threshold) = score_rule.filter(|threshold| score >= threshold - 0.05) {
            near.push((score,json!({"runId":run.id,"query":run.query,"score":round(score),"threshold":threshold})));
        }
    }
    near.sort_by(|a, b| b.0.total_cmp(&a.0));
    let fraction = (selected > 0).then(|| round(f64::from(empty) / f64::from(selected)));
    Ok(Json(json!({"researcherId":filter.researcher_id,
        "window":{"runs":runs.len(),"from":runs.last().map(|r|&r.created),"to":runs.first().map(|r|&r.created)},
        "selected":selected,"zeroMaterialRate":fraction,"nearMisses":near.into_iter().take(20).map(|(_,row)|row).collect::<Vec<_>>() })))
}

pub(super) async fn from_run(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let id = integer(&body["researcherId"])
        .filter(|id| *id > 0)
        .ok_or_else(|| bad("Invalid researcherId"))?;
    let run = body["runId"]
        .as_i64()
        .filter(|id| *id > 0)
        .ok_or_else(|| bad("Invalid runId"))?;
    let conn = db.pool(&project)?.get().await.map_err(db_error)?;
    let mut old=conn.query_opt("SELECT r.request->>'query' FROM dc_admin_runs a JOIN dc_runs r ON r.id=a.run_id
        WHERE a.number=$1 AND NOT EXISTS(SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)",&[&run])
        .await.map_err(db_error)?.and_then(|row|row.get::<_,Option<String>>(0));
    if old.is_none() && db.is_migrated(&project) {
        if let Ok(run) = i32::try_from(run) {
            old = conn
                .query_opt(
                    "SELECT query FROM augment_runs r WHERE id=$1
                AND NOT EXISTS(SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=r.id)",
                    &[&run],
                )
                .await
                .map_err(db_error)?
                .map(|row| row.get(0));
        }
    }
    let original = old.ok_or_else(|| missing("run or researcher not found"))?;
    let text = match body.get("query") {
        Some(text) => text
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| bad("Invalid query"))?,
        None => &original,
    };
    drop(conn);
    let query = normalize_query(
        &json!({"researcherId":id,"text":text,"kind":"log","purpose":body.get("purpose").cloned().unwrap_or(json!("tune")),
        "expect":body["expect"],"expectedOthers":[],"source":{"generator":"log","runId":run,"planItem":text!=original}}),
    )?;
    let row = insert_queries(&db, &project, vec![query], false)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| missing("query not saved"))?;
    Ok((StatusCode::CREATED, Json(row)))
}

async fn observed(
    db: &Database,
    project: &str,
    limit: usize,
    with_items: bool,
) -> Result<Vec<Run>, AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    let n = limit as i64;
    let mut result = Vec::new();
    let rows=conn.query("SELECT a.number,to_jsonb(r.created_at),r.request,
        r.snapshot#>'{termination,result}',r.failure FROM dc_admin_runs a JOIN dc_runs r ON r.id=a.run_id
        WHERE (r.failure IS NOT NULL OR r.snapshot#>'{termination,result}' IS NOT NULL)
        AND NOT EXISTS(SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)
        ORDER BY r.created_at DESC LIMIT $1",&[&n]).await.map_err(db_error)?;
    for row in rows {
        let request: Value = row.get(2);
        let output: Option<Value> = row.get(3);
        let output = output.unwrap_or_default();
        let error: Option<String> = row.get(4);
        if with_items && (error.is_some() || output["context_error"].is_string()) {
            continue;
        }
        let id = row.get(0);
        let created: Value = row.get(1);
        let query = request["query"].as_str().unwrap_or_default().to_owned();
        let plan = output["plan"].is_object();
        let mut run = Run::new(
            id,
            created,
            query,
            if error.is_some() { "error" } else { "ok" },
            plan,
        );
        let route = items(&output["routing"]);
        fill_native_route(&mut run, route);
        run.fold(&[], items(&output["pairs"]));
        result.push(run);
        if with_items && plan {
            for item in items(&output["plan"]["items"]) {
                let id_of = &item["id"];
                let Some(query) = item["query"].as_str().map(str::to_owned).or_else(|| {
                    item["name"].as_str().map(|name| {
                        format!(
                            "{name}: {}",
                            item["description"].as_str().unwrap_or_default()
                        )
                    })
                }) else {
                    continue;
                };
                let mut run = Run::new(id, row.get(1), query, "ok", true);
                run.item = true;
                fill_native_route(&mut run, &items(route_for_item(route, id_of)));
                let pairs = items(&output["pairs"])
                    .iter()
                    .filter(|pair| pair["item"] == *id_of)
                    .cloned()
                    .collect::<Vec<_>>();
                run.fold(&[], &pairs);
                result.push(run);
            }
        }
    }
    if db.is_migrated(project) {
        let rows=conn.query("SELECT r.id,to_jsonb(r.created_at),r.query,r.status,r.researcher_routing,r.routing,r.pairs,r.settings->'routing',
            r.researcher_names FROM augment_runs r WHERE r.status<>'running' AND (NOT $2 OR r.status='ok')
            AND NOT EXISTS(SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=r.id) ORDER BY r.id DESC LIMIT $1",
            &[&n,&with_items]).await.map_err(db_error)?;
        let mut archived_ids = Vec::new();
        for row in rows {
            let id: i32 = row.get(0);
            let routing = row.get::<_, Option<Value>>(5).unwrap_or_default();
            let pairs = row.get::<_, Option<Value>>(6).unwrap_or_default();
            let planned = row.get::<_, Option<String>>(4).as_deref() == Some("plan");
            let mut run = Run::new(
                i64::from(id),
                row.get(1),
                row.get(2),
                row.get::<_, String>(3).as_str(),
                planned,
            );
            run.routing = row.get::<_, Option<Value>>(7).unwrap_or_default();
            run.fold(items(&routing["researchers"]), items(&pairs));
            if let Some(names) = row.get::<_, Option<Vec<String>>>(8) {
                for name in names {
                    run.materials.entry(name.clone()).or_default();
                    run.selected.insert(name);
                }
            }
            if planned {
                archived_ids.push(id);
            }
            result.push(run);
        }
        if with_items && !archived_ids.is_empty() {
            let rows=conn.query("SELECT n.run_id,to_jsonb(r.created_at),n.key,n.detail->'augment',r.plan->'items'
                FROM augment_run_nodes n JOIN augment_runs r ON r.id=n.run_id
                WHERE r.id=ANY($1::int[]) AND n.key LIKE 'item:%' ORDER BY n.run_id DESC,n.key",&[&archived_ids])
                .await.map_err(db_error)?;
            for row in rows {
                let key: String = row.get(2);
                let augment = row.get::<_, Option<Value>>(3).unwrap_or_default();
                let plan = row.get::<_, Option<Value>>(4).unwrap_or_default();
                let Some(item) = items(&plan).iter().find(|item| {
                    item["id"]
                        .as_str()
                        .is_some_and(|id| format!("item:{id}") == key)
                }) else {
                    continue;
                };
                if !augment.is_object() {
                    continue;
                }
                let query = format!(
                    "{}: {}",
                    item["name"].as_str().unwrap_or_default(),
                    item["description"].as_str().unwrap_or_default()
                );
                let mut run = Run::new(
                    i64::from(row.get::<_, i32>(0)),
                    row.get(1),
                    query,
                    "ok",
                    true,
                );
                run.item = true;
                run.fold(
                    items(&augment["routing"]["researchers"]),
                    items(&augment["pairs"]),
                );
                result.push(run);
            }
        }
    }
    result.sort_by(|a, b| b.id.cmp(&a.id).then_with(|| a.item.cmp(&b.item)));
    if !with_items {
        result.truncate(limit);
    }
    Ok(result)
}

fn fill_native_route(run: &mut Run, entries: &[Value]) {
    for entry in entries {
        if entry["kind"] == "procedure" {
            continue;
        }
        for name in items(&entry["selected"]).iter().filter_map(Value::as_str) {
            run.selected.insert(name.into());
        }
        for step in items(&entry["steps"]) {
            run.fold(items(&step["scores"]), &[]);
        }
    }
}

fn route_for_item<'a>(entries: &'a [Value], id: &Value) -> &'a Value {
    entries
        .iter()
        .find(|entry| entry["item"] == *id && entry["routing"].is_array())
        .map_or(&Value::Null, |entry| &entry["routing"])
}
