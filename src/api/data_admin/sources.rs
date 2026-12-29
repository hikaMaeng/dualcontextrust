mod documents;
mod tokenizer;

use super::{connection, hf, DataError, DataResult};
use crate::{
    domain::workspace::{self, Store},
    infra::database::Database,
};
use axum::{
    body::{to_bytes, Body},
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Component, Path as FsPath, PathBuf},
    sync::Arc,
};

use documents::{chunk, guess_mapping, map_rows, parse_file};
pub(super) use documents::{Chunk, Document, PreviewMetrics};
pub(super) use tokenizer::TokenCounter;

const FILE_LIMIT: usize = 100 * 1024 * 1024;
const MAX_SOURCE_MEMORY: usize = 384 * 1024 * 1024;

// Reserve worst-case bytes before polling a body, including chunked requests.
static UPLOADS: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(MAX_SOURCE_MEMORY / FILE_LIMIT);
static CONVERTERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

fn cleanup_due(project: &str) -> bool {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex},
        time::Instant,
    };
    static LAST: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);
    let mut last = LAST.lock().unwrap();
    last.retain(|_, when| when.elapsed().as_secs() < 600);
    if last.contains_key(project) {
        return false;
    }
    last.insert(project.to_owned(), Instant::now());
    true
}

pub(super) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/dataset-folders", get(folders))
        .route("/dataset-tables", get(tables))
        .route("/datasets/preview", post(preview))
        .route("/dataset-uploads", put(upload))
        .route("/dataset-uploads/{upload}", delete(delete_upload))
        .route(
            "/dataset-uploads/{upload}/files/{file}",
            delete(delete_upload_file),
        )
}

#[derive(Deserialize)]
struct UploadQuery {
    name: String,
    #[serde(rename = "uploadId")]
    upload_id: Option<String>,
}

async fn upload(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> DataResult<(StatusCode, Json<Value>)> {
    if query.name.trim().is_empty() {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "invalid-name",
            "Upload name is required",
        ));
    }
    let retry = query.upload_id.filter(|id| !id.is_empty());
    let existing = retry.is_some();
    let id = retry.unwrap_or_else(|| uuid::Uuid::now_v7().simple().to_string());
    if !upload_id(&id) {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "invalid-upload",
            "Invalid upload ID",
        ));
    }
    let original = query.name.chars().take(500).collect::<String>();
    let name = clean_name(&query.name);
    let format = format_of(&name).ok_or_else(|| {
        source_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported-format",
            "Unsupported file format",
        )
    })?;
    let _permit = UPLOADS.try_acquire().map_err(|_| {
        source_error(
            StatusCode::TOO_MANY_REQUESTS,
            "upload-busy",
            "Upload capacity exhausted",
        )
    })?;
    let body = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        to_bytes(body, FILE_LIMIT),
    )
    .await
    .map_err(|_| {
        source_error(
            StatusCode::REQUEST_TIMEOUT,
            "upload-timeout",
            "Upload timed out",
        )
    })?
    .map_err(|_| {
        source_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid-upload",
            "Invalid or oversized upload",
        )
    })?;
    let (body, hash) = tokio::task::spawn_blocking(move || {
        let hash = sha(&body);
        (body, hash)
    })
    .await
    .map_err(DataError::db)?;
    let bytes = body.as_ref();
    let mut db = connection(&database, &project).await?;
    let transaction = db.transaction().await?;
    transaction
        .query_one("SELECT pg_advisory_xact_lock(266804)", &[])
        .await?;
    if cleanup_due(&project) {
        transaction.execute("DELETE FROM dc_dataset_uploads u WHERE upload_id IN (
        SELECT upload_id FROM dc_dataset_uploads GROUP BY upload_id HAVING max(updated_at)<now()-interval '24 hours'
    ) AND NOT EXISTS (SELECT 1 FROM datasets WHERE source->>'kind'='upload' AND source->>'uploadId'=u.upload_id)",&[]).await?;
    }
    if existing
        && transaction
            .query_opt(
                "SELECT 1 FROM dc_dataset_uploads WHERE upload_id=$1 LIMIT 1",
                &[&id],
            )
            .await?
            .is_none()
    {
        return Err(source_error(
            StatusCode::NOT_FOUND,
            "not-found",
            "Upload does not exist",
        ));
    }
    let count = transaction
        .query_one(
            "SELECT count(*) FROM dc_dataset_uploads WHERE upload_id=$1 AND filename<>$2",
            &[&id, &name],
        )
        .await?
        .get::<_, i64>(0);
    if count >= 2000 {
        return Err(source_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too-many-files",
            "Upload contains too many files",
        ));
    }
    transaction
        .execute(
            "INSERT INTO dc_dataset_uploads (upload_id,filename,original_name,format,sha256,bytes)
        VALUES ($1,$2,$3,$4,$5,$6)
        ON CONFLICT (upload_id,filename) DO UPDATE SET original_name=excluded.original_name,
         format=excluded.format,sha256=excluded.sha256,bytes=excluded.bytes,updated_at=now()",
            &[&id, &name, &original, &format, &hash, &bytes],
        )
        .await?;
    transaction.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(
            json!({"uploadId":id,"file":{"name":name,"originalName":original,"size":body.len(),"sha256":hash,"format":format}}),
        ),
    ))
}

