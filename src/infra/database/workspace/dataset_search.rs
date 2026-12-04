use super::{source_error, Database};
use crate::domain::{workspace::{EmbeddingRef, Models, SearchEmbedding}, AppError};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};
use tokio_postgres::Row;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DatasetSearch {
    pub(crate) hits: Vec<DatasetHit>,
    pub(crate) model: Option<String>,
    pub(crate) dimensions: usize,
    pub(crate) mrl_dimensions: Option<usize>,
    pub(crate) build_id: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DatasetHit {
    pub(crate) id: i64,
    pub(crate) doc_id: String,
    pub(crate) source_id: String,
    pub(crate) chunk_index: i32,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) score: Option<f64>,
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    identifier: Option<&'static str>,
}

impl Database {
    pub(crate) async fn dataset_search(
        &self,
        project: &str,
        dataset: i32,
        query: &str,
        options: &Value,
        models: &Models,
    ) -> Result<DatasetSearch, AppError> {
        self.dataset_search_at(project, dataset, None, query, options, models)
            .await
    }

    pub(super) async fn dataset_search_at(
        &self,
        project: &str,
        dataset: i32,
        build: Option<i32>,
        query: &str,
        options: &Value,
        models: &Models,
    ) -> Result<DatasetSearch, AppError> {
        self.dataset_search_with_embedding(project, dataset, build, Some(query), options, models, None).await
    }

    async fn dataset_target(&self, project: &str, dataset: i32, build: Option<i32>) -> Result<(String, Value, i32), AppError> {
        let pool = self.pool(project)?;
        let db = pool.get().await.map_err(source_error)?;
        let target=db.query_opt("SELECT b.table_name,b.snapshot,b.id FROM datasets d JOIN dataset_builds b ON b.id=COALESCE($2,d.active_build_id)
            JOIN dc_legacy_sources s ON s.table_name=b.table_name WHERE d.id=$1 AND b.dataset_id=d.id AND b.status='ready'",&[&dataset,&build])
            .await.map_err(source_error)?.ok_or_else(||AppError::Conflict("Dataset has no active build".into()))?;
        let table: String = target.get(0);
        if table.len() > 63
            || table.is_empty()
            || !table
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err(AppError::Conflict("Dataset has no active build".into()));
        }
        let snapshot: Value = target.get(1);
        let build_id = target.get(2);
        drop(db);
        Ok((table, snapshot, build_id))
    }

    pub(super) async fn dataset_embedding(
        &self, project: &str, dataset: i32, build: i32, options: &Value,
    ) -> Result<SearchEmbedding, AppError> {
        let (_, snapshot, _) = self.dataset_target(project, dataset, Some(build)).await?;
        let embedding = &snapshot["embedding"];
        Ok(SearchEmbedding {
            model: embedding["model"].as_str().filter(|model| !model.is_empty()).map(str::to_owned),
            prefix: embedding["queryPrefix"].as_str().unwrap_or_default().to_owned(),
            needs_text: options["identifierSearch"].as_bool() != Some(false),
        })
    }

