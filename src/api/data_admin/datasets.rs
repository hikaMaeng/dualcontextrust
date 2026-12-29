mod build;

use super::{connection, sources, DataError, DataResult};
use crate::{
    domain::workspace::{self, Store},
    infra::database::Database,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::Arc, time::Instant};

pub(super) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/datasets", get(list).post(create))
        .route("/datasets/probe", post(probe))
        .route(
            "/datasets/{id}",
            get(get_dataset).put(update).delete(remove),
        )
        .route("/datasets/{id}/builds", get(list_builds).post(start_build))
        .route("/datasets/{id}/builds/{build}", get(get_build))
        .route("/datasets/{id}/builds/{build}/cancel", post(cancel_build))
        .route("/datasets/{id}/search", post(search))
}

pub(super) fn start_worker(database: Arc<Database>) {
    build::start_worker(database);
}

struct DatasetInput {
    name: String,
    description: String,
    source: Value,
    mapping: Option<Value>,
    chunking: Value,
    embedding: Value,
    limits: Value,
    license: Option<String>,
}

impl DatasetInput {
    fn parse(value: Value) -> DataResult<Self> {
        let name = value["name"].as_str().unwrap_or("").trim();
        let description = value["description"].as_str().unwrap_or("");
        if name.is_empty() || name.chars().count() > 200 || description.chars().count() > 4000 {
            return Err(DataError::bad("Invalid dataset name or description"));
        }
        sources::validate_source(&value["source"], false)?;
        let chunking = &value["chunking"];
        let max = chunking["maxTokens"].as_u64().unwrap_or(0);
        if !matches!(
            chunking["method"].as_str(),
            Some("none" | "token" | "recursive" | "markdown" | "semantic")
        ) || !(16..=32768).contains(&max)
            || chunking["overlapTokens"]
                .as_u64()
                .is_none_or(|overlap| overlap >= max)
            || chunking["minTokens"].as_u64().is_none_or(|min| min > max)
        {
            return Err(DataError::bad("Invalid dataset chunking options"));
        }
        let mapping = (!value["mapping"].is_null()).then(|| value["mapping"].clone());
        if mapping.as_ref().is_some_and(|mapping| {
            ["title", "body", "embedText", "sourceId"]
                .iter()
                .any(|key| mapping[*key].as_str().is_none_or(|s| s.len() > 8000))
        }) {
            return Err(DataError::bad("Invalid dataset field mapping"));
        }
        if !value["embedding"].is_object() {
            return Err(DataError::bad("Invalid dataset embedding options"));
        }
        let mut embedding = value["embedding"].clone();
        embedding["model"] = json!(embedding["model"].as_str().unwrap_or("").trim());
        for key in ["documentPrefix", "queryPrefix"] {
            let prefix = embedding[key].as_str().unwrap_or_default();
            if prefix.len() > 5000 {
                return Err(DataError::bad("Invalid embedding prefix"));
            }
            embedding[key] = json!(prefix);
        }
        if value["source"]["kind"] != "table" {
            check_dimensions(&embedding)?;
        }
        let mut limits = default_limits();
        for key in ["maxFileBytes", "maxChunks", "maxFolderFiles"] {
            if !value["limits"][key].is_null() {
                limits[key] = json!(value["limits"][key]
                    .as_u64()
                    .filter(|max| *max > 0)
                    .ok_or_else(|| DataError::bad("Invalid dataset size limits"))?);
            }
        }
        let license = value["license"]
            .as_str()
            .filter(|s| s.chars().count() <= 200)
            .map(str::to_owned);
        Ok(Self {
            name: name.into(),
            description: description.into(),
            source: value["source"].clone(),
            mapping,
            chunking: value["chunking"].clone(),
            embedding,
            limits,
            license,
        })
    }
}

fn default_limits() -> Value {
    json!({"maxFileBytes":100*1024*1024,"maxChunks":200_000,"maxFolderFiles":20_000})
}

