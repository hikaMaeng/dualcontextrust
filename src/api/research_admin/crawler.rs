use super::{db_error, items, missing, read_config, HttpError};
use crate::{domain::AppError, infra::database::Database};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Database>> {
    Router::new().route(
        "/projects/{project}/api/admin/researchers/{id}/crawl",
        get(status).post(start).delete(clear),
    )
}

async fn crawler(db: &Database, project: &str, id: i32) -> Result<Value, AppError> {
    let config = read_config(db, project).await?;
    items(&config["researchers"])
        .iter()
        .find(|r| r["id"] == id && r["type"] == "crawler")
        .map(|r| r["config"].clone())
        .ok_or_else(|| missing("not a crawler researcher"))
}

async fn status(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<Json<Value>, HttpError> {
    crawler(&db, &project, id).await?;
    let conn = db.pool(&project)?.get().await.map_err(db_error)?;
    let local=conn.query_opt("SELECT body-'cache'-'vectors'-'embedding' FROM dc_routing_authoring WHERE collection='crawl' AND id=$1",&[&id]).await.map_err(db_error)?;
    if let Some(row) = local {
        return Ok(Json(row.get(0)));
    }
    let mut state = idle();
    if db.is_migrated(&project) {
        let row = conn
            .query_one(
                "SELECT count(DISTINCT url), count(*) FROM crawl_chunks WHERE researcher_id=$1",
                &[&id],
            )
            .await
            .map_err(db_error)?;
        let pages: i64 = row.get(0);
        let chunks: i64 = row.get(1);
        if pages > 0 {
            state["status"] = json!("ok");
            state["pages"] = json!(pages);
            state["chunks"] = json!(chunks);
        }
    }
    Ok(Json(state))
}

async fn start(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<(StatusCode, Json<Value>), HttpError> {
    let config = crawler(&db, &project, id).await?;
    if items(&config["startUrls"]).is_empty() {
        return Err(AppError::BadRequest("startUrls is required".into()).into());
    }
    if !db.start_admin_crawl(&project, id, config).await? {
        return Err(AppError::BadRequest("crawl is already running".into()).into());
    }
    Ok((StatusCode::ACCEPTED, Json(json!({"status":"running"}))))
}

async fn clear(
    State(db): State<Arc<Database>>,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, HttpError> {
    crawler(&db, &project, id).await?;
    let conn = db.pool(&project)?.get().await.map_err(db_error)?;
    let mut state = idle();
    state["cache"] = json!([]);
    let changed = conn
        .execute(
            "INSERT INTO dc_routing_authoring(collection,id,body) VALUES ('crawl',$1,$2)
        ON CONFLICT(collection,id) DO UPDATE SET body=EXCLUDED.body
        WHERE dc_routing_authoring.body->>'status'<>'running'",
            &[&id, &state],
        )
        .await
        .map_err(db_error)?;
    if changed == 0 {
        return Err(AppError::Conflict("crawl is running".into()).into());
    }
    Ok(StatusCode::NO_CONTENT)
}

fn idle() -> Value {
    json!({"status":"idle","running":false,"pages":0,"chunks":0,"finishedAt":null,"error":null})
}