async fn delete_upload(
    State(database): State<Arc<Database>>,
    Path((project, id)): Path<(String, String)>,
) -> DataResult<StatusCode> {
    remove_upload(&database, &project, &id, None).await
}

async fn delete_upload_file(
    State(database): State<Arc<Database>>,
    Path((project, id, name)): Path<(String, String, String)>,
) -> DataResult<StatusCode> {
    if name != clean_name(&name) {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "invalid-name",
            "Invalid filename",
        ));
    }
    remove_upload(&database, &project, &id, Some(&name)).await
}

async fn remove_upload(
    database: &Database,
    project: &str,
    id: &str,
    name: Option<&str>,
) -> DataResult<StatusCode> {
    if !upload_id(id) {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "invalid-upload",
            "Invalid upload ID",
        ));
    }
    let mut db = connection(database, project).await?;
    let transaction = db.transaction().await?;
    transaction
        .query_one("SELECT pg_advisory_xact_lock(266804)", &[])
        .await?;
    let used: Value = transaction
        .query_one(
            "SELECT coalesce(jsonb_agg(jsonb_build_object('id',id,'name',name) ORDER BY id),'[]')
        FROM datasets WHERE source->>'kind'='upload' AND source->>'uploadId'=$1",
            &[&id],
        )
        .await?
        .get(0);
    if used.as_array().is_some_and(|entries| !entries.is_empty()) {
        return Err(DataError(
            StatusCode::CONFLICT,
            json!({"code":"upload-in-use","error":"A dataset references this upload","usedBy":used}),
        ));
    }
    transaction.execute("DELETE FROM dc_dataset_uploads WHERE upload_id=$1 AND ($2::text IS NULL OR filename=$2)", &[&id,&name]).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct FolderQuery {
    path: Option<String>,
}

async fn folders(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<FolderQuery>,
) -> DataResult<Json<Value>> {
    database.pool(&project)?;
    let path = query.path.unwrap_or_default();
    if path.is_empty() {
        let entries = if source_root(&project).is_ok() {
            vec![json!({"name":"workspace","path":"workspace","kind":"dir"})]
        } else {
            vec![]
        };
        return Ok(Json(json!({"path":"","entries":entries,"truncated":false})));
    }
    let root = source_root(&project)?;
    let folder = bounded_folder(&root, &path)?;
    let mut entries = vec![];
    for entry in read_dir(&folder)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if hidden_entry(&name) {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path()).map_err(file_error)?;
        if metadata.is_symlink() {
            continue;
        }
        let relative = format!("{}/{}", path.trim_end_matches('/'), name);
        if metadata.is_dir() {
            entries.push((
                0,
                name.clone(),
                json!({"name":name,"path":relative,"kind":"dir"}),
            ));
        } else if metadata.is_file() {
            entries.push((1, name.clone(), json!({"name":name,"path":relative,"kind":"file","size":metadata.len(),"format":format_of(&name)})));
        }
    }
    entries.sort_by(|left, right| (&left.0, &left.1).cmp(&(&right.0, &right.1)));
    let truncated = entries.len() > 1000;
    let entries: Vec<Value> = entries
        .into_iter()
        .take(1000)
        .map(|(_, _, row)| row)
        .collect();
    Ok(Json(
        json!({"path":path,"entries":entries,"truncated":truncated}),
    ))
}