    pub(super) async fn dataset_search_with_embedding(
        &self, project: &str, dataset: i32, build: Option<i32>, query: Option<&str>,
        options: &Value, models: &Models, reference: Option<&EmbeddingRef>,
    ) -> Result<DatasetSearch, AppError> {
        let (table, snapshot, build_id) = self.dataset_target(project, dataset, build).await?;
        let pool = self.pool(project)?;
        let embedding = &snapshot["embedding"];
        let model = embedding["model"]
            .as_str()
            .filter(|model| !model.is_empty())
            .map(str::to_owned);
        let vector = match reference {
            Some(reference) => models.read_embedding(reference).await?,
            None => {
                let query = query.ok_or_else(|| AppError::Internal("Missing text for dataset embedding".into()))?;
                let input = [format!("{}{query}", embedding["queryPrefix"].as_str().unwrap_or_default())];
                models.embed_cached_for(&input, model.as_deref()).await?.remove(0)
            }
        };
        let needle = &vector;
        let dimensions = needle.len();
        if embedding["dimensions"]
            .as_u64()
            .is_some_and(|expected| expected != dimensions as u64)
            || needle.iter().any(|value| !value.is_finite())
        {
            return Err(AppError::Unavailable(
                "Embedding dimensions do not match the dataset".into(),
            ));
        }
        let mrl_dimensions = embedding["mrlDimensions"]
            .as_u64()
            .map(|value| value as usize);
        if mrl_dimensions.is_some_and(|count| count == 0 || count > dimensions) {
            return Err(AppError::Unavailable(
                "Invalid reduced embedding dimensions".into(),
            ));
        }
        let from = format!("public.\"{table}\"");
        let generated = table
            .strip_prefix("ds_u")
            .and_then(|name| name.split_once("_b"))
            .is_some_and(|(dataset, build)| {
                dataset.parse::<i32>().is_ok() && build.parse::<i32>().is_ok()
            });
        let select = if generated {
            "id::bigint AS id,doc_id,COALESCE(source_id,'') AS source_id,chunk_index,title,body"
        } else {
            "id::bigint AS id,id::text AS doc_id,COALESCE(source_id::text,'') AS source_id,0 AS chunk_index,title::text AS title,body::text AS body"
        };
        let top = options["topK"].as_u64().unwrap_or(3).clamp(1, 50) as usize;
        let per_doc = options["perDoc"].as_u64().unwrap_or(2).clamp(1, 50) as usize;
        let minimum = options["minScore"]
            .as_f64()
            .unwrap_or_default()
            .clamp(0.0, 1.0);
        let candidates = (top * 8) as i64;
        let full = literal(needle);
        let mut db = pool.get().await.map_err(source_error)?;
        let transaction = db.transaction().await.map_err(source_error)?;
        transaction
            .query_one(
                "SELECT set_config('hnsw.ef_search',$1,true)",
                &[&candidates.max(40).to_string()],
            )
            .await
            .map_err(source_error)?;
        let vectors = if let Some(mrl) = mrl_dimensions {
            let short = literal(&needle[..mrl]);
            let sql=format!("SELECT id,doc_id,source_id,chunk_index,title,body,1-(embedding <=> $2::text::vector) FROM (
                SELECT {select},embedding FROM {from} WHERE embedding IS NOT NULL AND embedding_mrl IS NOT NULL
                ORDER BY embedding_mrl <=> $1::text::vector LIMIT $3) candidates ORDER BY embedding <=> $2::text::vector");
            transaction
                .query(&sql, &[&short, &full, &candidates])
                .await
                .map_err(source_error)?
        } else {
            let sql = format!(
                "SELECT {select},1-(embedding <=> $1::text::vector) FROM {from}
                WHERE embedding IS NOT NULL ORDER BY embedding <=> $1::text::vector LIMIT $2"
            );
            transaction
                .query(&sql, &[&full, &candidates])
                .await
                .map_err(source_error)?
        };
        let exact = match options["identifierSearch"].as_bool() {
            Some(enabled) => enabled,
            None => {
                transaction
                    .query_one(
                        &format!("SELECT count(*) FROM (SELECT 1 FROM {from} LIMIT 5001) sample"),
                        &[],
                    )
                    .await
                    .map_err(source_error)?
                    .get::<_, i64>(0)
                    <= 5000
            }
        };
        let mut hits = Vec::new();
        let mut seen = BTreeSet::new();
        let mut per_document = BTreeMap::new();
        if exact {
            let base =
                format!("SELECT t.*,NULL::double precision FROM (SELECT {select} FROM {from}) t");
            let query = query.ok_or_else(|| AppError::Internal("Missing text for identifier search".into()))?;
            let (terms, refs) = identifiers(query);
            for term in terms {
                let rows=transaction.query(&format!("{base} WHERE position(lower($1) in lower(title))>0 OR position(lower($1) in lower(body))>0 ORDER BY id LIMIT 6"),&[&term]).await.map_err(source_error)?;
                if rows.len() <= 5 {
                    for row in rows {
                        add_hit(&mut hits, &mut seen, &mut per_document, row, per_doc, true);
                    }
                }
            }
            let number_refs = if snapshot["source"]["kind"] == "table" {
                snapshot["source"]["idColumn"] == true
            } else {
                snapshot["mapping"]["sourceId"]
                    .as_str()
                    .is_some_and(|mapping| !mapping.trim().is_empty())
            };
            if number_refs {
                for number in refs {
                    let rows=transaction.query(&format!("{base} WHERE source_id=$1 OR source_id LIKE '%/' || $1 ORDER BY id LIMIT 2"),&[&number]).await.map_err(source_error)?;
                    for row in rows {
                        add_hit(&mut hits, &mut seen, &mut per_document, row, per_doc, true);
                    }
                }
            }
        }
        let max = top + hits.len().min(3);
        for row in vectors {
            if hits.len() >= max {
                break;
            }
            let score: Option<f64> = row.get(6);
            if score.is_some_and(|score| {
                score.is_finite() && (score * 10000.0).round() / 10000.0 >= minimum
            }) {
                add_hit(&mut hits, &mut seen, &mut per_document, row, per_doc, false);
            }
        }
        hits.truncate(max);
        transaction.commit().await.map_err(source_error)?;
        Ok(DatasetSearch {
            hits,
            model,
            dimensions,
            mrl_dimensions,
            build_id,
        })
    }
}