fn check_dimensions(embedding: &Value) -> DataResult<(i32, Option<i32>)> {
    let dimensions = embedding["dimensions"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .filter(|n| (1..=16000).contains(n))
        .ok_or_else(|| DataError::bad("Measure the original embedding dimensions"))?;
    let reduced = embedding["mrlDimensions"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok());
    if reduced.is_some_and(|n| !(1..=dimensions.min(2000)).contains(&n))
        || (!embedding["mrlDimensions"].is_null() && reduced.is_none())
        || (dimensions > 2000 && reduced.is_none())
    {
        return Err(DataError::bad(
            "Invalid MRL dimensions for the embedding model",
        ));
    }
    Ok((dimensions, reduced))
}

async fn list(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
) -> DataResult<Json<Vec<Value>>> {
    let db = connection(&db, &project).await?;
    Ok(Json(dataset_rows(&db, None).await?))
}

async fn get_dataset(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> DataResult<Json<Value>> {
    let db = connection(&db, &project).await?;
    Ok(Json(dataset(&db, id).await?))
}

async fn create(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(input): Json<Value>,
) -> DataResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::CREATED,
        Json(save(&db, &project, None, input).await?),
    ))
}

async fn update(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    Json(input): Json<Value>,
) -> DataResult<Json<Value>> {
    Ok(Json(save(&db, &project, Some(id), input).await?))
}

