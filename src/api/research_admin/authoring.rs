mod assist;
mod checks;
mod run_data;

use super::{
    bad, db_error, integer, items, missing, read_config, required_text, validation, HttpError,
};
use crate::{domain::AppError, infra::database::Database};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use deadpool_postgres::GenericClient;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route(
            "/projects/{project}/api/admin/authoring/lint",
            post(assist::lint),
        )
        .route(
            "/projects/{project}/api/admin/authoring/neighbors",
            post(assist::neighbors),
        )
        .route(
            "/projects/{project}/api/admin/authoring/profile",
            post(assist::profile),
        )
        .route(
            "/projects/{project}/api/admin/authoring/suggest",
            post(assist::suggest),
        )
        .route(
            "/projects/{project}/api/admin/authoring/queries/generate",
            post(assist::generate),
        )
        .route(
            "/projects/{project}/api/admin/authoring/stats",
            get(run_data::stats),
        )
        .route(
            "/projects/{project}/api/admin/authoring/embedding-check",
            post(checks::embedding_check),
        )
        .route(
            "/projects/{project}/api/admin/authoring/checks",
            get(checks::list).post(checks::start),
        )
        .route(
            "/projects/{project}/api/admin/authoring/checks/estimate",
            post(checks::estimate),
        )
        .route(
            "/projects/{project}/api/admin/authoring/checks/{id}",
            get(checks::get_check),
        )
        .route(
            "/projects/{project}/api/admin/authoring/checks/{id}/cancel",
            post(checks::cancel),
        )
        .route(
            "/projects/{project}/api/admin/authoring/checks/{id}/rerun",
            post(checks::rerun),
        )
        .route(
            "/projects/{project}/api/admin/routing-queries",
            get(list_queries).post(create_queries),
        )
        .route(
            "/projects/{project}/api/admin/routing-queries/{id}",
            delete(delete_query).put(update_query),
        )
        .route(
            "/projects/{project}/api/admin/routing-queries/import",
            post(import_queries),
        )
        .route(
            "/projects/{project}/api/admin/routing-queries/candidates",
            get(run_data::candidates),
        )
        .route(
            "/projects/{project}/api/admin/routing-queries/from-run",
            post(run_data::from_run),
        )
        .route(
            "/projects/{project}/api/admin/routing-findings",
            get(list_findings).post(create_finding),
        )
        .route(
            "/projects/{project}/api/admin/routing-findings/{id}",
            delete(delete_finding).put(update_finding),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryFilter {
    researcher_id: String,
    include_common: Option<String>,
}

async fn list_queries(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<QueryFilter>,
) -> Result<Json<Vec<Value>>, HttpError> {
    let id = match query.researcher_id.as_str() {
        "common" => None,
        id => Some(
            id.parse::<i32>()
                .map_err(|_| bad("researcherId must be an integer or common"))?,
        ),
    };
    let include_common = query
        .include_common
        .as_deref()
        .is_some_and(|v| matches!(v, "1" | "true"));
    Ok(Json(queries(&db, &project, id, include_common).await?))
}

async fn queries(
    db: &Database,
    project: &str,
    id: Option<i32>,
    include_common: bool,
) -> Result<Vec<Value>, AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    let id = id.map(|id| id.to_string());
    let rows = conn
        .query(
            "SELECT body FROM dc_routing_authoring WHERE collection='queries' AND
        ((body->>'researcherId')=$1 OR (($1 IS NULL OR $2) AND (body->>'researcherId') IS NULL))
        ORDER BY (body->>'researcherId') IS NULL,id",
            &[&id, &include_common],
        )
        .await
        .map_err(db_error)?;
    Ok(rows.into_iter().map(|row| row.get(0)).collect())
}

fn normalize_query(body: &Value) -> Result<Value, AppError> {
    let text = query_text(body)?;
    let kind = pick(
        body,
        "kind",
        None,
        &[
            "positive",
            "neighbor",
            "unrelated",
            "real",
            "imported",
            "manual",
            "log",
        ],
    )?;
    let purpose = pick(body, "purpose", Some("tune"), &["tune", "verify"])?;
    let expect = pick(body, "expect", None, &["select", "avoid"])?;
    let source = body.get("source").cloned().unwrap_or_else(|| json!({}));
    if !source.is_object() {
        return Err(bad("source must be an object"));
    }
    Ok(
        json!({"researcherId":validation::optional_id(body,"researcherId")?, "text":text,
        "kind":kind, "purpose":purpose,"expect":expect,"expectedOthers":validation::id_list(body,"expectedOthers")?,"source":source}),
    )
}