async fn tables(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> DataResult<Json<Vec<Value>>> {
    let db = connection(&database, &project).await?;
    let names = db
        .query(
            "SELECT table_name FROM dc_legacy_sources ORDER BY table_name",
            &[],
        )
        .await?;
    let mut result = Vec::new();
    for row in names {
        let name: String = row.get(0);
        if safe_source_table(&name) {
            if let Some(info) = table_shape(&db, &name).await? {
                result.push(info);
            }
        }
    }
    Ok(Json(result))
}

pub(super) async fn table_shape(
    db: &deadpool_postgres::Client,
    name: &str,
) -> DataResult<Option<Value>> {
    if !safe_source_table(name) {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "not-fixed-shape",
            "Invalid source table",
        ));
    }
    if db
        .query_opt(
            "SELECT 1 FROM dc_legacy_sources WHERE table_name=$1",
            &[&name],
        )
        .await?
        .is_none()
    {
        return Ok(None);
    }
    let columns = db.query(
        "SELECT a.attname::text,t.typname::text,a.atttypmod FROM pg_attribute a JOIN pg_type t ON t.oid=a.atttypid
        WHERE a.attrelid=to_regclass($1) AND a.attnum>0 AND NOT a.attisdropped",
        &[&format!("public.\"{name}\"")],
    ).await?;
    let find = |key: &str| columns.iter().find(|row| row.get::<_, String>(0) == key);
    let required = ["id", "source_id", "title", "body"]
        .iter()
        .all(|name| find(name).is_some());
    let dim = |column| {
        find(column)
            .filter(|row| row.get::<_, String>(1) == "vector")
            .map(|row| row.get::<_, i32>(2))
            .filter(|dim| *dim > 0)
    };
    let Some(dimensions) = dim("embedding").filter(|_| required) else {
        return Ok(None);
    };
    let rows = db
        .query_one(&format!("SELECT count(*) FROM public.\"{name}\""), &[])
        .await?
        .get::<_, i64>(0);
    Ok(Some(
        json!({"table":name,"rows":rows,"dimensions":dimensions,"mrlDimensions":dim("embedding_mrl")}),
    ))
}

#[derive(Deserialize)]
struct PreviewInput {
    source: Value,
    mapping: Option<Value>,
    chunking: Option<Value>,
    embedding: Option<Value>,
    limit: Option<usize>,
}

async fn preview(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(input): Json<PreviewInput>,
) -> DataResult<Json<Value>> {
    let limit = input.limit.unwrap_or(20).clamp(1, 200);
    let mut source = load_source(
        &database,
        &project,
        &input.source,
        input.mapping.as_ref(),
        FILE_LIMIT,
        2000,
        limit,
        true,
    )
    .await?;
    let mut embedding = input.embedding.unwrap_or_else(|| json!({}));
    if embedding["model"].as_str().is_none_or(str::is_empty) {
        embedding["model"] = json!(database.settings(&project).await?.config.ai.embedding.model);
    }
    let mut metrics = None;
    let mut chunks = vec![];
    let mut tokenizer = None;
    let mut semantic = None;
    if let Some(options) = input.chunking {
        let counter = match TokenCounter::load(&database, &project, &options).await {
            Ok(counter) => counter,
            Err(error) => {
                source
                    .warnings
                    .push(json!({"code":"approximate-tokenizer","detail":error.1["error"]}));
                TokenCounter::Builtin
            }
        };
        let result = preview_chunks(
            &database,
            &project,
            &source.documents,
            &options,
            &embedding,
            &counter,
        )
        .await?;
        chunks = result.chunks;
        metrics = Some(result.metrics);
        let approximate = counter.approximate(embedding["model"].as_str().unwrap_or_default());
        tokenizer = Some(json!({"name":counter.name(),"approximate":approximate}));
        semantic = result.semantic;
        if result.semantic_failed {
            source.warnings.push(json!({"code":"semantic-failed"}));
        }
        if approximate
            && !source
                .warnings
                .iter()
                .any(|warning| warning["code"] == "approximate-tokenizer")
        {
            source
                .warnings
                .push(json!({"code":"approximate-tokenizer"}));
        }
        if let Some(stats) = metrics.as_ref() {
            if stats.oversized > 0 {
                source.warnings.push(json!({"code":"oversized-chunks"}));
            }
            if stats.split_sentences > 0 {
                source.warnings.push(json!({"code":"split-sentences"}));
            }
        }
    }
    let estimate = source.total_rows.or(source.total_files).and_then(|total| {
        (!source.documents.is_empty() && !chunks.is_empty())
            .then(|| total * chunks.len() / source.documents.len())
    });
    Ok(Json(json!({
        "tabular": !source.columns.is_empty(), "columns":source.columns, "rows":source.rows,
        "files":source.files, "totalFiles":source.total_files, "totalRows":source.total_rows,
        "suggestedMapping":source.suggested_mapping, "documents":source.documents, "chunks":chunks,
        "stats":metrics, "semantic":semantic, "tokenizer":tokenizer, "estimatedChunks":estimate, "warnings":source.warnings,
    })))
}

struct PreviewChunks {
    chunks: Vec<Chunk>,
    metrics: PreviewMetrics,
    semantic: Option<Value>,
    semantic_failed: bool,
}

pub(super) async fn chunk_for_build(
    document: &Document,
    options: &Value,
    embedding: &Value,
    counter: &TokenCounter,
    models: &workspace::Models,
    model: &str,
) -> DataResult<Vec<Chunk>> {
    if options["method"] == "semantic" {
        let sentences = documents::sentences(&document.embed_text);
        if (3..=128).contains(&sentences.len()) {
            let inputs = semantic_inputs(&sentences, options);
            let vectors = models.embed(&inputs, Some(model)).await.map_err(|error| {
                source_error(StatusCode::BAD_GATEWAY, "embedding", &error.to_string())
            })?;
            return budgeted_chunks(options, embedding, counter, |options| {
                documents::semantic_chunk(document, options, &sentences, &vectors, counter)
            });
        }
    }
    budgeted_chunks(options, embedding, counter, |options| {
        chunk(document, options, counter)
    })
}