async fn save(
    database: &Database,
    project: &str,
    id: Option<i32>,
    input: Value,
) -> DataResult<Value> {
    let mut input = DatasetInput::parse(input)?;
    let mut db = connection(database, project).await?;
    if input.source["kind"] == "table" {
        let table = input.source["table"].as_str().unwrap_or_default();
        let shape = sources::table_shape(&db, table)
            .await?
            .ok_or_else(|| DataError::bad("Table does not have the fixed vector-column shape"))?;
        input.embedding["dimensions"] = shape["dimensions"].clone();
        input.embedding["mrlDimensions"] = shape["mrlDimensions"].clone();
    }
    let tx = db.transaction().await?;
    tx.query_one("SELECT pg_advisory_xact_lock(266804)", &[])
        .await?;
    if input.source["kind"] == "upload" {
        let upload = input.source["uploadId"].as_str().unwrap_or_default();
        let files: Vec<String> = super::hf::array(&input.source["files"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let count = tx
            .query_one(
                "SELECT count(*) FROM dc_dataset_uploads WHERE upload_id=$1 AND filename=ANY($2)",
                &[&upload, &files],
            )
            .await?
            .get::<_, i64>(0);
        if count as usize != files.len() {
            return Err(DataError::bad(
                "One or more uploaded files are no longer available",
            ));
        }
    }
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] = [
        &input.name,
        &input.description,
        &input.source,
        &input.mapping,
        &input.chunking,
        &input.embedding,
        &input.limits,
        &input.license,
    ];
    let row = if let Some(id) = id {
        let mut args = args.to_vec();
        args.push(&id);
        tx.query_opt("UPDATE datasets SET name=$1,description=$2,source=$3,mapping=$4,chunking=$5,embedding=$6,limits=$7,license=$8,updated_at=now() WHERE id=$9 RETURNING id",&args).await?
            .ok_or_else(||DataError::missing("dataset not found"))?
    } else {
        tx.query_one("INSERT INTO datasets (name,description,source,mapping,chunking,embedding,limits,license) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",&args).await?
    };
    let id = row.get(0);
    tx.commit().await?;
    dataset(&db, id).await
}

async fn remove(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> DataResult<StatusCode> {
    let mut db = connection(&db, &project).await?;
    let tx = db.transaction().await?;
    tx.query_one("SELECT pg_advisory_xact_lock(266804)", &[])
        .await?;
    let Some(row) = tx
        .query_opt("SELECT source FROM datasets WHERE id=$1 FOR UPDATE", &[&id])
        .await?
    else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let used = tx.query_one(USED_BY, &[&id]).await?.get::<_, Value>(0);
    if used.as_array().is_some_and(|list| !list.is_empty()) {
        return Err(DataError(
            StatusCode::CONFLICT,
            json!({"error":"dataset is used by researchers","usedBy":used}),
        ));
    }
    if tx
        .query_one("SELECT dc_dataset_run_in_use($1,NULL)", &[&id])
        .await?
        .get::<_, bool>(0)
    {
        return Err(DataError::conflict(
            "An active context run is using this dataset",
        ));
    }
    let source: Value = row.get(0);
    tx.execute(
        "UPDATE datasets SET active_build_id=NULL,previous_build_id=NULL WHERE id=$1",
        &[&id],
    )
    .await?;
    for build in tx
        .query(
            "SELECT id FROM dataset_builds WHERE dataset_id=$1 AND table_name IS NOT NULL",
            &[&id],
        )
        .await?
    {
        let build_id: i32 = build.get(0);
        tx.query_one("SELECT dc_remove_dataset_table($1,$2)", &[&id, &build_id])
            .await?;
    }
    tx.execute("DELETE FROM datasets WHERE id=$1", &[&id])
        .await?;
    if source["kind"] == "upload" {
        if let Some(upload) = source["uploadId"].as_str() {
            tx.execute("DELETE FROM dc_dataset_uploads u WHERE upload_id=$1 AND NOT EXISTS
                (SELECT 1 FROM datasets WHERE source->>'kind'='upload' AND source->>'uploadId'=u.upload_id)",&[&upload]).await?;
        }
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

const USED_BY: &str = "SELECT coalesce(jsonb_agg(jsonb_build_object('id',r->'id','name',r->'name') ORDER BY r->>'name'),'[]')
    FROM dc_workspace w CROSS JOIN LATERAL jsonb_array_elements(coalesce(w.config->'researchers','[]')) r
    WHERE w.id=1 AND r->>'type' IN ('pgvector','hybrid') AND r->'config'->'datasetId'=to_jsonb($1::integer)";

async fn dataset(db: &deadpool_postgres::Client, id: i32) -> DataResult<Value> {
    dataset_rows(db, Some(id))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| DataError::missing("dataset not found"))
}

async fn dataset_rows(db: &deadpool_postgres::Client, id: Option<i32>) -> DataResult<Vec<Value>> {
    let rows=db.query("SELECT to_jsonb(d), to_jsonb(latest), active.id IS NOT NULL,
          EXISTS (SELECT 1 FROM dataset_builds b WHERE b.dataset_id=d.id AND b.status NOT IN ('ready','failed','cancelled')),
          (SELECT coalesce(jsonb_agg(jsonb_build_object('id',r->'id','name',r->'name') ORDER BY r->>'name'),'[]')
           FROM dc_workspace w CROSS JOIN LATERAL jsonb_array_elements(coalesce(w.config->'researchers','[]')) r
           WHERE w.id=1 AND r->>'type' IN ('pgvector','hybrid') AND r->'config'->'datasetId'=to_jsonb(d.id))
          FROM datasets d LEFT JOIN LATERAL(SELECT * FROM dataset_builds b WHERE b.dataset_id=d.id ORDER BY id DESC LIMIT 1) latest ON true
          LEFT JOIN dataset_builds active ON active.id = d.active_build_id AND active.status='ready'
          WHERE $1::integer IS NULL OR d.id=$1 ORDER BY d.id",&[&id]).await?;
    let mut result = vec![];
    for row in rows {
        let data: Value = row.get(0);
        let latest: Option<Value> = row.get(1);
        let ready: bool = row.get(2);
        let open: bool = row.get(3);
        let status = if ready {
            "ready"
        } else if open {
            "building"
        } else if latest.as_ref().is_some_and(|row| row["status"] == "failed") {
            "failed"
        } else {
            "empty"
        };
        let mut limits = default_limits();
        if let Some(saved) = data["limits"].as_object() {
            for (key, value) in saved {
                limits[key] = value.clone();
            }
        }
        result.push(json!({
            "id":data["id"],"name":data["name"],"description":data["description"],"source":data["source"],
            "mapping":data["mapping"],"chunking":data["chunking"],"embedding":data["embedding"],"limits":limits,
            "license":data["license"],"activeBuildId":data["active_build_id"],"previousBuildId":data["previous_build_id"],
            "latestBuild":latest.map(|build|view_build(&build)),"readiness":status,"usedBy":row.get::<_,Value>(4),
            "createdAt":data["created_at"],"updatedAt":data["updated_at"],
        }));
    }
    Ok(result)
}

fn view_build(build: &Value) -> Value {
    json!({
        "id":build["id"],"datasetId":build["dataset_id"],"status":build["status"],
        "counts":{"documentsRead":build["documents_read"],"chunksMade":build["chunks_made"],
          "vectorsStored":build["vectors_stored"],"vectorsCopied":build["vectors_copied"],"documentsSkipped":build["documents_skipped"]},
        "expectedDocuments":build["expected_documents"],"error":build["error"],"errorCode":build["error_code"],
        "usage":build["usage"],"snapshot":build["snapshot"],"revision":build["revision"],"table":build["table_name"],
        "createdAt":build["created_at"],"startedAt":build["started_at"],"finishedAt":build["finished_at"],
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    model: String,
    document_prefix: Option<String>,
}

async fn probe(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(input): Json<Probe>,
) -> DataResult<Json<Value>> {
    let settings = db.settings(&project).await?;
    let model = if input.model.trim().is_empty() {
        &settings.config.ai.embedding.model
    } else {
        input.model.trim()
    };
    if model.is_empty() || model.len() > 300 {
        return Err(DataError::bad("Embedding model not configured"));
    }
    let model_client = workspace::models(&*db, &project, &settings.config.ai).await?;
    let started = Instant::now();
    let text = format!(
        "{}Dimension probe",
        input.document_prefix.as_deref().unwrap_or("")
    );
    let vectors = model_client.embed(&[text], Some(model)).await?;
    Ok(Json(
        json!({"model":model,"dimensions":vectors[0].len(),"ms":started.elapsed().as_millis()}),
    ))
}

#[derive(Deserialize)]
struct BuildList {
    limit: Option<i64>,
}

async fn list_builds(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    Query(input): Query<BuildList>,
) -> DataResult<Json<Vec<Value>>> {
    let db = connection(&db, &project).await?;
    ensure_dataset(&db, id).await?;
    let rows=db.query("SELECT to_jsonb(b) FROM dataset_builds b WHERE dataset_id=$1 ORDER BY id DESC LIMIT $2",
        &[&id,&input.limit.unwrap_or(20).clamp(1,200)]).await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| view_build(&row.get(0)))
            .collect(),
    ))
}

async fn ensure_dataset(db: &deadpool_postgres::Client, id: i32) -> DataResult<()> {
    db.query_opt("SELECT id FROM datasets WHERE id=$1", &[&id])
        .await?
        .ok_or_else(|| DataError::missing("dataset not found"))?;
    Ok(())
}

async fn get_build(
    State(db): State<Arc<Database>>,
    Path((project, id, build)): Path<(String, i32, i32)>,
) -> DataResult<Json<Value>> {
    let db = connection(&db, &project).await?;
    let build = db
        .query_opt(
            "SELECT to_jsonb(b) FROM dataset_builds b WHERE dataset_id=$1 AND id=$2",
            &[&id, &build],
        )
        .await?
        .ok_or_else(|| DataError::missing("build not found"))?;
    Ok(Json(view_build(&build.get(0))))
}

#[derive(Deserialize, Default)]
struct BuildInput {
    resync: Option<bool>,
}

async fn start_build(
    State(database): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    input: Option<Json<BuildInput>>,
) -> DataResult<(StatusCode, Json<Value>)> {
    let db = connection(&database, &project).await?;
    let resync = input
        .map(|input| input.0)
        .unwrap_or_default()
        .resync
        .unwrap_or(false);
    let row=db.query_opt("INSERT INTO dataset_builds (dataset_id,status,snapshot,dc_native,dc_resync)
        SELECT id,'queued',jsonb_build_object('source',source,'mapping',mapping,'chunking',chunking,
        'embedding',embedding,'limits',limits,'tokenizer',CASE WHEN chunking#>>'{tokenizer,kind}'='huggingface'
        THEN concat('huggingface:',trim(chunking#>>'{tokenizer,model}')) ELSE 'Qwen3.5 BPE' END),true,$2
        FROM datasets WHERE id=$1 RETURNING to_jsonb(dataset_builds)",&[&id,&resync]).await?
        .ok_or_else(||DataError::missing("dataset not found"))?;
    database.dataset_queued.notify_one();
    Ok((StatusCode::ACCEPTED, Json(view_build(&row.get(0)))))
}

async fn cancel_build(
    State(db): State<Arc<Database>>,
    Path((project, id, build)): Path<(String, i32, i32)>,
) -> DataResult<(StatusCode, Json<Value>)> {
    let mut db = connection(&db, &project).await?;
    let tx = db.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT status FROM dataset_builds WHERE dataset_id=$1 AND id=$2 FOR UPDATE",
            &[&id, &build],
        )
        .await?
        .ok_or_else(|| DataError::missing("build not found"))?;
    let status: String = row.get(0);
    if matches!(status.as_str(), "ready" | "failed" | "cancelled") {
        return Err(DataError::conflict(format!("build already {status}")));
    }
    tx.execute("UPDATE dataset_builds SET status='cancelled',cancel_requested=true,finished_at=now() WHERE id=$1",&[&build]).await?;
    tx.query_one("SELECT dc_remove_dataset_table($1,$2)", &[&id, &build])
        .await?;
    let row = tx
        .query_one(
            "SELECT to_jsonb(b) FROM dataset_builds b WHERE id=$1",
            &[&build],
        )
        .await?;
    tx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(view_build(&row.get(0)))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Search {
    query: String,
    top_k: Option<i64>,
    per_doc: Option<usize>,
    min_score: Option<f64>,
    identifier_search: Option<bool>,
}

async fn search(
    State(database): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    Json(search): Json<Search>,
) -> DataResult<Json<Value>> {
    let db = connection(&database, &project).await?;
    ensure_dataset(&db, id).await?;
    let query = search.query.trim();
    if query.is_empty()
        || query.chars().count() > 4000
        || search.top_k.is_some_and(|n| !(1..=50).contains(&n))
        || search.per_doc.is_some_and(|n| !(1..=50).contains(&n))
        || search.min_score.is_some_and(|n| !(0.0..=1.0).contains(&n))
    {
        return Err(DataError::bad("Invalid search query or options"));
    }
    drop(db);
    let settings = database.settings(&project).await?;
    let model_client = workspace::models(&*database, &project, &settings.config.ai).await?;
    let options = json!({"topK":search.top_k,"perDoc":search.per_doc,"minScore":search.min_score,
        "identifierSearch":search.identifier_search});
    let started = Instant::now();
    let mut result = database
        .dataset_search(&project, id, query, &options, &model_client)
        .await?;
    if result.model.is_none() && !settings.config.ai.embedding.model.is_empty() {
        result.model = Some(settings.config.ai.embedding.model);
    }
    let mut result = serde_json::to_value(result).map_err(DataError::db)?;
    result["ms"] = json!(started.elapsed().as_millis());
    Ok(Json(result))
}

fn table_name(name: &str) -> bool {
    name.len() <= 63
        && !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn literal(vector: &[f64]) -> String {
    let values: Vec<String> = vector.iter().map(f64::to_string).collect();
    format!("[{}]", values.join(","))
}
