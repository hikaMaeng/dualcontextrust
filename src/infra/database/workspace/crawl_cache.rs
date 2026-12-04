use super::{source_error, top_k, unavailable, web};
use crate::domain::{
    workspace::{cosine, Material, Models, Researcher},
    AppError,
};
use deadpool_postgres::Pool;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub(super) struct State {
    pub body: Value,
    pub age: Option<Duration>,
    pub started_age: Option<Duration>,
}

pub(super) async fn read(pool: &Pool, id: i32) -> Result<Option<State>, AppError> {
    let conn = pool.get().await.map_err(source_error)?;
    let row=conn.query_opt("SELECT body,extract(epoch FROM now()-(body->>'finishedAt')::timestamptz)::double precision,
        extract(epoch FROM now()-(body->>'startedAt')::timestamptz)::double precision
        FROM dc_routing_authoring WHERE collection='crawl' AND id=$1",&[&id]).await.map_err(source_error)?;
    Ok(row.map(|row| State {
        body: row.get(0),
        age: row
            .get::<_, Option<f64>>(1)
            .filter(|sec| *sec >= 0.0 && sec.is_finite())
            .map(Duration::from_secs_f64),
        started_age: row.get::<_, Option<f64>>(2).filter(|sec| *sec >= 0.0 && sec.is_finite()).map(Duration::from_secs_f64),
    }))
}

pub(super) fn fingerprint(config: &Value) -> Value {
    let fields = [
        "startUrls",
        "allowedDomains",
        "depth",
        "maxPages",
        "includePatterns",
        "excludePatterns",
        "chunkChars",
    ];
    Value::Object(
        fields
            .into_iter()
            .map(|field| (field.to_owned(), config[field].clone()))
            .collect(),
    )
}

pub(super) async fn begin(pool: &Pool, id: i32) -> Result<bool, AppError> {
    let conn = pool.get().await.map_err(source_error)?;
    let running = json!({"status":"running","running":true,"error":null});
    let changed=conn.execute("INSERT INTO dc_routing_authoring(collection,id,body)
        VALUES ('crawl',$1,jsonb_build_object('pages',0,'chunks',0,'finishedAt',NULL,'startedAt',now())||$2::jsonb)
        ON CONFLICT(collection,id) DO UPDATE SET body=dc_routing_authoring.body||$2::jsonb||jsonb_build_object('startedAt',now())
        WHERE dc_routing_authoring.body->>'status'<>'running'",&[&id,&running]).await.map_err(source_error)?;
    Ok(changed == 1)
}

pub(super) async fn build(
    pool: &Pool,
    id: i32,
    config: &Value,
    models: &Models,
) -> Result<(), AppError> {
    let result = web::crawl_pages(config).await;
    let (state, outcome) = match result {
        Ok((pages, chunks)) => {
            let vectors =
                tokio::time::timeout(Duration::from_secs(120), compile_vectors(models, &chunks))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
            (
                json!({"status":"ok","running":false,"pages":pages,"chunks":chunks.len(),"error":null,"cache":chunks,
                "embedding":models.embedding_identity(),"vectors":vectors,"fingerprint":fingerprint(config)}),
                Ok(()),
            )
        }
        Err(error) => (
            json!({"status":"error","running":false,"error":error.to_string()}),
            Err(error),
        ),
    };
    let conn = pool.get().await.map_err(source_error)?;
    conn.execute("UPDATE dc_routing_authoring SET body=body||$2::jsonb||jsonb_build_object('finishedAt',now())
        WHERE collection='crawl' AND id=$1 AND body->>'status'='running'",&[&id,&state]).await.map_err(source_error)?;
    outcome
}

async fn compile_vectors(models: &Models, chunks: &[Material]) -> Result<Vec<Vec<f64>>, AppError> {
    let mut vectors = Vec::with_capacity(chunks.len());
    for chunk in chunks.chunks(64) {
        let texts = chunk
            .iter()
            .map(|item| format!("{}\n{}", item.title, item.text))
            .collect::<Vec<_>>();
        vectors.extend(models.embed_cached(&texts).await?);
    }
    Ok(vectors)
}

pub(super) async fn wait(pool: &Pool, id: i32, max: Duration) -> Result<State, AppError> {
    let start = Instant::now();
    loop {
        if let Some(state) = read(pool, id).await? {
            if state.body["status"] != "running" {
                return Ok(state);
            }
        }
        if start.elapsed() >= max {
            return Err(unavailable("A crawl is in progress"));
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
}

pub(super) async fn rank(
    cache: &Value,
    researcher: &Researcher,
    query: &str,
    models: &Models,
) -> Result<Vec<Material>, AppError> {
    let mut material: Vec<Material> =
        serde_json::from_value(cache["cache"].clone()).map_err(source_error)?;
    if material.is_empty() {
        return Ok(material);
    }
    for (index, entry) in material.iter_mut().enumerate() {
        if let (None, Some(url)) = (&entry.citation, entry.origin.as_deref()) {
            let key = json!([researcher.id, url, index]).to_string();
            entry.citation = Some(crate::domain::workspace::evidence::captured_citation(
                "stored-web-chunk",
                &key,
                None,
                &entry.title,
                Some(url),
                &entry.text,
            ));
        }
    }
    let identity = models.embedding_identity();
    let compatible = cache["embedding"] == identity;
    let Some(vectors) = cache["vectors"]
        .as_array()
        .filter(|vectors| compatible && vectors.len() == material.len())
    else {
        return Ok(web::rank_crawl(&researcher.config, query, material));
    };
    let input = vec![query.to_owned()];
    let needle = models.embed_cached(&input).await?;
    let Some(needle) = needle.first() else {
        return Ok(Vec::new());
    };
    let floor = researcher.config["minScore"].as_f64().unwrap_or(0.5);
    let mut ranked = material
        .into_iter()
        .zip(vectors)
        .filter_map(|(mut material, vector)| {
            let vector: Vec<f64> = serde_json::from_value(vector.clone()).ok()?;
            let score = cosine(&vector, needle).filter(|score| *score >= floor)?;
            material.score = Some(score);
            Some(material)
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| {
        b.score
            .unwrap_or_default()
            .total_cmp(&a.score.unwrap_or_default())
            .then_with(|| a.origin.cmp(&b.origin))
    });
    web::limit_per_page(&researcher.config, &mut ranked);
    ranked.truncate(top_k(&researcher.config, 3));
    Ok(ranked)
}
