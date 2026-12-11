use super::{
    dataset_search::{identifiers, DatasetQuery},
    source_error, top_k, unavailable, Database,
};
use crate::domain::{
    workspace::{
        cosine, evidence::captured_citation, EmbeddingRef, Material, Models, Researcher,
        ResearcherKind, SearchEmbedding,
    },
    AppError,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) async fn search(
    database: &Database,
    project: &str,
    researcher: &Researcher,
    query: &str,
    models: &Models,
    dataset_build: Option<i32>,
) -> Result<Vec<Material>, AppError> {
    let config = &researcher.config;
    if let Some(dataset) = dataset_id(researcher)? {
        let result = database
            .dataset_search_query(
                project,
                (dataset, dataset_build),
                DatasetQuery {
                    text: Some(query),
                    reference: None,
                    hybrid: researcher.kind == ResearcherKind::Hybrid,
                },
                config,
                models,
            )
            .await?;
        return Ok(dataset_materials(dataset, result));
    }
    search_table(database, project, config, models, TableQuery::Text(query)).await
}

fn dataset_materials(dataset: i32, result: super::dataset_search::DatasetSearch) -> Vec<Material> {
    let build = result.build_id.to_string();
    result
        .hits
        .into_iter()
        .map(|hit| {
            let key =
                serde_json::json!([dataset, hit.doc_id, hit.chunk_index, hit.id]).to_string();
            let citation = captured_citation(
                "dataset-chunk",
                &key,
                Some(&build),
                &hit.title,
                Some(&hit.source_id),
                &hit.body,
            );
            Material {
                title: hit.title,
                text: hit.body,
                origin: Some(hit.source_id),
                score: hit.score,
                citation: Some(citation),
            }
        })
        .collect()
}

enum TableQuery<'a> {
    Text(&'a str),
    Vector(&'a EmbeddingRef, Option<&'a str>),
}

pub(super) async fn search_with_vector(
    database: &Database,
    project: &str,
    researcher: &Researcher,
    models: &Models,
    embedding: &EmbeddingRef,
    query: Option<&str>,
) -> Result<Vec<Material>, AppError> {
    let config = &researcher.config;
    if let Some(dataset) = dataset_id(researcher)? {
        let build = pinned_build(config)?;
        let result = database
            .dataset_search_query(
                project,
                (dataset, Some(build)),
                DatasetQuery {
                    text: query,
                    reference: Some(embedding),
                    hybrid: researcher.kind == ResearcherKind::Hybrid,
                },
                config,
                models,
            )
            .await?;
        return Ok(dataset_materials(dataset, result));
    }
    search_table(database, project, config, models, TableQuery::Vector(embedding, query)).await
}

fn dataset_id(researcher: &Researcher) -> Result<Option<i32>, AppError> {
    let dataset = researcher.config["datasetId"]
        .as_i64()
        .and_then(|id| i32::try_from(id).ok());
    if dataset.is_none() && researcher.kind == ResearcherKind::Hybrid {
        return Err(unavailable("Hybrid search requires a dataset"));
    }
    Ok(dataset)
}

fn pinned_build(config: &Value) -> Result<i32, AppError> {
    config["citedDatasetBuild"].as_i64().and_then(|id| i32::try_from(id).ok())
        .ok_or_else(|| unavailable("Dataset had no ready build when this run started"))
}

pub(super) async fn search_embedding(
    database: &Database,
    project: &str,
    researcher: &Researcher,
) -> Result<SearchEmbedding, AppError> {
    let config = &researcher.config;
    if let Some(dataset) = dataset_id(researcher)? {
        let mut profile = database
            .dataset_embedding(project, dataset, pinned_build(config)?, config)
            .await?;
        profile.needs_text |= researcher.kind == ResearcherKind::Hybrid;
        return Ok(profile);
    }
    table(database, project, config).await?;
    Ok(SearchEmbedding {
        model: None, prefix: String::new(), needs_text: config["identifierSearch"].as_bool() != Some(false),
    })
}

async fn table<'a>(
    database: &Database, project: &str, config: &'a Value,
) -> Result<(&'a str, BTreeMap<String, i32>), AppError> {
    let pool = database.pool(project)?;
    let db = pool.get().await.map_err(source_error)?;
    let table = config["table"]
        .as_str()
        .ok_or_else(|| unavailable("Vector table is not configured"))?;
    let allowed = db
        .query_opt(
            "SELECT 1 FROM dc_legacy_sources WHERE table_name=$1",
            &[&table],
        )
        .await
        .map_err(source_error)?;
    if allowed.is_none() || !identifier(table) {
        return Err(unavailable(
            "Vector table is outside the imported dataset catalog",
        ));
    }
    let cols = db.query("SELECT attname::text, atttypmod FROM pg_attribute WHERE attrelid=to_regclass($1) AND attnum>0 AND NOT attisdropped",
        &[&format!("public.{table}")]).await.map_err(source_error)?;
    let cols: BTreeMap<String, i32> = cols
        .into_iter()
        .map(|col| (col.get(0), col.get(1)))
        .collect();
    column(&cols, config["titleColumn"].as_str().unwrap_or("title"))?;
    column(&cols, config["textColumn"].as_str().unwrap_or("body"))?;
    column(&cols, config["vectorColumn"].as_str().unwrap_or("embedding"))?;
    for name in [config["reducedColumn"].as_str(), config["idColumn"].as_str()].into_iter().flatten() {
        column(&cols, name)?;
    }
    Ok((table, cols))
}

