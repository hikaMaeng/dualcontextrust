use super::{check_dimensions, connection, literal, sources, table_name, DataError, DataResult};
use crate::{
    domain::workspace::{self, Models, Store},
    infra::database::Database,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

pub(super) fn start_worker(database: Arc<Database>) {
    tokio::spawn(async move {
        let mut running = BTreeMap::new();
        loop {
            running.retain(|_, task: &mut tokio::task::JoinHandle<()>| !task.is_finished());
            // A wakeup may arrive while the previous task is still finishing.
            let retry = if running.is_empty() { 30 } else { 2 };
            for project in database.project_ids() {
                if running.contains_key(&project) {
                    continue;
                }
                let worker = database.clone();
                let id = project.clone();
                let task = tokio::spawn(async move {
                    if let Err(error) = work(&worker, &id).await {
                        eprintln!(
                            "Dataset queue for {id}: {}",
                            error.1["error"].as_str().unwrap_or("build failed")
                        );
                    }
                });
                running.insert(project, task);
            }
            let _ = tokio::time::timeout(
                Duration::from_secs(retry),
                database.dataset_queued.notified(),
            )
            .await;
        }
    });
}

struct Build {
    id: i32,
    dataset: i32,
    snapshot: Value,
    revision: Option<Value>,
    usage: Option<Value>,
    resync: bool,
    attempts: i32,
}

async fn work(database: &Database, project: &str) -> DataResult<()> {
    let db = connection(database, project).await?;
    let Some(row)=db.query_opt("UPDATE dataset_builds b SET status='fetching', started_at=COALESCE(started_at,now()),
        dc_attempts=dc_attempts+1 WHERE b.id=(
          SELECT id FROM dataset_builds WHERE dc_native AND status NOT IN ('ready','failed','cancelled') ORDER BY id LIMIT 1)
        RETURNING b.id,b.dataset_id,b.snapshot,b.revision,b.usage,b.dc_resync,b.dc_attempts", &[]).await? else {return Ok(());};
    let build = Build {
        id: row.get(0),
        dataset: row.get(1),
        snapshot: row.get(2),
        revision: row.get(3),
        usage: row.get(4),
        resync: row.get(5),
        attempts: row.get(6),
    };
    drop(db);
    let outcome = if build.attempts > 3 {
        Err(sources::source_error(
            axum::http::StatusCode::CONFLICT,
            "crash-loop",
            "Build stalled across restarts",
        ))
    } else {
        run(database, project, &build).await
    };
    if let Err(error) = outcome {
        let code = error.1["code"].as_str().unwrap_or("internal");
        let message = error.1["error"].as_str().unwrap_or("Build failed");
        let db = connection(database, project).await?;
        db.execute(
            "UPDATE dataset_builds SET status='failed',error=$2,error_code=$3,finished_at=now()
            WHERE id=$1 AND status NOT IN ('ready','failed','cancelled')",
            &[&build.id, &message, &code],
        )
        .await?;
        db.query_one(
            "SELECT dc_remove_dataset_table($1,$2)",
            &[&build.dataset, &build.id],
        )
        .await?;
    }
    // Another build may have queued while this one ran.
    database.dataset_queued.notify_one();
    Ok(())
}

async fn run(database: &Database, project: &str, build: &Build) -> DataResult<()> {
    let mut source = build.snapshot["source"].clone();
    if source["kind"] == "table" {
        return activate_source_table(database, project, build).await;
    }
    if let Some(revision) = build
        .revision
        .as_ref()
        .filter(|revision| revision["kind"] == "huggingface")
    {
        source["revision"] = revision["sha"].clone();
    }
    let max_file = limit(&build.snapshot["limits"], "maxFileBytes", 100 * 1024 * 1024);
    let max_files = limit(&build.snapshot["limits"], "maxFolderFiles", 20_000);
    let max_chunks = limit(&build.snapshot["limits"], "maxChunks", 200_000);
    if !stage(database, project, build, "parsing").await? {
        return Ok(());
    }
    let data = sources::load_source(
        database,
        project,
        &source,
        Some(&build.snapshot["mapping"]),
        max_file,
        max_files,
        max_chunks,
        false,
    )
    .await?;
    if build
        .revision
        .as_ref()
        .is_some_and(|revision| revision != &data.revision)
    {
        return Err(sources::source_error(
            axum::http::StatusCode::CONFLICT,
            "source-changed",
            "The source changed during the build",
        ));
    }
    let changed = connection(database, project)
        .await?
        .execute(
            "UPDATE dataset_builds SET status='chunking', revision=$2, expected_documents=$3
         WHERE id=$1 AND status='parsing' AND NOT cancel_requested",
            &[&build.id, &data.revision, &(data.documents.len() as i32)],
        )
        .await?;
    if changed == 0 {
        return Ok(());
    }
    let settings = database.settings(project).await?;
    let embedding = &build.snapshot["embedding"];
    let (dimensions, mrl) = check_dimensions(embedding).map_err(|_| {
        sources::source_error(
            axum::http::StatusCode::BAD_REQUEST,
            "invalid-embedding",
            "Invalid embedding dimensions",
        )
    })?;
    let model = embedding["model"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or(&settings.config.ai.embedding.model);
    if model.is_empty() || settings.config.ai.embedding.base_url.is_empty() {
        return Err(sources::source_error(
            axum::http::StatusCode::BAD_REQUEST,
            "model-not-configured",
            "Embedding model not configured",
        ));
    }
    let models = workspace::models(database, project, &settings.config.ai)
        .await?
        .tracked()
        .at_node("dataset-build")
        .stage("dataset-build");
    let chunking = &build.snapshot["chunking"];
    let counter = sources::TokenCounter::load(database, project, chunking).await?;
    let mut chunks = Vec::new();
    let mut usage = EmbeddingUsage::new(build.usage.clone(), counter.name());
    let prefix = embedding["documentPrefix"].as_str().unwrap_or("");
    for doc in &data.documents {
        let parts =
            sources::chunk_for_build(doc, chunking, embedding, &counter, &models, model).await;
        usage.collect(&models);
        let parts = match parts {
            Ok(parts) => parts,
            Err(error) => {
                save_usage(database, project, build, usage.report()).await?;
                return Err(error);
            }
        };
        if chunks.len() + parts.len() > max_chunks {
            return Err(sources::chunk_limit());
        }
        for part in parts {
            let input = format!("{prefix}{}", part.text);
            if embedding["inputLimit"]
                .as_u64()
                .is_some_and(|limit| counter.count(&input) > limit as usize)
            {
                return Err(sources::source_error(
                    axum::http::StatusCode::BAD_REQUEST,
                    "invalid-embedding",
                    "A chunk exceeds the embedding input limit",
                ));
            }
            let body = if doc.embed_text == doc.body {
                &part.text
            } else {
                &doc.body
            };
            let hash = format!(
                "{:x}",
                Sha256::digest(format!("{}\0{body}\0{}", doc.title, part.text))
            );
            chunks.push(EmbedChunk {
                doc,
                part,
                input,
                hash,
            });
        }
    }
    if chunks.is_empty() {
        return Err(sources::source_error(
            axum::http::StatusCode::BAD_REQUEST,
            "no-documents",
            "The dataset contains no searchable chunks",
        ));
    }
    let count = chunks.len() as i32;
    let db = connection(database, project).await?;
    let changed=db.execute("UPDATE dataset_builds SET status='embedding',documents_read=$2,chunks_made=$3,documents_skipped=$4,expected_documents=$2,
        revision=$5,usage=$6
        WHERE id=$1 AND status NOT IN ('ready','failed','cancelled')",
        &[&build.id,&(data.documents.len() as i32),&count,&(data.skipped.min(i32::MAX as usize) as i32),&data.revision,&usage.report()]).await?;
    if changed == 0 {
        return Ok(());
    }
    let Some(prepared) = db
        .query_opt(
            "SELECT dc_prepare_dataset_table($1,$2,$3,$4) AS result",
            &[&build.dataset, &build.id, &dimensions, &mrl],
        )
        .await?
    else {
        return Ok(());
    };
    let table: Option<String> = prepared.get(0);
    let Some(table) = table else {
        return Ok(());
    };
    if !table_name(&table) {
        return Err(DataError::db("Invalid generated dataset relation"));
    }
    let previous = if build.resync {
        previous_table(&db, build).await?
    } else {
        None
    };
    drop(db);
    let mut stored = 0i32;
    let mut copied = 0i32;
    for batch in chunks.chunks(32) {
        if !open(database, project, build).await? {
            return Ok(());
        }
        let db = connection(database, project).await?;
        let mut previous_rows = existing_embeddings(&db, &table, batch).await?;
        previous_rows.retain(|_, vector| {
            vector.len() == dimensions as usize && vector.iter().all(|value| value.is_finite())
        });
        let recovered: BTreeSet<_> = previous_rows.keys().cloned().collect();
        if let Some(previous) = &previous {
            for (key, vector) in existing_embeddings(&db, previous, batch).await? {
                if vector.len() == dimensions as usize
                    && vector.iter().all(|value| value.is_finite())
                {
                    previous_rows.entry(key).or_insert(vector);
                }
            }
        }
        drop(db);
        let inputs: Vec<String> = batch
            .iter()
            .filter(|chunk| !previous_rows.contains_key(&chunk.key()))
            .map(|chunk| chunk.input.clone())
            .collect();
        let mut created = if inputs.is_empty() {
            vec![]
        } else {
            let response = embed(&models, model, dimensions, &inputs).await;
            usage.collect(&models);
            match response {
                Ok(created) => created,
                Err(error) => {
                    save_usage(database, project, build, usage.report()).await?;
                    return Err(error);
                }
            }
        }
        .into_iter();
        let mut complete = Vec::with_capacity(batch.len());
        for item in batch {
            let (vector, reused) = if let Some(old) = previous_rows.remove(&item.key()) {
                (old, true)
            } else {
                (
                    created
                        .next()
                        .ok_or_else(|| DataError::db("Embedding model returned too few vectors"))?,
                    false,
                )
            };
            copied += i32::from(reused && !recovered.contains(&item.key()));
            let full = literal(&vector);
            let short = mrl.map(|mrl| literal(&vector[..mrl as usize]));
            let body = if item.doc.embed_text == item.doc.body {
                &item.part.text
            } else {
                &item.doc.body
            };
            complete.push((
                &item.doc.source_id,
                &item.doc.doc_id,
                item.part.index as i32,
                &item.doc.title,
                body,
                item.part.tokens as i32,
                &item.hash,
                full,
                short,
            ));
        }
        if !open(database, project, build).await? {
            return Ok(());
        }
        let mut db = connection(database, project).await?;
        let tx = db.transaction().await?;
        let current=tx.query_opt("SELECT id FROM dataset_builds WHERE id=$1 AND status='embedding' AND NOT cancel_requested FOR UPDATE",&[&build.id]).await?;
        if current.is_none() {
            return Ok(());
        }
        let command=format!("INSERT INTO public.\"{table}\" (source_id,doc_id,chunk_index,title,body,token_count,content_hash,embedding,embedding_mrl)
            SELECT source,doc,idx,title,body,tokens,hash,full_vec::vector,short_vec::vector FROM
            unnest($1::text[],$2::text[],$3::int[],$4::text[],$5::text[],$6::int[],$7::text[],$8::text[],$9::text[])
            AS c(source,doc,idx,title,body,tokens,hash,full_vec,short_vec)
            ON CONFLICT (doc_id,chunk_index) DO UPDATE SET source_id=excluded.source_id,
            title=excluded.title,body=excluded.body,token_count=excluded.token_count,content_hash=excluded.content_hash,embedding=excluded.embedding,embedding_mrl=excluded.embedding_mrl");
        let sources: Vec<_> = complete.iter().map(|c| c.0.as_str()).collect();
        let docs: Vec<_> = complete.iter().map(|c| c.1.as_str()).collect();
        let indices: Vec<_> = complete.iter().map(|c| c.2).collect();
        let titles: Vec<_> = complete.iter().map(|c| c.3.as_str()).collect();
        let bodies: Vec<_> = complete.iter().map(|c| c.4.as_str()).collect();
        let tokens: Vec<_> = complete.iter().map(|c| c.5).collect();
        let hashes: Vec<_> = complete.iter().map(|c| c.6.as_str()).collect();
        let full: Vec<_> = complete.iter().map(|c| c.7.as_str()).collect();
        let short: Vec<_> = complete.iter().map(|c| c.8.as_deref()).collect();
        stored += tx
            .execute(
                &command,
                &[
                    &sources, &docs, &indices, &titles, &bodies, &tokens, &hashes, &full, &short,
                ],
            )
            .await? as i32;
        let report = usage.report();
        let last = batch
            .last()
            .ok_or_else(|| DataError::db("Empty embedding batch"))?;
        let cursor = json!({"docId":last.doc.doc_id,"chunkIndex":last.part.index});
        tx.execute("UPDATE dataset_builds SET vectors_stored=greatest(vectors_stored,$2),vectors_copied=greatest(vectors_copied,$3),usage=$4,cursor=$5 WHERE id=$1",
            &[&build.id,&stored,&copied,&report,&cursor]).await?;
        tx.commit().await?;
    }
    if !stage(database, project, build, "indexing").await? {
        return Ok(());
    }
    activate(database, project, build, &table, data.license.as_deref()).await
}

struct EmbedChunk<'a> {
    doc: &'a sources::Document,
    part: sources::Chunk,
    input: String,
    hash: String,
}

impl EmbedChunk<'_> {
    fn key(&self) -> (String, i32) {
        (self.doc.doc_id.clone(), self.part.index as i32)
    }
}

struct EmbeddingUsage {
    report: Value,
}

impl EmbeddingUsage {
    fn new(report: Option<Value>, tokenizer: String) -> Self {
        let report = report
            .filter(|report| report["requests"].is_array() && report["entries"].is_array())
            .unwrap_or_else(|| {
                json!({"tokenizer":tokenizer,"entries":[],"requests":[],
                "droppedRequests":0,"materials":[],"contexts":{},"context":null})
            });
        Self { report }
    }

    fn collect(&mut self, models: &Models) {
        let fields = [
            "input",
            "output",
            "reasoning",
            "estimatedInput",
            "estimatedOutput",
        ];
        for call in models.take_calls() {
            let tags = ["node", "stage", "kind", "server", "model"];
            let entries = self.report["entries"].as_array_mut().unwrap();
            let index = entries
                .iter()
                .position(|entry| tags.iter().all(|&key| entry[key] == call[key]))
                .unwrap_or_else(|| {
                    let tags = tags
                        .iter()
                        .map(|&key| (key.to_owned(), call[key].clone()))
                        .collect();
                    entries.push(Value::Object(tags));
                    entries.len() - 1
                });
            let entry = &mut entries[index];
            for key in fields {
                entry[key] = json!(
                    entry[key].as_u64().unwrap_or(0) + call["tokens"][key].as_u64().unwrap_or(0)
                );
            }
            for (field, increment) in [
                ("calls", 1),
                ("failed", u64::from(call["ok"] == false)),
                ("measured", u64::from(call["tokens"]["source"] == "server")),
                ("ms", call["ms"].as_u64().unwrap_or(0)),
            ] {
                entry[field] = json!(entry[field].as_u64().unwrap_or(0) + increment);
            }
            let requests = self.report["requests"].as_array_mut().unwrap();
            if requests.len() < 300 {
                let mut request = call["tokens"].clone();
                for key in tags.into_iter().chain(["at", "ok", "ms"]) {
                    request[key] = call[key].clone();
                }
                request["seq"] = json!(requests.len() + 1);
                requests.push(request);
            } else {
                self.report["droppedRequests"] =
                    json!(self.report["droppedRequests"].as_u64().unwrap_or(0) + 1);
            }
        }
    }

    fn report(&self) -> Option<&Value> {
        self.report["entries"]
            .as_array()
            .filter(|entries| !entries.is_empty())
            .map(|_| &self.report)
    }
}

async fn save_usage(
    database: &Database,
    project: &str,
    build: &Build,
    usage: Option<&Value>,
) -> DataResult<()> {
    connection(database,project).await?.execute("UPDATE dataset_builds SET usage=$2 WHERE id=$1 AND status NOT IN ('ready','failed','cancelled')",&[&build.id,&usage]).await?;
    Ok(())
}

async fn embed(
    models: &Models,
    model: &str,
    dimensions: i32,
    inputs: &[String],
) -> DataResult<Vec<Vec<f64>>> {
    let vectors = models.embed(inputs, Some(model)).await.map_err(|error| {
        sources::source_error(
            axum::http::StatusCode::BAD_GATEWAY,
            "embedding",
            &error.to_string(),
        )
    })?;
    if vectors.len() != inputs.len()
        || vectors.iter().any(|vector| {
            vector.len() != dimensions as usize || vector.iter().any(|point| !point.is_finite())
        })
    {
        return Err(sources::source_error(
            axum::http::StatusCode::BAD_GATEWAY,
            "embedding-dimensions",
            "Embedding model returned unexpected dimensions",
        ));
    }
    Ok(vectors)
}

async fn previous_table(
    db: &deadpool_postgres::Client,
    build: &Build,
) -> DataResult<Option<String>> {
    let row=db.query_opt("SELECT b.table_name,b.snapshot FROM datasets d JOIN dataset_builds b ON b.id=d.active_build_id
        JOIN dc_legacy_sources s ON s.table_name=b.table_name WHERE d.id=$1 AND b.status='ready'",&[&build.dataset]).await?;
    Ok(row.and_then(|row| {
        let previous: Value = row.get(1);
        let table: String = row.get(0);
        (table_name(&table)
            && table.starts_with("ds_u")
            && table.contains("_b")
            && previous["embedding"] == build.snapshot["embedding"]
            && previous["chunking"] == build.snapshot["chunking"]
            && previous["tokenizer"] == build.snapshot["tokenizer"])
            .then_some(table)
    }))
}

async fn existing_embeddings(
    db: &deadpool_postgres::Client,
    table: &str,
    chunks: &[EmbedChunk<'_>],
) -> DataResult<BTreeMap<(String, i32), Vec<f64>>> {
    let docs: Vec<&str> = chunks
        .iter()
        .map(|chunk| chunk.doc.doc_id.as_str())
        .collect();
    let indices: Vec<i32> = chunks.iter().map(|chunk| chunk.part.index as i32).collect();
    let hashes: Vec<&str> = chunks.iter().map(|chunk| chunk.hash.as_str()).collect();
    let sql = format!(
        "SELECT p.doc_id,p.chunk_index,p.embedding::text FROM public.\"{table}\" p
        JOIN unnest($1::text[],$2::integer[],$3::text[]) AS i(doc,chunk,hash)
        ON p.doc_id=i.doc AND p.chunk_index=i.chunk AND p.content_hash=i.hash"
    );
    Ok(db
        .query(&sql, &[&docs, &indices, &hashes])
        .await?
        .into_iter()
        .filter_map(|row| {
            let value: String = row.get(2);
            serde_json::from_str(&value)
                .ok()
                .map(|vector| ((row.get(0), row.get(1)), vector))
        })
        .collect())
}

async fn activate_source_table(
    database: &Database,
    project: &str,
    build: &Build,
) -> DataResult<()> {
    let db = connection(database, project).await?;
    let table = build.snapshot["source"]["table"]
        .as_str()
        .unwrap_or_default();
    let info = sources::table_shape(&db, table).await?.ok_or_else(|| {
        sources::source_error(
            axum::http::StatusCode::NOT_FOUND,
            "not-fixed-shape",
            "Source table is not available",
        )
    })?;
    let rows = info["rows"].as_i64().unwrap_or(0).clamp(0, i32::MAX as i64) as i32;
    let embedded = db
        .query_one(
            &format!("SELECT count(*) FROM public.\"{table}\" WHERE embedding IS NOT NULL"),
            &[],
        )
        .await?
        .get::<_, i64>(0)
        .clamp(0, i32::MAX as i64) as i32;
    let revision = json!({"kind":"table","rows":rows});
    let mut snapshot = build.snapshot.clone();
    snapshot["embedding"]["dimensions"] = info["dimensions"].clone();
    snapshot["embedding"]["mrlDimensions"] = info["mrlDimensions"].clone();
    db.execute("UPDATE dataset_builds SET status='indexing',documents_read=$2,chunks_made=$2,vectors_stored=$3,expected_documents=$2,revision=$4,snapshot=$5
        WHERE id=$1 AND status NOT IN ('ready','failed','cancelled')",&[&build.id,&rows,&embedded,&revision,&snapshot]).await?;
    activate(database, project, build, table, None).await
}

async fn activate(
    database: &Database,
    project: &str,
    build: &Build,
    table: &str,
    license: Option<&str>,
) -> DataResult<()> {
    let mut db = connection(database, project).await?;
    let tx = db.transaction().await?;
    let Some(dataset) = tx
        .query_opt(
            "SELECT active_build_id FROM datasets WHERE id=$1 FOR UPDATE",
            &[&build.dataset],
        )
        .await?
    else {
        return Ok(());
    };
    let changed=tx.execute("UPDATE dataset_builds SET status='ready',table_name=$3,finished_at=now(),cursor=NULL WHERE id=$1 AND dataset_id=$2
        AND status='indexing' AND NOT cancel_requested",&[&build.id,&build.dataset,&table]).await?;
    if changed == 0 {
        return Ok(());
    }
    // Refresh builds remain private until the whole edition can be published together.
    if build.snapshot["templateRefresh"].is_string() {
        tx.commit().await?;
        return Ok(());
    }
    let active: Option<i32> = dataset.get(0);
    tx.execute("UPDATE datasets SET active_build_id=$2,previous_build_id=$3,license=COALESCE($4,license),updated_at=now() WHERE id=$1",
        &[&build.dataset,&build.id,&active,&license]).await?;
    let retired = tx
        .query(
            "SELECT id FROM dataset_builds
         WHERE dataset_id=$1 AND id<>$2 AND id IS DISTINCT FROM $3
           AND dc_native AND status='ready' AND table_name IS NOT NULL ORDER BY id",
            &[&build.dataset, &build.id, &active],
        )
        .await?;
    for row in retired {
        let old: i32 = row.get(0);
        tx.query_one(
            "SELECT dc_remove_dataset_table($1,$2)",
            &[&build.dataset, &old],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn stage(
    database: &Database,
    project: &str,
    build: &Build,
    status: &str,
) -> DataResult<bool> {
    let db = connection(database, project).await?;
    Ok(db.execute("UPDATE dataset_builds SET status=$2 WHERE id=$1 AND status NOT IN ('ready','failed','cancelled') AND NOT cancel_requested",
        &[&build.id,&status]).await?>0)
}

async fn open(database: &Database, project: &str, build: &Build) -> DataResult<bool> {
    let db = connection(database, project).await?;
    Ok(db.query_opt("SELECT id FROM dataset_builds WHERE id=$1 AND status NOT IN ('ready','failed','cancelled') AND NOT cancel_requested",&[&build.id]).await?.is_some())
}

fn limit(limits: &Value, key: &str, default: usize) -> usize {
    limits[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(default)
        .clamp(1, default * 2)
}
