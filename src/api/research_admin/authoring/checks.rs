use super::{new_record, normalize_query, queries, record};
use crate::{
    api::research_admin::{
        apply_draft, bad, db_error, integer, items, read_config, validation, HttpError,
    },
    domain::{
        workspace::{self, research_preview, Config, Models, Researcher, Store},
        AppError,
    },
    infra::database::Database,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

fn check_slots(project: &str) -> Arc<Semaphore> {
    static SLOTS: OnceLock<Mutex<BTreeMap<String, Weak<Semaphore>>>> = OnceLock::new();
    let mut slots = SLOTS
        .get_or_init(Mutex::default)
        .lock()
        .expect("check queue mutex");
    slots.retain(|_, slot| slot.strong_count() > 0);
    if let Some(semaphore) = slots.get(project).and_then(Weak::upgrade) {
        return semaphore;
    }
    let semaphore = Arc::new(Semaphore::new(2));
    slots.insert(project.to_owned(), Arc::downgrade(&semaphore));
    semaphore
}

struct Job {
    saved: Config,
    proposed: Config,
    researcher: Researcher,
    queries: Vec<Value>,
    stages: Value,
    repeats: usize,
    baseline: bool,
    snapshot: Value,
}

impl Job {
    fn llm(&self) -> bool {
        items(&self.stages).iter().any(|step| *step == "llm")
    }
    fn collect(&self) -> bool {
        items(&self.stages).iter().any(|step| *step == "collect")
    }
}

async fn plan(db: &Database, project: &str, body: Value) -> Result<Job, AppError> {
    let mut stages = Vec::new();
    for item in validation::optional_list(&body, "stages")? {
        let stage = item
            .as_str()
            .filter(|name| matches!(*name, "embedding" | "llm" | "collect"))
            .ok_or_else(|| bad("Invalid routing check stage"))?;
        if !stages.contains(&stage) {
            stages.push(stage);
        }
    }
    if stages.is_empty() {
        return Err(bad("At least one check stage is required"));
    }
    let repeats = if body.get("repeats").is_some() {
        validation::bounded_integer(&body, "repeats", 1, 5)? as usize
    } else {
        1
    };
    let baseline = validation::flag(&body, "compareBaseline", true)?;
    let config = read_config(db, project).await?;
    let hash = fingerprint(&config);
    let saved: Config =
        serde_json::from_value(config).map_err(crate::api::research_admin::invalid_config)?;
    let mut proposed = saved.clone();
    let draft = &body["draft"];
    let id = apply_draft(&mut proposed, draft)?;
    let researcher = proposed
        .researchers
        .iter()
        .find(|row| row.id == id)
        .ok_or_else(|| bad("No researcher draft provided"))?
        .clone();
    let owner = integer(&draft["id"]).filter(|id| saved.researchers.iter().any(|r| r.id == *id));
    let query_rows = if let Some(rows) = body.get("queries") {
        let rows = rows
            .as_array()
            .ok_or_else(|| bad("queries must be an array"))?;
        if rows.len() > 1000 {
            return Err(bad("At most 1000 queries are allowed"));
        }
        rows.iter()
            .map(|item| {
                let mut row = normalize_query(item)?;
                if let Some(id) = integer(&item["id"]) {
                    row["id"] = json!(id);
                }
                Ok(row)
            })
            .collect::<Result<_, AppError>>()?
    } else {
        queries(db, project, owner, true).await?
    };
    let group = proposed
        .groups
        .iter()
        .find(|g| g.id == researcher.group_id)
        .or(proposed.groups.first())
        .ok_or_else(|| bad("Researcher group not found"))?;
    let router = proposed
        .routers
        .iter()
        .find(|r| r.id == group.router_id)
        .ok_or_else(|| bad("Researcher router not found"))?;
    let lane = researcher.router.as_ref().unwrap_or(&router.stage);
    let compared = proposed
        .researchers
        .iter()
        .filter(|r| r.id != id && r.enabled && r.group_id == group.id && r.router.is_none())
        .map(|r| &r.name)
        .collect::<Vec<_>>();
    let public_queries: Vec<_> = query_rows.iter().map(query_summary).collect();
    let stages = json!(stages);
    let snapshot = json!({"draft":draft,"group":{"id":group.id,"name":group.name},"router":{
        "id":researcher.router.is_none().then_some(router.id),
        "name":if researcher.router.is_some(){&researcher.name}else{&router.name},"stage":lane},
        "embeddingModel":proposed.ai.embedding.model,"chatModel":proposed.ai.chat.model,
        "stages":stages,"repeats":repeats,"queries":public_queries,"compared":compared,"split":proposed.routing.split,
        "fingerprint":hash,"compareBaseline":baseline});
    Ok(Job {
        saved,
        proposed,
        researcher,
        queries: query_rows,
        stages,
        repeats,
        baseline,
        snapshot,
    })
}

pub(super) async fn embedding_check(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(mut body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    if !body.is_object() {
        return Err(bad("Expected a check request").into());
    }
    body["stages"] = json!(["embedding"]);
    body["repeats"] = json!(1);
    let job = plan(&db, &project, body).await?;
    let started = Instant::now();
    let mut result = evaluate(&db, &project, &job, None).await?;
    result["ms"] = json!(started.elapsed().as_millis());
    Ok(Json(result))
}

pub(super) async fn estimate(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    let job = plan(&db, &project, body).await?;
    let steps = items(&job.snapshot["router"]["stage"]["steps"]);
    let all_embeddings = steps
        .iter()
        .filter(|step| step["type"] == "embedding")
        .count();
    let all_llm = steps.iter().filter(|step| step["type"] == "llm").count();
    let query_count = job.queries.len();
    let split = &job.snapshot["split"];
    let parts = if split["method"] == "none" || (!job.llm() && split["method"] == "llm") {
        0
    } else {
        split["maxParts"].as_u64().unwrap_or(4) as usize
    };
    let embedding = (usize::from(all_embeddings > 0) * (1 + parts)) * query_count
        + all_embeddings * usize::from(query_count > 0);
    let llm = if job.llm() {
        query_count
            * (job.repeats
                * (all_llm
                    + parts
                        * steps
                            .iter()
                            .filter(|step| step["type"] == "llm" && step["parts"] == true)
                            .count())
                + usize::from(split["method"] == "llm"))
    } else {
        0
    };
    let multiplier = if job.baseline { 2 } else { 1 };
    Ok(Json(
        json!({"embeddingCalls":embedding*multiplier,"chatCalls":llm*multiplier,"queries":query_count}),
    ))
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct CheckFilter {
    researcher_id: Option<String>,
}

pub(super) async fn list(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(filter): Query<CheckFilter>,
) -> Result<Json<Vec<Value>>, HttpError> {
    let owner = filter
        .researcher_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(|id| {
            id.parse::<i32>()
                .map(|id| id.to_string())
                .map_err(|_| bad("researcherId must be an integer"))
        })
        .transpose()?;
    let config = read_config(&db, &project).await?;
    let fingerprint = fingerprint(&config);
    let conn = db.pool(&project)?.get().await.map_err(db_error)?;
    let rows = conn
        .query(
            "SELECT body FROM dc_routing_authoring WHERE collection='checks'
        AND (body->>'researcherId') IS NOT DISTINCT FROM $1::text ORDER BY id DESC LIMIT 20",
            &[&owner],
        )
        .await
        .map_err(db_error)?;
    Ok(Json(
        rows.into_iter()
            .map(|row| with_stale(row.get(0), &fingerprint))
            .collect(),
    ))
}

pub(super) async fn get_check(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<Json<Value>, HttpError> {
    let config = read_config(&db, &project).await?;
    Ok(Json(with_stale(
        record(&db, &project, "checks", id).await?,
        &fingerprint(&config),
    )))
}

pub(super) async fn start(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, HttpError> {
    enqueue(db, project, body).await
}

pub(super) async fn rerun(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<Response, HttpError> {
    let existing = record(&db, &project, "checks", id).await?;
    let request = if let Some(request) = existing.get("request") {
        request.clone()
    } else {
        let snapshot = &existing["snapshot"];
        json!({"draft":snapshot["draft"],"stages":snapshot["stages"],"repeats":snapshot["repeats"],
            "compareBaseline":!existing["result"]["baseline"].is_null()})
    };
    enqueue(db, project, request).await
}

async fn enqueue(db: Arc<Database>, project: String, body: Value) -> Result<Response, HttpError> {
    let job = plan(&db, &project, body.clone()).await?;
    let mut conn = db.pool(&project)?.get().await.map_err(db_error)?;
    let tx = conn.transaction().await.map_err(db_error)?;
    tx.query_one("SELECT pg_advisory_xact_lock(8612053)", &[])
        .await
        .map_err(db_error)?;
    let queue: i64 = tx
        .query_one(
            "SELECT count(*) FROM dc_routing_authoring WHERE collection='checks'
        AND body->>'status'='queued'",
            &[],
        )
        .await
        .map_err(db_error)?
        .get(0);
    if queue >= 20 {
        return Ok((StatusCode::TOO_MANY_REQUESTS,Json(json!({"error":"check-queue-full","message":"The routing check queue contains 20 jobs"}))).into_response());
    }
    let created=new_record(&tx,"checks",json!({
        "status":"queued","researcherId":job.snapshot["draft"]["id"],"progress":{"done":0,"total":job.queries.len()},
        "snapshot":job.snapshot,"result":null,"error":null,"finishedAt":null,"request":body
    })).await?;
    let owner = integer(&created["researcherId"]).map(|id| id.to_string());
    tx.execute("DELETE FROM dc_routing_authoring WHERE collection='checks' AND id IN (
        SELECT id FROM dc_routing_authoring WHERE collection='checks' AND (body->>'researcherId') IS NOT DISTINCT FROM $1::text
        AND body->>'status' NOT IN ('queued','running') ORDER BY id DESC OFFSET 19)",&[&owner]).await.map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    drop(conn);
    let id = integer(&created["id"]).ok_or_else(|| bad("Invalid check ID"))?;
    let public = with_stale(created, job_hash(&job));
    tokio::spawn(async move {
        let slots = check_slots(&project);
        if let Ok(_permit) = slots.acquire_owned().await {
            if let Err(error) = run_job(&db, &project, id, &job).await {
                eprintln!("routing check {project}/{id}: {error}");
            }
        }
    });
    Ok((StatusCode::ACCEPTED, Json(public)).into_response())
}

pub(super) async fn cancel(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let hash = fingerprint(&read_config(&db, &project).await?);
    let changed = patch_active(
        &db,
        &project,
        id,
        json!({"status":"cancelled","error":"Cancelled"}),
        true,
    )
    .await?;
    let check = match changed {
        Some(check) => check,
        None => record(&db, &project, "checks", id).await?,
    };
    Ok((StatusCode::ACCEPTED, Json(with_stale(check, &hash))))
}

async fn run_job(db: &Database, project: &str, id: i32, job: &Job) -> Result<(), AppError> {
    if patch_active(db, project, id, json!({"status":"running"}), false)
        .await?
        .is_none()
    {
        return Ok(());
    }
    let work = async {
        tokio::time::timeout(
            Duration::from_secs(3600),
            evaluate(db, project, job, Some(id)),
        )
        .await
        .unwrap_or_else(|_| {
            Err(AppError::Unavailable(
                "Routing check exceeded one hour".into(),
            ))
        })
    };
    let result = tokio::select! {
        result=work=>result,
        _=async {loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if let Ok(check)=record(db,project,"checks",id).await {
                if check["status"]=="cancelled" {return;}
            }
        }}=>return Ok(()),
    };
    let completed = match result {
        Ok(result) => json!({"status":"done","result":result}),
        Err(error) => json!({"status":"failed","error":error.to_string()}),
    };
    patch_active(db, project, id, completed, true).await?;
    Ok(())
}

async fn patch_active(
    db: &Database,
    project: &str,
    id: i32,
    patch: Value,
    finish: bool,
) -> Result<Option<Value>, AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    let row=conn.query_opt("UPDATE dc_routing_authoring SET body=body||$2::jsonb||
        CASE WHEN $3 THEN jsonb_build_object('finishedAt',clock_timestamp()) ELSE '{}'::jsonb END
        WHERE collection='checks' AND id=$1 AND body->>'status' IN ('queued','running') RETURNING body",&[&id,&patch,&finish])
        .await.map_err(db_error)?;
    Ok(row.map(|row| row.get(0)))
}

async fn evaluate(
    db: &Database,
    project: &str,
    job: &Job,
    job_id: Option<i32>,
) -> Result<Value, AppError> {
    let models = workspace::models(db, project, &job.proposed.ai)
        .await?
        .tracked()
        .stage("authoring")
        .at_node("query");
    let mut rows = Vec::new();
    let mut previous = Vec::new();
    for (position, query) in job.queries.iter().enumerate() {
        rows.push(evaluate_one(db, project, job, &models, &job.proposed, query).await?);
        if job.baseline {
            previous.push(evaluate_one(db, project, job, &models, &job.saved, query).await?);
        }
        if let Some(id) = job_id {
            let patch = json!({"progress":{"done":position+1,"total":job.queries.len()}});
            if patch_active(db, project, id, patch, false).await?.is_none() {
                return Err(AppError::Conflict("Cancelled".into()));
            }
        }
    }
    let mut result = json!({"rows":rows,"metrics":metrics(&rows,job.baseline.then_some(previous.as_slice())),
        "baseline":job.baseline.then(||metrics(&previous,None))});
    if rows.iter().any(|row| row.get("undecided").is_some()) {
        result["undecided"] = json!("llm-required");
    }
    let mut calls = models.take_calls();
    for call in &mut calls {
        call["stage"] = json!("authoring");
    }
    result["usage"] = workspace::telemetry::request_usage(&calls, &[]);
    Ok(result)
}

async fn evaluate_one(
    db: &Database,
    project: &str,
    job: &Job,
    models: &Models,
    config: &Config,
    query: &Value,
) -> Result<Value, AppError> {
    let text = query["text"].as_str().unwrap_or_default();
    let owner = config
        .researchers
        .iter()
        .find(|item| item.id == job.researcher.id);
    let name = owner.map_or(job.researcher.name.as_str(), |r| r.name.as_str());
    let preview = research_preview::preview_with_models(
        db,
        project,
        config,
        text,
        research_preview::Options {
            procedures: false,
            draft_id: Some(job.researcher.id),
            embedding_only: true,
        },
        models,
    )
    .await?;
    let group = &job.snapshot["group"]["name"];
    let stage = items(&job.snapshot["router"]["stage"]["steps"]);
    let lane_name = if job.researcher.router.is_some() {
        name
    } else {
        group.as_str().unwrap_or_default()
    };
    let lane = items(&preview["candidates"])
        .iter()
        .find(|lane| lane["group"] == lane_name && lane["asked"] == text);
    let candidates = lane.map_or(&[][..], |lane| items(&lane["items"]));
    let pick = candidates.iter().find(|entry| entry["draft"] == true);
    let mut selected =
        owner.is_some() && items(&preview["selected"]).iter().any(|item| *item == name);
    let mut actual = preview.clone();
    let mut llm_count = 0;
    let mut votes = BTreeMap::<String, usize>::new();
    let llm = job.llm();
    if llm {
        for _ in 0..job.repeats {
            actual = research_preview::preview_with_models(
                db,
                project,
                config,
                text,
                research_preview::Options {
                    procedures: false,
                    draft_id: None,
                    embedding_only: false,
                },
                models,
            )
            .await?;
            if owner.is_some() && items(&actual["selected"]).iter().any(|item| *item == name) {
                llm_count += 1;
            }
            for name in items(&actual["selected"]).iter().filter_map(Value::as_str) {
                *votes.entry(name.to_owned()).or_default() += 1;
            }
        }
        selected = llm_count * 2 > job.repeats;
    }
    let lane = items(&actual["asked"]).first();
    let selected_others = if llm {
        votes
            .into_iter()
            .filter(|(item, count)| item != name && count * 2 > job.repeats)
            .map(|(item, _)| item)
            .collect::<Vec<_>>()
    } else {
        items(&actual["selected"])
            .iter()
            .filter_map(Value::as_str)
            .filter(|item| *item != name)
            .map(str::to_owned)
            .collect()
    };
    let undecided =
        !llm && stage.first().is_some_and(|step| step["type"] == "llm") && owner.is_some();
    let collect = if let Some(owner) = owner.filter(|_| job.collect() && selected) {
        match db.collect(project, owner, text, models).await {
            Ok(materials) => {
                json!({"materials":materials.len(),"topScore":materials.iter().filter_map(|m|m.score).max_by(f64::total_cmp)})
            }
            Err(error) => json!({"materials":0,"topScore":null,"error":error.to_string()}),
        }
    } else {
        Value::Null
    };
    let rule = stage.iter().find(|step| step["type"] == "embedding");
    let embedding = if let Some(rule) = rule {
        let competitors: Vec<_> = candidates
            .iter()
            .filter(|row| row["draft"] == false && row["score"].is_number())
            .take(5)
            .map(|row| json!({"name":row["name"],"score":row["score"]}))
            .collect();
        let top = candidates
            .first()
            .map(|row| row["score"].clone())
            .unwrap_or(Value::Null);
        let picked = pick
            .cloned()
            .unwrap_or_else(|| json!({"passed":false,"reason":"not-candidate"}));
        json!({"score":picked["score"],"rank":picked["rank"],"topScore":top,"minScore":rule["minScore"],
            "margin":rule["margin"],"topK":rule["topK"],"passed":picked["passed"],"reason":picked["reason"],"competitors":competitors})
    } else {
        Value::Null
    };
    let associated = if llm && stage.iter().any(|step| step["type"] == "llm") {
        let step_notes = lane
            .map(|lane| items(&lane["steps"]))
            .unwrap_or(&[])
            .iter()
            .filter(|step| step["type"] == "llm")
            .find_map(|step| step["note"].as_str());
        let mut state = json!({"runs":job.repeats,"selected":llm_count,"split":llm_count>0&&llm_count<job.repeats});
        if let Some(note) = step_notes {
            state["note"] = json!(note);
        }
        state
    } else {
        Value::Null
    };
    let mut funnel = json!({"candidates":candidates.len(),"embedding":embedding,"llm":associated,"collect":collect});
    let parts = items(&actual["asked"])
        .iter()
        .skip(1)
        .map(|part| {
            json!({"asked":part["asked"],
        "selected":items(&part["selected"]).iter().any(|item|*item==name),"embedding":null})
        })
        .collect::<Vec<_>>();
    if !parts.is_empty() {
        funnel["parts"] = json!(parts);
    }
    if !llm && job.snapshot["split"]["method"] == "llm" {
        funnel["partsSkipped"] = json!("llm-split");
    }
    let mut row = json!({"query":query_summary(query),"group":group,"router":job.snapshot["router"]["name"],"funnel":funnel,
        "selected":!undecided&&selected,"correct":!undecided&&(selected==(query["expect"]=="select")),"selectedOthers":selected_others});
    if undecided {
        row["undecided"] = json!("llm-required");
    }
    Ok(row)
}

fn metrics(rows: &[Value], baseline: Option<&[Value]>) -> Value {
    let compute = |purpose: Option<&str>| {
        let outcomes: Vec<_> = rows
            .iter()
            .enumerate()
            .filter(|(index, row)| {
                purpose.is_none_or(|p| row["query"]["purpose"] == p)
                    && row.get("undecided").is_none()
                    && baseline.is_none_or(|base| base[*index].get("undecided").is_none())
            })
            .collect();
        let select: Vec<_> = outcomes
            .iter()
            .filter(|(_, row)| row["query"]["expect"] == "select")
            .collect();
        let metric = |condition: fn(&Value) -> bool, match_test: fn(&Value) -> bool| {
            let relevant: Vec<_> = outcomes.iter().filter(|(_, row)| condition(row)).collect();
            (!relevant.is_empty()).then(|| {
                relevant.iter().filter(|(_, row)| match_test(row)).count() as f64
                    / relevant.len() as f64
            })
        };
        let mut stolen = Vec::new();
        if let Some(baseline) = baseline {
            for (index, row) in &outcomes {
                for lost in items(&baseline[*index]["selectedOthers"]) {
                    if !items(&row["selectedOthers"]).contains(lost) {
                        stolen.push(json!({"query":row["query"]["text"],"from":lost}));
                    }
                }
            }
        }
        json!({"queries":outcomes.len(),"positiveSelectRate":metric(|row|row["query"]["expect"]=="select",|row|row["selected"]==true),
            "neighborFalseRate":metric(|row|row["query"]["kind"]=="neighbor",|row|row["selected"]==true),
            "unrelatedFalseRate":metric(|row|row["query"]["expect"]=="avoid"&&row["query"]["kind"]!="neighbor",|row|row["selected"]==true),
            "materialReachRate":metric(|row|row["selected"]==true&&!row["funnel"]["collect"].is_null(),|row|row["funnel"]["collect"]["materials"].as_u64().unwrap_or(0)>0),
            "stolen":stolen,"generatedOnly":!select.is_empty()&&select.iter().all(|(_,row)|row["query"]["kind"]=="positive"),
            "undecided":rows.iter().filter(|row|purpose.is_none_or(|p|row["query"]["purpose"]==p)&&row.get("undecided").is_some()).count()})
    };
    json!({"all":compute(None),"tune":compute(Some("tune")),"verify":compute(Some("verify"))})
}

fn query_summary(query: &Value) -> Value {
    let mut result = json!({"text":query["text"],"kind":query["kind"],"purpose":query["purpose"],"expect":query["expect"]});
    if let Some(id) = integer(&query["id"]) {
        result["id"] = json!(id);
    }
    result
}

fn fingerprint(config: &Value) -> String {
    let frame = json!({"researchers":config["researchers"],"groups":config["groups"],"routers":config["routers"],
        "routing":config["routing"],"embedding":config["ai"]["embedding"]["model"],"chat":config["ai"]["chat"]["model"]});
    format!("{:x}", Sha256::digest(frame.to_string()))
}

fn with_stale(mut check: Value, fingerprint: &str) -> Value {
    check["stale"] = json!(check["snapshot"]["fingerprint"] != fingerprint);
    if let Some(fields) = check.as_object_mut() {
        fields.remove("request");
    }
    check
}

fn job_hash(job: &Job) -> &str {
    job.snapshot["fingerprint"].as_str().unwrap_or_default()
}