async fn search_table(
    database: &Database, project: &str, config: &Value, models: &Models, query: TableQuery<'_>,
) -> Result<Vec<Material>, AppError> {
    let (table, cols) = table(database, project, config).await?;
    let pool = database.pool(project)?;
    let title = column(&cols, config["titleColumn"].as_str().unwrap_or("title"))?;
    let text = column(&cols, config["textColumn"].as_str().unwrap_or("body"))?;
    let vector = config["vectorColumn"].as_str().unwrap_or("embedding");
    let vector_column = column(&cols, vector)?;
    let reduced = config["reducedColumn"].as_str();
    let reduced_column = reduced.map(|name| column(&cols, name)).transpose()?;
    let id_column = config["idColumn"]
        .as_str()
        .map(|name| column(&cols, name))
        .transpose()?;
    let top = top_k(config, 3);
    let snippet = config["snippetChars"]
        .as_u64()
        .unwrap_or(1200)
        .clamp(100, 8000) as i32;
    let min = config["minScore"].as_f64().unwrap_or(0.72).clamp(0.0, 1.0);
    let values = match query {
        TableQuery::Text(text) => models.embed_cached(&[text.to_owned()]).await?.remove(0),
        TableQuery::Vector(reference, _) => models.read_embedding(reference).await?,
    };
    let needle = &values;
    if cols[vector] > 0 && cols[vector] as usize != needle.len() {
        return Err(unavailable(
            "Embedding dimensions do not match the vector dataset",
        ));
    }
    let full = literal(needle);
    let db = pool.get().await.map_err(source_error)?;
    let from = format!("public.\"{table}\"");
    let stored_source = if cols.contains_key("source_id") {
        "COALESCE(NULLIF(btrim(source_id::text),''),id::text)"
    } else {
        "id::text"
    };
    let rows = if let Some(reduced_col) = reduced_column {
        let dim = config["reducedDim"].as_u64()
            .or_else(|| reduced.and_then(|name| u64::try_from(cols[name]).ok())).unwrap_or(0) as usize;
        if dim == 0 || dim > needle.len() { return Err(unavailable("Invalid reduced embedding dimensions")); }
        let short = literal(&needle[..dim]);
        let sql = format!("SELECT title, body, source, 1-(v <=> $1::text::vector) AS score, row_id FROM (
            SELECT {title}::text AS title, left({text}::text,$3) AS body, {stored_source} AS source, {vector_column} AS v, id::text AS row_id FROM {from}
            WHERE {vector_column} IS NOT NULL AND {reduced_col} IS NOT NULL ORDER BY {reduced_col} <=> $2::text::vector LIMIT $4
        ) candidates ORDER BY v <=> $1::text::vector LIMIT $5");
        db.query(&sql, &[&full, &short, &(snippet + 1), &((top * 8) as i64), &(top as i64)]).await
    } else {
        let sql = format!("SELECT {title}::text, left({text}::text,$2), {stored_source}, 1-({vector_column} <=> $1::text::vector), id::text
            FROM {from} WHERE {vector_column} IS NOT NULL ORDER BY {vector_column} <=> $1::text::vector LIMIT $3");
        db.query(&sql, &[&full, &(snippet + 1), &(top as i64)]).await
    }.map_err(source_error)?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    if config["identifierSearch"].as_bool() != Some(false) {
        let query = match query {
            TableQuery::Text(query) | TableQuery::Vector(_, Some(query)) => query,
            TableQuery::Vector(_, None) => return Err(unavailable("Search requires the query text")),
        };
        let (terms, references) = identifiers(query);
        let select = format!(
            "SELECT {title}::text,left({text}::text,$2),{stored_source},id::text FROM {from}"
        );
        let literals = format!("{select} WHERE position(lower($1) in lower({title}::text))>0 OR position(lower($1) in lower({text}::text))>0 LIMIT 6");
        let append = |exact: Vec<tokio_postgres::Row>,
                      out: &mut Vec<Material>,
                      seen: &mut BTreeSet<String>| {
            for row in exact {
                let id: String = row.get(3);
                if seen.insert(id.clone()) {
                    out.push(table_material(
                        table,
                        &id,
                        row.get(0),
                        row.get(1),
                        row.get(2),
                        snippet as usize,
                        None,
                    ));
                }
            }
        };
        for term in terms.into_iter().take(16) {
            let exact = db
                .query(&literals, &[&term, &(snippet + 1)])
                .await
                .map_err(source_error)?;
            if exact.len() <= 5 {
                append(exact, &mut out, &mut seen);
            }
        }
        if let Some(id_column) = id_column {
            let sql =
                format!("{select} WHERE {id_column}::text=$1 OR {id_column}::text LIKE $3 LIMIT 2");
            for reference in references.into_iter().take(16) {
                let suffix = format!("%/{reference}");
                let exact = db
                    .query(&sql, &[&reference, &(snippet + 1), &suffix])
                    .await
                    .map_err(source_error)?;
                append(exact, &mut out, &mut seen);
            }
        }
    }
    let limit = top + out.len().min(3);
    for row in rows {
        if out.len() >= limit {
            break;
        }
        let score: f64 = row.get(3);
        if score < min {
            continue;
        }
        let id: String = row.get(4);
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(table_material(
            table,
            &id,
            row.get(0),
            row.get(1),
            row.get(2),
            snippet as usize,
            Some((score * 10_000.0).round() / 10_000.0),
        ));
    }
    out.truncate(limit);
    Ok(out)
}

fn table_material(
    table: &str,
    id: &str,
    title: String,
    body: String,
    origin: String,
    limit: usize,
    score: Option<f64>,
) -> Material {
    let (excerpt, clipped) = excerpt(&body, limit);
    let key = serde_json::json!([table, id]).to_string();
    let citation = captured_citation("table-excerpt", &key, None, &title, Some(&origin), excerpt);
    let text = if clipped {
        format!("{excerpt} …(이하 생략)")
    } else {
        excerpt.into()
    };
    Material {
        title,
        text,
        origin: Some(origin),
        score,
        citation: Some(citation),
    }
}

fn excerpt(text: &str, limit: usize) -> (&str, bool) {
    let mut units = 0;
    let Some(end) = text.char_indices().find_map(|(index, ch)| {
        units += ch.len_utf16();
        (units > limit).then_some(index)
    }) else {
        return (text, false);
    };
    let head = &text[..end];
    let floor = limit * 3 / 5;
    let mut chars = head.char_indices().peekable();
    let mut length = 0;
    let mut cut = None;
    while let Some((index, ch)) = chars.next() {
        if length >= floor
            && (ch == '\n'
                || (matches!(ch, '.' | '!' | '?' | '。')
                    && chars.peek().is_some_and(|(_, next)| next.is_whitespace())))
        {
            cut = Some(index + ch.len_utf8());
        }
        length += ch.len_utf16();
    }
    (head[..cut.unwrap_or(end)].trim_end(), true)
}

pub(super) async fn crawl(
    database: &Database,
    project: &str,
    researcher: &Researcher,
    query: &str,
    models: &Models,
) -> Result<Vec<Material>, AppError> {
    let db = database.pool(project)?.get().await.map_err(source_error)?;
    let rows = db.query("SELECT url, left(text,8000), embedding,idx::bigint FROM crawl_chunks WHERE researcher_id=$1 ORDER BY url,idx LIMIT 10000", &[&researcher.id]).await.map_err(source_error)?;
    drop(db);
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let vector = models.embed_cached(&[query.to_owned()]).await.ok();
    let words: Vec<_> = query
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect();
    let mut found = Vec::new();
    for row in rows {
        let url: String = row.get(0);
        let text: String = row.get(1);
        let embedding: Option<Vec<f64>> = row.get(2);
        let lower = text.to_lowercase();
        let overlap = words
            .iter()
            .filter(|word| lower.contains(word.as_str()))
            .count();
        let score = vector
            .as_ref()
            .zip(embedding)
            .and_then(|(a, b)| cosine(&a[0], &b));
        if overlap == 0 && !score.is_some_and(|score| score >= 0.55) {
            continue;
        }
        let index: i64 = row.get(3);
        let key = serde_json::json!([researcher.id, url, index]).to_string();
        let citation = captured_citation("archived-web-chunk", &key, None, &url, Some(&url), &text);
        found.push(Material {
            title: url.clone(),
            text,
            origin: Some(url),
            score: score.or(Some(overlap as f64)),
            citation: Some(citation),
        });
    }
    found.sort_by(|a, b| {
        b.score
            .unwrap_or_default()
            .total_cmp(&a.score.unwrap_or_default())
    });
    found.truncate(top_k(&researcher.config, 5));
    Ok(found)
}

fn identifier(name: &str) -> bool {
    name.len() <= 63
        && name.starts_with(|ch: char| ch.is_ascii_lowercase() || ch == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn column(columns: &BTreeMap<String, i32>, name: &str) -> Result<String, AppError> {
    if identifier(name) && columns.contains_key(name) {
        Ok(format!("\"{name}\""))
    } else {
        Err(unavailable("Invalid column in vector dataset"))
    }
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