async fn create_queries(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Vec<Value>>), HttpError> {
    let entries = if let Some(rows) = body.as_array() {
        rows.clone()
    } else {
        vec![body]
    };
    if entries.len() > 1000 {
        return Err(bad("At most 1000 queries per request").into());
    }
    let normalized: Vec<_> = entries
        .iter()
        .map(normalize_query)
        .collect::<Result<_, _>>()?;
    let created = insert_queries(&db, &project, normalized, false).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn insert_queries(
    db: &Database,
    project: &str,
    rows: Vec<Value>,
    deduplicate: bool,
) -> Result<Vec<Value>, AppError> {
    let mut conn = db.pool(project)?.get().await.map_err(db_error)?;
    let tx = conn.transaction().await.map_err(db_error)?;
    let state: Value = tx
        .query_one("SELECT config FROM dc_workspace WHERE id=1 FOR UPDATE", &[])
        .await
        .map_err(db_error)?
        .get(0);
    let mut created = Vec::new();
    for row in rows {
        if let Some(id) = integer(&row["researcherId"]) {
            if !items(&state["researchers"]).iter().any(|r| r["id"] == id) {
                return Err(missing("researcher not found"));
            }
        }
        if deduplicate {
            let owner = integer(&row["researcherId"]).map(|i| i.to_string());
            let text = row["text"].as_str().unwrap_or_default();
            if tx.query_opt("SELECT 1 FROM dc_routing_authoring WHERE collection='queries' AND (body->>'researcherId') IS NOT DISTINCT FROM $1 AND body->>'text'=$2 LIMIT 1",
                &[&owner,&text]).await.map_err(db_error)?.is_some() { continue; }
        }
        created.push(new_record(&tx, "queries", row).await?);
    }
    tx.commit().await.map_err(db_error)?;
    Ok(created)
}

async fn import_queries(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Vec<Value>>), HttpError> {
    let set = required_text(&body, "set")?;
    let target = validation::optional_id(&body, "researcherId")?;
    let convert = |item: &Value| -> Result<Value, AppError> {
        normalize_query(
            &json!({"researcherId":target,"text":item["text"],"kind":"imported",
            "purpose":item["purpose"].as_str().unwrap_or("tune"),"expect":item["expect"],
            "expectedOthers":items(&item["expectedOthers"]),"source":{"generator":"import","set":set}}),
        )
    };
    let input = if body["format"] == "route-eval-set" {
        let config = read_config(&db, &project).await?;
        let researchers = items(&config["researchers"]);
        let target_row = if let Some(id) = target {
            Some(
                researchers
                    .iter()
                    .find(|r| r["id"] == id)
                    .ok_or_else(|| missing("researcher not found"))?,
            )
        } else {
            None
        };
        let entries = validation::optional_list(&body, "entries")?;
        if entries.len() > 5000 {
            return Err(bad("At most 5000 import items").into());
        }
        let matches = |fragments: &[Value], name: &str| {
            fragments
                .iter()
                .filter_map(Value::as_str)
                .any(|piece| !piece.is_empty() && name.contains(piece))
        };
        let mut result = Vec::new();
        for item in entries {
            let topics = validation::optional_list(item, "topics")?;
            let allowed = validation::optional_list(item, "allowed")?;
            let purpose = if item["set"] == "calibration" {
                "tune"
            } else {
                "verify"
            };
            let mut expectation = "avoid";
            if let Some(row) = target_row {
                let name = row["name"].as_str().unwrap_or_default();
                if topics.iter().any(|topic| matches(items(topic), name)) {
                    expectation = "select";
                } else if matches(allowed, name) {
                    continue;
                }
            } else if !topics.is_empty() {
                continue;
            }
            let other: Vec<_> = researchers
                .iter()
                .filter(|r| {
                    integer(&r["id"]) != target
                        && topics.iter().any(|topic| {
                            matches(items(topic), r["name"].as_str().unwrap_or_default())
                        })
                })
                .map(|r| &r["id"])
                .collect();
            result.push(convert(&json!({"text":item["query"],"expect":expectation,"purpose":purpose,"expectedOthers":other}))?);
        }
        result
    } else {
        let items = validation::optional_list(&body, "items")?;
        if items.len() > 5000 {
            return Err(bad("At most 5000 import items").into());
        }
        items.iter().map(convert).collect::<Result<_, _>>()?
    };
    Ok((
        StatusCode::CREATED,
        Json(insert_queries(&db, &project, input, true).await?),
    ))
}

async fn update_query(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    let mut patch = json!({});
    if body.get("text").is_some() {
        patch["text"] = json!(query_text(&body)?);
    }
    if body.get("purpose").is_some() {
        patch["purpose"] = json!(pick(&body, "purpose", None, &["tune", "verify"])?);
    }
    if body.get("expect").is_some() {
        patch["expect"] = json!(pick(&body, "expect", None, &["select", "avoid"])?);
    }
    if body.get("expectedOthers").is_some() {
        patch["expectedOthers"] = json!(validation::id_list(&body, "expectedOthers")?);
    }
    Ok(Json(
        update_record(&db, &project, "queries", id, patch).await?,
    ))
}

async fn delete_query(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, HttpError> {
    remove_record(&db, &project, "queries", id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct FindingFilter {
    target_kind: Option<String>,
    target_id: Option<i32>,
    status: Option<String>,
}

async fn list_findings(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<FindingFilter>,
) -> Result<Json<Vec<Value>>, HttpError> {
    if query
        .target_kind
        .as_ref()
        .is_some_and(|v| !matches!(v.as_str(), "researcher" | "group" | "router"))
        || query
            .status
            .as_ref()
            .is_some_and(|v| !matches!(v.as_str(), "open" | "applied" | "disproved"))
    {
        return Err(bad("Invalid finding filters").into());
    }
    Ok(Json(findings(&db, &project, query).await?))
}

async fn findings(
    db: &Database,
    project: &str,
    query: FindingFilter,
) -> Result<Vec<Value>, AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    let id = query.target_id.map(|id| id.to_string());
    let rows = conn
        .query(
            "SELECT body FROM dc_routing_authoring WHERE collection='findings'
        AND ($1::text IS NULL OR body#>>'{target,kind}'=$1)
        AND ($2::text IS NULL OR body#>>'{target,id}'=$2)
        AND ($3::text IS NULL OR body->>'status'=$3) ORDER BY id DESC",
            &[&query.target_kind, &id, &query.status],
        )
        .await
        .map_err(db_error)?;
    Ok(rows.into_iter().map(|row| row.get(0)).collect())
}

async fn create_finding(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let kind = pick(
        &body["target"],
        "kind",
        None,
        &["researcher", "group", "router"],
    )?;
    let id = integer(&body["target"]["id"]).ok_or_else(|| bad("target.id must be an integer"))?;
    let settings = body["settings"].clone();
    if !(settings.is_null() || settings.is_object()) {
        return Err(bad("settings must be an object or null").into());
    }
    let value = json!({"target":{"kind":kind,"id":id},"observation":observation(&body)?,
        "evidence":evidence(&body)?,"settings":settings,"author":validation::optional_text(&body,"author","")?,
        "status":pick(&body,"status",Some("open"),&["open","applied","disproved"])?});
    let mut conn = db.pool(&project)?.get().await.map_err(db_error)?;
    let tx = conn.transaction().await.map_err(db_error)?;
    let created = new_record(&tx, "findings", value).await?;
    tx.commit().await.map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update_finding(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    let mut patch = json!({});
    if body.get("observation").is_some() {
        patch["observation"] = json!(observation(&body)?);
    }
    if body.get("evidence").is_some() {
        patch["evidence"] = evidence(&body)?;
    }
    if body.get("author").is_some() {
        patch["author"] = json!(validation::optional_text(&body, "author", "")?);
    }
    if body.get("status").is_some() {
        patch["status"] = json!(pick(
            &body,
            "status",
            None,
            &["open", "applied", "disproved"]
        )?);
    }
    Ok(Json(
        update_record(&db, &project, "findings", id, patch).await?,
    ))
}

async fn delete_finding(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, HttpError> {
    remove_record(&db, &project, "findings", id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn new_record(
    conn: &impl GenericClient,
    collection: &str,
    mut body: Value,
) -> Result<Value, AppError> {
    let key = format!("authoring-{collection}");
    let row = conn.query_one("INSERT INTO dc_research_admin_ids(collection,last_id)
        VALUES($1,(SELECT coalesce(max(id),0)+1 FROM dc_routing_authoring WHERE collection=$2))
        ON CONFLICT(collection) DO UPDATE SET last_id=dc_research_admin_ids.last_id+1 RETURNING last_id,clock_timestamp()::text",
        &[&key,&collection]).await.map_err(db_error)?;
    let id: i32 = row.get(0);
    let time: String = row.get(1);
    body["id"] = json!(id);
    body["createdAt"] = json!(time);
    if collection == "findings" {
        body["updatedAt"] = json!(time);
    }
    conn.execute(
        "INSERT INTO dc_routing_authoring (collection,id,body) VALUES ($1,$2,$3::jsonb)",
        &[&collection, &id, &body],
    )
    .await
    .map_err(db_error)?;
    Ok(body)
}

async fn update_record(
    db: &Database,
    project: &str,
    collection: &str,
    id: i32,
    patch: Value,
) -> Result<Value, AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    Ok(conn.query_opt("UPDATE dc_routing_authoring SET body=body || $3::jsonb
        || CASE WHEN $1='findings' THEN jsonb_build_object('updatedAt',clock_timestamp()) ELSE '{}'::jsonb END
        WHERE collection=$1 AND id=$2 RETURNING body",&[&collection,&id,&patch])
        .await.map_err(db_error)?.ok_or_else(||missing("not found"))?.get(0))
}

async fn remove_record(
    db: &Database,
    project: &str,
    collection: &str,
    id: i32,
) -> Result<(), AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    let deleted = conn
        .execute(
            "DELETE FROM dc_routing_authoring WHERE collection=$1 AND id=$2",
            &[&collection, &id],
        )
        .await
        .map_err(db_error)?;
    if deleted == 0 {
        return Err(missing("not found"));
    }
    Ok(())
}

async fn record(
    db: &Database,
    project: &str,
    collection: &str,
    id: i32,
) -> Result<Value, AppError> {
    let conn = db.pool(project)?.get().await.map_err(db_error)?;
    Ok(conn
        .query_opt(
            "SELECT body FROM dc_routing_authoring WHERE collection=$1 AND id=$2",
            &[&collection, &id],
        )
        .await
        .map_err(db_error)?
        .ok_or_else(|| missing("not found"))?
        .get(0))
}

fn pick<'a>(
    body: &'a Value,
    field: &str,
    default: Option<&'static str>,
    allowed: &[&str],
) -> Result<&'a str, AppError> {
    let value = body.get(field).map_or(default, |value| value.as_str());
    value
        .filter(|value| allowed.contains(value))
        .ok_or_else(|| bad(format!("Invalid {field}")))
}

fn query_text(body: &Value) -> Result<String, AppError> {
    let text = required_text(body, "text")?;
    if text.chars().count() > 2000 {
        return Err(bad("text may contain at most 2000 characters"));
    }
    Ok(text)
}

fn observation(body: &Value) -> Result<String, AppError> {
    let text = required_text(body, "observation")?;
    if text.chars().count() > 10000 {
        return Err(bad("observation may contain at most 10000 characters"));
    }
    Ok(text)
}

fn evidence(body: &Value) -> Result<Value, AppError> {
    let input = body.get("evidence").cloned().unwrap_or_else(|| json!({}));
    if !input.is_object() {
        return Err(bad("evidence must be an object"));
    }
    let run_ids = validation::optional_list(&input, "runIds")?
        .iter()
        .map(|value| {
            integer(value)
                .map(|_| value.clone())
                .or_else(|| {
                    value
                        .as_str()
                        .and_then(|text| uuid::Uuid::parse_str(text).ok().map(|_| value.clone()))
                })
                .ok_or_else(|| bad("runIds must contain execution IDs"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let queries = validation::text_list(&input, "queries")?;
    let reports = validation::text_list(&input, "reports")?;
    Ok(json!({"runIds":run_ids,"queries":queries,"reports":reports}))
}