fn semantic_inputs(sentences: &[String], options: &Value) -> Vec<String> {
    let window = options["semantic"]["windowSentences"]
        .as_u64()
        .unwrap_or(1)
        .min(3) as usize;
    (0..sentences.len())
        .map(|index| {
            sentences[index.saturating_sub(window)..=(index + window).min(sentences.len() - 1)]
                .join(" ")
        })
        .collect()
}

fn budgeted_chunks(
    options: &Value,
    embedding: &Value,
    counter: &TokenCounter,
    run: impl Fn(&Value) -> Vec<Chunk>,
) -> DataResult<Vec<Chunk>> {
    let prefix = embedding["documentPrefix"].as_str().unwrap_or_default();
    let max = options["maxTokens"]
        .as_u64()
        .unwrap_or(512)
        .clamp(1, 32_768) as usize;
    let limit = embedding["inputLimit"]
        .as_u64()
        .filter(|limit| *limit > 0)
        .map_or(max, |limit| max.min(limit as usize));
    if options["method"] == "none" {
        let chunks = run(options);
        counter.check()?;
        return Ok(chunks);
    }
    let mut reserved = counter.count(prefix);
    let mut options = options.clone();
    for _ in 0..=4 {
        let room = limit.saturating_sub(reserved);
        if room == 0 {
            break;
        }
        options["maxTokens"] = json!(room);
        let chunks = run(&options);
        let excess = chunks
            .iter()
            .map(|item| {
                counter
                    .count(&format!("{prefix}{}", item.text))
                    .saturating_sub(limit)
            })
            .max()
            .unwrap_or(0);
        counter.check()?;
        if excess == 0 {
            return Ok(chunks);
        }
        reserved += excess;
    }
    Err(source_error(
        StatusCode::BAD_REQUEST,
        "invalid-embedding",
        "Document prefix and chunks exceed the embedding input limit",
    ))
}

async fn preview_chunks(
    database: &Database,
    project: &str,
    docs: &[Document],
    options: &Value,
    embedding: &Value,
    counter: &TokenCounter,
) -> DataResult<PreviewChunks> {
    let mut units = vec![];
    let mut sampled = 0;
    let mut fallback = 0;
    let started = std::time::Instant::now();
    let models = if options["method"] == "semantic" {
        let settings = database.settings(project).await?;
        Some(workspace::models(database, project, &settings.config.ai).await?)
    } else {
        None
    };
    let model = embedding["model"]
        .as_str()
        .filter(|model| !model.is_empty());
    let mut vectors_count = 0;
    let mut calls = 0;
    let mut semantic_failed = false;
    for item in docs {
        if let Some(models) = models.as_ref() {
            let sentences = documents::sentences(&item.embed_text);
            if sampled < 5 && (3..=128).contains(&sentences.len()) {
                sampled += 1;
                calls += 1;
                let inputs = semantic_inputs(&sentences, options);
                if let Ok(vectors) = models.embed(&inputs, model).await {
                    vectors_count += sentences.len();
                    units.extend(budgeted_chunks(options, embedding, counter, |options| {
                        documents::semantic_chunk(item, options, &sentences, &vectors, counter)
                    })?);
                    continue;
                }
                semantic_failed = true;
            }
            fallback += 1;
        }
        units.extend(budgeted_chunks(options, embedding, counter, |options| {
            chunk(item, options, counter)
        })?);
    }
    let semantic = models.map(|_| json!({
        "sampledDocuments":sampled,"units":vectors_count,"embedInputs":vectors_count,"cachedInputs":0,"embedCalls":calls,
        "ms":started.elapsed().as_millis(),"estimatedInputs":null,"estimatedCalls":null,"fallbackDocuments":fallback,
    }));
    let metrics = PreviewMetrics::new(docs.len(), &units, options, embedding, counter);
    counter.check()?;
    Ok(PreviewChunks {
        chunks: units,
        metrics,
        semantic,
        semantic_failed,
    })
}

#[derive(Default)]
pub(super) struct SourceData {
    pub(super) documents: Vec<Document>,
    columns: Vec<String>,
    rows: Vec<Value>,
    row_paths: Vec<(String, usize)>,
    files: Vec<Value>,
    total_files: Option<usize>,
    total_rows: Option<usize>,
    suggested_mapping: Option<Value>,
    warnings: Vec<Value>,
    pub(super) revision: Value,
    pub(super) license: Option<String>,
    pub(super) skipped: usize,
}

