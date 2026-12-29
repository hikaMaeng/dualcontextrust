use super::source_error;
use crate::domain::AppError;
use deadpool_postgres::{Object, Pool};
use tokio_postgres::Row;

const LEXEMES: &str =
    "to_tsvector('public.korean'::regconfig, public.dc_search_text(concat_ws(' ', data.title::text, data.body::text)))";
const LENGTH: &str = "COALESCE((SELECT sum(cardinality(positions)) FROM unnest(doc.lexemes)), 0)";

pub(super) async fn search(
    pool: &Pool,
    from: &str,
    select: &str,
    indexed_build: Option<i32>,
    query: &str,
    limit: i64,
) -> Result<Vec<Row>, AppError> {
    let mut db = pool.get().await.map_err(source_error)?;
    let documents_and_corpus = if let Some(build) = indexed_build {
        ensure_index(&mut db, from, build).await?;
        String::from(
            "documents AS NOT MATERIALIZED (
                 SELECT id, lexemes, length FROM dc_dataset_bm25_chunks WHERE build_id=$3
             ), corpus AS (
                 SELECT n, avgdl FROM dc_dataset_bm25_corpus WHERE build_id=$3
             )",
        )
    } else {
        // Imported tables can change under the same build ID.
        format!(
            "lexical_rows AS MATERIALIZED (
                 SELECT data.id, {LEXEMES} AS lexemes FROM input CROSS JOIN {from} AS data
                 WHERE input.query IS NOT NULL
             ), documents AS MATERIALIZED (
                 SELECT doc.id, doc.lexemes, {LENGTH} AS length FROM lexical_rows AS doc
             ), corpus AS (
                 SELECT count(*) AS n, avg(length)::float8 AS avgdl FROM documents
             )"
        )
    };
    let sql = format!(
        include_str!("dataset_bm25.sql"),
        documents_and_corpus = documents_and_corpus,
        from = from,
        select = select,
    );
    let rows = if let Some(build) = indexed_build {
        db.query(&sql, &[&query, &limit, &build]).await
    } else {
        db.query(&sql, &[&query, &limit]).await
    };
    rows.map_err(source_error)
}

async fn ensure_index(db: &mut Object, from: &str, build: i32) -> Result<(), AppError> {
    const EXISTS: &str = "SELECT 1 FROM dc_dataset_bm25_corpus WHERE build_id=$1";
    if db
        .query_opt(EXISTS, &[&build])
        .await
        .map_err(source_error)?
        .is_some()
    {
        return Ok(());
    }
    let tx = db.transaction().await.map_err(source_error)?;
    // Serialize index creation with other readers and with build retirement.
    tx.query_opt(
        "SELECT 1 FROM dataset_builds WHERE id=$1 AND status='ready' AND table_name IS NOT NULL FOR UPDATE",
        &[&build],
    )
    .await
    .map_err(source_error)?
    .ok_or_else(|| AppError::Conflict("Dataset build is no longer available".into()))?;
    let inserted = tx
        .execute(
            "INSERT INTO dc_dataset_bm25_corpus (build_id) VALUES ($1) ON CONFLICT DO NOTHING",
            &[&build],
        )
        .await
        .map_err(source_error)?;
    if inserted != 0 {
        tx.execute(
            &format!(
                "INSERT INTO dc_dataset_bm25_chunks (build_id,id,lexemes,length)
                SELECT $1, data.id, doc.lexemes, {LENGTH} FROM {from} AS data
                CROSS JOIN LATERAL (SELECT {LEXEMES} AS lexemes OFFSET 0) AS doc"
            ),
            &[&build],
        )
        .await
        .map_err(source_error)?;
        tx.execute(
            "UPDATE dc_dataset_bm25_corpus AS c SET n=stats.n, avgdl=stats.avgdl
             FROM (SELECT count(*) AS n, COALESCE(avg(length), 0)::float8 AS avgdl
                   FROM dc_dataset_bm25_chunks WHERE build_id=$1) AS stats WHERE c.build_id=$1",
            &[&build],
        )
        .await
        .map_err(source_error)?;
    }
    tx.commit().await.map_err(source_error)
}