fn add_hit(
    hits: &mut Vec<DatasetHit>,
    seen: &mut BTreeSet<i64>,
    per_document: &mut BTreeMap<String, usize>,
    row: Row,
    maximum: usize,
    identifier: bool,
) {
    let id = row.get(0);
    let doc_id: String = row.get(1);
    let count = per_document.entry(doc_id.clone()).or_default();
    if *count >= maximum || !seen.insert(id) {
        return;
    }
    *count += 1;
    let score = row
        .get::<_, Option<f64>>(6)
        .map(|score| (score * 10000.0).round() / 10000.0);
    hits.push(DatasetHit {
        id,
        doc_id,
        source_id: row.get(2),
        chunk_index: row.get(3),
        title: row.get(4),
        body: row.get(5),
        score,
        identifier: identifier.then_some("identifier"),
    });
}

fn literal(vector: &[f64]) -> String {
    format!(
        "[{}]",
        vector
            .iter()
            .map(f64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    )
}

pub(super) fn identifiers(query: &str) -> (Vec<&str>, Vec<&str>) {
    static PATTERNS: OnceLock<[Regex; 4]> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        [
            Regex::new(r"(?i)CVE-\d{4}-\d{4,7}").unwrap(),
            Regex::new(r"(?-u:\b[A-Za-z]{2,}[ -]?\d{2,}[A-Za-z0-9]*\b)").unwrap(),
            Regex::new(r"(?-u:\b[A-Z][A-Za-z]*(?:-[A-Z][A-Za-z]+)+\b|\b[A-Z]{4,}\b)").unwrap(),
            Regex::new(r"(?:질문|번호|글|문서|#)\s*([0-9]+)").unwrap(),
        ]
    });
    let mut used = BTreeSet::new();
    let terms = patterns[..3]
        .iter()
        .flat_map(|pattern| pattern.find_iter(query))
        .map(|found| found.as_str())
        .filter(|value| {
            let value = value.to_ascii_lowercase();
            value.len() >= 3
                && !matches!(
                    value.as_str(),
                    "utf-8"
                        | "utf8"
                        | "http"
                        | "https"
                        | "html"
                        | "json"
                        | "mp3"
                        | "mp4"
                        | "png"
                        | "jpg"
                        | "jpeg"
                        | "gif"
                        | "pdf"
                        | "csv"
                        | "xml"
                        | "sql"
                        | "ipv4"
                        | "ipv6"
                        | "ascii"
                )
                && used.insert(value)
        })
        .collect();
    let mut seen = BTreeSet::new();
    let refs = patterns[3]
        .captures_iter(query)
        .filter_map(|capture| capture.get(1).map(|value| value.as_str()))
        .filter(|value| value.len() <= 9 && seen.insert(*value))
        .collect();
    (terms, refs)
}