pub(super) async fn load_source(
    database: &Database,
    project: &str,
    source: &Value,
    mapping: Option<&Value>,
    max_file_bytes: usize,
    max_files: usize,
    limit: usize,
    preview: bool,
) -> DataResult<SourceData> {
    validate_source(source, preview)?;
    let mut out = SourceData::default();
    match source["kind"].as_str() {
        Some("table") => {
            let table = source["table"].as_str().unwrap_or_default();
            let db = connection(database, project).await?;
            let info = table_shape(&db, table).await?.ok_or_else(|| {
                source_error(
                    StatusCode::NOT_FOUND,
                    "not-fixed-shape",
                    "Source table is not available",
                )
            })?;
            let sql = format!("SELECT to_jsonb(s) FROM (SELECT id,source_id,title,body FROM public.\"{table}\" ORDER BY id LIMIT $1) s");
            out.rows = db
                .query(&sql, &[&(limit as i64)])
                .await?
                .into_iter()
                .map(|row| row.get(0))
                .collect();
            out.row_paths = (0..out.rows.len())
                .map(|index| (table.to_owned(), index))
                .collect();
            out.total_rows = info["rows"].as_u64().map(|n| n as usize);
            out.revision = json!({"kind":"table","rows":out.total_rows});
        }
        Some("huggingface") => {
            let hf = hf::HfClient::new(database, project).await?;
            let repo = source["repo"].as_str().unwrap_or_default();
            let config = source["config"].as_str().unwrap_or("default");
            let split = source["split"].as_str().unwrap_or_default();
            let requested = source["revision"].as_str().filter(|s| !s.is_empty());
            let info = hf.repo_info(repo, requested).await?;
            let cap = source["maxRows"]
                .as_u64()
                .map_or(limit, |n| limit.min(n as usize));
            out.license = hf::license(&info).map(str::to_owned);
            if hf::gated(&info) {
                out.warnings.push(json!({"code":"gated-dataset"}));
            }
            let files = hf
                .dataset_files(repo, config, split, requested, &info)
                .await;
            let viewer = if preview && requested.is_none() {
                hf.rows(repo, config, split, 0, cap.min(100)).await.ok()
            } else {
                None
            };
            if let Some(page) = viewer {
                out.rows = hf::array(&page["rows"]).to_vec();
                let path = format!("{config}/{split}");
                out.row_paths = (0..out.rows.len())
                    .map(|index| (path.clone(), index))
                    .collect();
                let row_cap = source["maxRows"].as_u64().unwrap_or(u64::MAX);
                out.total_rows = page["total"]
                    .as_u64()
                    .map(|count| count.min(row_cap) as usize);
                if page["truncated"] == true {
                    out.warnings.push(json!({"code":"truncated-preview"}));
                }
                if let Ok(files) = files {
                    describe_hf_files(&mut out, &files);
                } else {
                    out.warnings.push(json!({"code":"no-parquet"}));
                }
            } else {
                let files = files?;
                describe_hf_files(&mut out, &files);
                if files.files.len() > max_files {
                    return Err(source_error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "too-many-files",
                        "Hugging Face dataset exceeds the file limit",
                    ));
                }
                let explicit_cap = source["maxRows"]
                    .as_u64()
                    .is_some_and(|rows| rows <= limit as u64);
                let mut processed = 0usize;
                for file in &files.files {
                    if out.rows.len() + out.documents.len() >= cap && (preview || explicit_cap) {
                        break;
                    }
                    let remaining = max_file_bytes.min(MAX_SOURCE_MEMORY.saturating_sub(processed));
                    if file.size > remaining || remaining == 0 {
                        return Err(source_error(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "too-large",
                            "A Hugging Face data file exceeds the build size limit",
                        ));
                    }
                    let permit = CONVERTERS.acquire().await.map_err(DataError::db)?;
                    let bytes = hf
                        .download(repo, &files.revision, &file.path, remaining)
                        .await?;
                    processed += bytes.len();
                    if let Some(format) = format_of(&file.path) {
                        out = parse_async(
                            permit,
                            out,
                            file.path.clone(),
                            format.into(),
                            bytes,
                            cap,
                            preview || explicit_cap,
                        )
                        .await?;
                    }
                }
                if !preview {
                    out.total_rows = Some(out.rows.len() + out.documents.len());
                }
            }
        }
        Some("upload") => {
            let db = connection(database, project).await?;
            let id = source["uploadId"].as_str().unwrap_or_default();
            let selected: Vec<&str> = hf::array(&source["files"])
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let entries = db
                .query(
                    "SELECT filename, format, octet_length(bytes),sha256 FROM dc_dataset_uploads
                WHERE upload_id=$1 ORDER BY filename",
                    &[&id],
                )
                .await?;
            drop(db);
            let mut processed = 0usize;
            let mut revision = vec![];
            if entries.is_empty() {
                return Err(source_error(
                    StatusCode::NOT_FOUND,
                    "not-found",
                    "Upload does not exist",
                ));
            }
            out.total_files = Some(if selected.is_empty() {
                entries.len()
            } else {
                selected.len()
            });
            for row in entries {
                let path: String = row.get(0);
                if !selected.is_empty() && !selected.contains(&path.as_str()) {
                    continue;
                }
                let format: String = row.get(1);
                let size: i32 = row.get(2);
                let hash: String = row.get(3);
                if out.files.len() < 1000 {
                    out.files
                        .push(json!({"path":path,"size":size,"format":format}));
                }
                revision.push(json!({"path":path,"size":size,"sha256":hash}));
                if size as usize > max_file_bytes
                    || processed.saturating_add(size as usize) > MAX_SOURCE_MEMORY
                {
                    out.skipped += 1;
                    out.warnings
                        .push(json!({"code":"file-too-large","detail":path}));
                    continue;
                }
                if out.rows.len() + out.documents.len() >= limit {
                    if preview {
                        break;
                    } else {
                        return Err(chunk_limit());
                    }
                }
                let permit = CONVERTERS.acquire().await.map_err(DataError::db)?;
                let bytes: Vec<u8> = connection(database, project).await?.query_one("SELECT bytes FROM dc_dataset_uploads WHERE upload_id=$1 AND filename=$2 AND sha256=$3", &[&id,&path,&hash]).await?.get(0);
                processed += bytes.len();
                out = parse_async(permit, out, path, format, bytes, limit, preview).await?;
            }
            out.revision = json!({"kind":"files","files":revision});
        }
        Some("folder") => {
            let root = source_root(project)?;
            let dir = bounded_folder(&root, source["path"].as_str().unwrap_or_default())?;
            let source = source.clone();
            let permit = CONVERTERS.acquire().await.map_err(DataError::db)?;
            out = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                folder_source(&dir, &source, max_file_bytes, max_files, limit, preview)
            })
            .await
            .map_err(DataError::db)??;
        }
        _ => return Err(DataError::bad("Invalid dataset source")),
    }
    if !out.rows.is_empty() {
        out.columns = documents::columns(&out.rows);
        let suggested = guess_mapping(&out.columns);
        let empty = Value::Null;
        let mapping = mapping
            .filter(|value| !value.is_null())
            .unwrap_or(if preview { &suggested } else { &empty });
        out.documents
            .extend(map_rows(&out.rows, &out.row_paths, mapping));
        out.suggested_mapping = Some(suggested);
    }
    if out.documents.is_empty() && !preview {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "no-documents",
            "The dataset contains no readable documents",
        ));
    }
    out.documents.truncate(limit);
    Ok(out)
}

fn describe_hf_files(out: &mut SourceData, files: &hf::DatasetFiles) {
    out.total_files = Some(files.files.len());
    out.files = files
        .files
        .iter()
        .take(1000)
        .map(|file| json!({"path":file.path,"size":file.size,"format":format_of(&file.path)}))
        .collect();
    out.revision = json!({"kind":"huggingface","sha":files.revision,"parquet":files.parquet,"files":files.files.iter().map(|file|&file.path).collect::<Vec<_>>()});
    if !files.parquet {
        out.warnings.push(json!({"code":"no-parquet"}));
    }
}

fn folder_source(
    dir: &FsPath,
    source: &Value,
    max_file_bytes: usize,
    max_files: usize,
    limit: usize,
    preview: bool,
) -> DataResult<SourceData> {
    let include: Vec<&str> = hf::array(&source["include"])
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    let exclude: Vec<&str> = hf::array(&source["exclude"])
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    let mut pending = vec![dir.to_path_buf()];
    let mut files = vec![];
    let mut scanned = 0usize;
    while let Some(folder) = pending.pop() {
        for entry in read_dir(&folder)? {
            scanned += 1;
            if scanned > 1_000_000 {
                return Err(source_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "too-many-files",
                    "Source folder is too large",
                ));
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if hidden_entry(&name) {
                continue;
            }
            let metadata = fs::symlink_metadata(&path).map_err(file_error)?;
            if metadata.is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let Some(format) = format_of(&relative) else {
                continue;
            };
            if !metadata.is_file()
                || exclude.iter().any(|p| glob(p, &relative))
                || (!include.is_empty() && !include.iter().any(|p| glob(p, &relative)))
            {
                continue;
            }
            files.push((path, relative, format, metadata.len()));
            if files.len() > max_files {
                return Err(source_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "too-many-files",
                    "Source folder exceeds the file limit",
                ));
            }
        }
    }
    files.sort_by(|left, right| left.1.cmp(&right.1));
    let mut out = SourceData {
        total_files: Some(files.len()),
        ..Default::default()
    };
    let mut processed = 0usize;
    let mut revision = vec![];
    for (path, relative, format, size) in files {
        if out.files.len() < 1000 {
            out.files
                .push(json!({"path":relative,"size":size,"format":format}));
        }
        if size as usize > max_file_bytes
            || processed.saturating_add(size as usize) > MAX_SOURCE_MEMORY
        {
            out.skipped += 1;
            out.warnings
                .push(json!({"code":"file-too-large","detail":relative}));
            continue;
        }
        if out.rows.len() + out.documents.len() >= limit {
            if preview {
                break;
            } else {
                return Err(chunk_limit());
            }
        }
        let actual = path.canonicalize().map_err(file_error)?;
        if actual != path || !actual.starts_with(dir) {
            return Err(source_error(
                StatusCode::FORBIDDEN,
                "outside-volume",
                "Source file is outside the workspace",
            ));
        }
        let bytes = fs::read(actual).map_err(file_error)?;
        processed += bytes.len();
        revision.push(json!({"path":relative,"size":bytes.len(),"sha256":sha(&bytes)}));
        parse_source_file(&mut out, &relative, format, &bytes, limit, preview)?;
    }
    out.revision = json!({"kind":"files","files":revision});
    Ok(out)
}

async fn parse_async(
    permit: tokio::sync::SemaphorePermit<'static>,
    mut out: SourceData,
    path: String,
    format: String,
    bytes: Vec<u8>,
    limit: usize,
    preview: bool,
) -> DataResult<SourceData> {
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        parse_source_file(&mut out, &path, &format, &bytes, limit, preview)?;
        Ok(out)
    })
    .await
    .map_err(DataError::db)?
}

fn parse_source_file(
    out: &mut SourceData,
    path: &str,
    format: &str,
    bytes: &[u8],
    limit: usize,
    preview: bool,
) -> DataResult<()> {
    let remaining = limit.saturating_sub(out.rows.len() + out.documents.len());
    match parse_file(path, format, bytes, remaining.saturating_add(1)) {
        Ok((rows, documents)) => {
            if rows.len() + documents.len() > remaining && !preview {
                return Err(chunk_limit());
            }
            out.row_paths
                .extend((0..rows.len().min(remaining)).map(|index| (path.to_owned(), index)));
            out.rows.extend(rows.into_iter().take(remaining));
            out.documents.extend(documents.into_iter().take(remaining));
        }
        Err("document converter timeout") => {
            return Err(source_error(
                StatusCode::GATEWAY_TIMEOUT,
                "converter-timeout",
                "Document converter timed out",
            ));
        }
        Err(_) => {
            out.skipped += 1;
            out.warnings
                .push(json!({"code":"unsupported-files","detail":path}));
        }
    }
    Ok(())
}

pub(super) fn validate_source(source: &Value, preview: bool) -> DataResult<()> {
    let valid = match source["kind"].as_str() {
        Some("table") => source["table"].as_str().is_some_and(safe_source_table),
        Some("upload") => {
            source["uploadId"].as_str().is_some_and(upload_id)
                && source["files"].as_array().is_some_and(|files| {
                    (preview || !files.is_empty())
                        && files.len() <= 20_000
                        && files
                            .iter()
                            .all(|file| file.as_str().is_some_and(|name| name == clean_name(name)))
                })
        }
        Some("folder") => {
            source["path"]
                .as_str()
                .is_some_and(|p| !p.is_empty() && p.len() <= 1024 && relative_path(p))
                && ["include", "exclude"].iter().all(|field| {
                    source[*field].is_null()
                        || source[*field].as_array().is_some_and(|patterns| {
                            patterns.len() <= 50
                                && patterns
                                    .iter()
                                    .all(|p| p.as_str().is_some_and(|p| p.len() <= 300))
                        })
                })
        }
        Some("huggingface") => {
            source["repo"].as_str().and_then(hf::repo_id).is_some()
                && source["split"]
                    .as_str()
                    .is_some_and(|split| !split.is_empty() && split.len() <= 200)
                && (source["maxRows"].is_null()
                    || source["maxRows"].as_u64().is_some_and(|n| n > 0))
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(DataError::bad("Invalid dataset source"))
    }
}

pub(super) fn safe_source_table(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 63
        && matches!(bytes.next(), Some(b'a'..=b'z' | b'_'))
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !name.starts_with("dc_")
        && !name.starts_with("pg_")
        && !name
            .strip_prefix("ds_u")
            .and_then(|s| s.split_once("_b"))
            .is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok())
}

pub(super) fn source_error(status: StatusCode, code: &str, message: &str) -> DataError {
    DataError(status, json!({"code":code,"error":message}))
}

pub(super) fn chunk_limit() -> DataError {
    source_error(
        StatusCode::PAYLOAD_TOO_LARGE,
        "chunk-limit",
        "The dataset exceeds the configured chunk limit",
    )
}

fn upload_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
}

fn clean_name(value: &str) -> String {
    let candidate = value.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = candidate
        .trim_start_matches('.')
        .chars()
        .filter(|ch| !ch.is_control() && !matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(240)
        .collect();
    if cleaned.is_empty() {
        "upload.txt".into()
    } else {
        cleaned
    }
}

fn source_root(project: &str) -> DataResult<PathBuf> {
    if env::var("DC_SOURCE_PROJECT").as_deref() != Ok(project) {
        return Err(source_error(
            StatusCode::FORBIDDEN,
            "outside-volume",
            "No source folder is available to this project",
        ));
    }
    env::var_os("DC_SOURCE_ROOT")
        .map(PathBuf::from)
        .ok_or_else(|| DataError::missing("No source folder configured"))?
        .canonicalize()
        .map_err(file_error)
}

fn relative_path(path: &str) -> bool {
    !path.contains('\\')
        && !path.contains(':')
        && FsPath::new(path).components().all(|part| match part {
            Component::Normal(value) => !hidden_entry(&value.to_string_lossy()),
            _ => false,
        })
}

fn hidden_entry(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "pgdata" | "datasets" | "__pycache__")
}

fn bounded_folder(root: &FsPath, display: &str) -> DataResult<PathBuf> {
    let relative = if display == "workspace" {
        ""
    } else {
        display.strip_prefix("workspace/").unwrap_or(display)
    };
    if !relative_path(relative) {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "invalid-path",
            "Invalid source folder path",
        ));
    }
    let mut absolute = root.to_path_buf();
    for part in FsPath::new(relative).components() {
        absolute.push(part.as_os_str());
        if fs::symlink_metadata(&absolute)
            .map_err(file_error)?
            .is_symlink()
        {
            return Err(source_error(
                StatusCode::FORBIDDEN,
                "outside-volume",
                "Source folder is outside the workspace",
            ));
        }
    }
    if !absolute.is_dir() {
        return Err(source_error(
            StatusCode::BAD_REQUEST,
            "not-a-directory",
            "Source path is not a folder",
        ));
    }
    Ok(absolute)
}

fn read_dir(path: &FsPath) -> DataResult<Vec<fs::DirEntry>> {
    fs::read_dir(path)
        .map_err(file_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(file_error)
}

fn file_error(error: std::io::Error) -> DataError {
    match error.kind() {
        std::io::ErrorKind::NotFound => source_error(
            StatusCode::NOT_FOUND,
            "not-found",
            "Source file or folder was not found",
        ),
        std::io::ErrorKind::PermissionDenied => source_error(
            StatusCode::FORBIDDEN,
            "outside-volume",
            "Source path cannot be read",
        ),
        _ => source_error(
            StatusCode::BAD_REQUEST,
            "invalid-path",
            "Could not read the source path",
        ),
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn glob(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim_start_matches("./").trim_start_matches('/');
    let mut state = vec![false; path.len() + 1];
    state[0] = true;
    let bytes = path.as_bytes();
    let mut chars = pattern.bytes().peekable();
    while let Some(value) = chars.next() {
        let mut next = vec![false; state.len()];
        if value == b'*' {
            let recursive = chars.next_if_eq(&b'*').is_some();
            let optional_directory = recursive && chars.peek() == Some(&b'/');
            for i in 0..state.len() {
                next[i] = state[i] || (i > 0 && (recursive || bytes[i - 1] != b'/') && next[i - 1]);
            }
            if optional_directory {
                chars.next();
                let mut directories = state.clone();
                for i in 1..state.len() {
                    if bytes[i - 1] == b'/' && next[i] {
                        directories[i] = true;
                    }
                }
                next = directories;
            }
        } else {
            for (i, byte) in bytes.iter().enumerate() {
                if *byte == value || (value == b'?' && *byte != b'/') {
                    next[i + 1] = state[i];
                }
            }
        }
        state = next;
    }
    state[path.len()]
}

pub(super) fn format_of(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    let plain = lower.strip_suffix(".gz").unwrap_or(&lower);
    let format = match plain.rsplit_once('.')?.1 {
        "csv" | "tsv" => Some("csv"),
        "jsonl" | "ndjson" => Some("jsonl"),
        "json" => Some("json"),
        "md" | "markdown" => Some("markdown"),
        "txt" => Some("text"),
        "parquet" => Some("parquet"),
        "pdf" => Some("pdf"),
        "docx" => Some("docx"),
        _ => None,
    }?;
    (!lower.ends_with(".gz") || matches!(format, "csv" | "jsonl" | "json" | "markdown" | "text"))
        .then_some(format)
}
