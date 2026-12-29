use super::{database_error, format, AdminError, State};
use crate::{
    domain::workspace::{self, RunRequest, RunSource, Store},
    infra::database::Runs,
};
use axum::{
    extract::{Path, Query, RawQuery, State as Extract},
    http::{header, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{borrow::Cow, collections::BTreeSet, convert::Infallible};

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;
type Feed = std::sync::Weak<watch::Sender<Arc<Value>>>;

#[derive(Default)]
pub(super) struct Shared {
    feeds: Mutex<HashMap<(String, i64), Feed>>,
    histories: Mutex<HashMap<String, Arc<tokio::sync::Mutex<super::history::History>>>>,
}

#[derive(Default)]
struct Search {
    researchers: Vec<String>,
    procedures: Vec<String>,
    query: String,
    semantic: bool,
    page: i64,
    size: i64,
}

fn parse_search(raw: Option<&str>) -> Result<Search, AdminError> {
    let mut url = reqwest::Url::parse("http://localhost").expect("valid static URL");
    url.set_query(raw);
    let mut parameters = Search {
        page: 1,
        size: 20,
        ..Default::default()
    };
    let mut seen = BTreeSet::new();
    for (name, value) in url.query_pairs() {
        if !matches!(name.as_ref(), "researcher" | "procedure") && !seen.insert(name.to_string()) {
            return Err(AdminError::bad(format!("{name} must be a single value")));
        }
        match name.as_ref() {
            "page" if !value.is_empty() => parameters.page = positive_number(value)?,
            "pageSize" if !value.is_empty() => parameters.size = positive_number(value)?,
            "q" => parameters.query = value.trim().into(),
            "mode" if value == "semantic" => parameters.semantic = true,
            "mode" if value != "keyword" => {
                return Err(AdminError::bad("mode must be keyword or semantic"))
            }
            "researcher" => parameters.researchers.push(value.into_owned()),
            "procedure" => parameters.procedures.push(value.into_owned()),
            _ => {}
        }
    }
    if parameters.size > 100 {
        return Err(AdminError::bad("pageSize must be between 1 and 100"));
    }
    if parameters.page > 9_007_199_254_740_991
        || parameters.page.checked_mul(parameters.size).is_none()
    {
        return Err(AdminError::bad("page is out of range"));
    }
    if parameters.query.chars().count() > 500 {
        return Err(AdminError::bad("q must be at most 500 characters"));
    }
    for names in [&mut parameters.researchers, &mut parameters.procedures] {
        if names.len() > 50
            || names
                .iter()
                .any(|name| name.is_empty() || name.chars().count() > 200)
        {
            return Err(AdminError::bad(
                "researcher/procedure: at most 50 non-empty names of up to 200 characters each",
            ));
        }
        names.sort_unstable();
        names.dedup();
    }
    Ok(parameters)
}

fn positive_number(value: Cow<'_, str>) -> Result<i64, AdminError> {
    if value.bytes().all(|c| c.is_ascii_digit()) {
        if let Ok(value) = value.parse::<i64>() {
            if value > 0 {
                return Ok(value);
            }
        }
    }
    Err(AdminError::bad("Expected a positive integer"))
}

// Each row aligns its Rust/archived representation before applying the common list filters.
fn list_source(archive: bool) -> String {
    let native = r#"
    SELECT a.number AS id,r.created_at,r.request->>'query' AS query,
        CASE WHEN failure IS NOT NULL OR snapshot#>>'{termination,result,context_error}' IS NOT NULL THEN 'error'
             WHEN snapshot->>'termination' IS NOT NULL THEN 'ok' ELSE 'running' END AS status,
        greatest(0,(extract(epoch FROM coalesce(a.finished_at,
            CASE WHEN failure IS NULL AND snapshot->>'termination' IS NULL THEN now() ELSE r.created_at END)-r.created_at)*1000)::bigint) AS duration,
        CASE WHEN request->>'source'='mcp' THEN 'mcp' ELSE 'test' END AS source,
        CASE WHEN request->>'source'='mcp' THEN request->>'effort' END AS effort,
        ARRAY(SELECT DISTINCT p->>'researcher' FROM jsonb_array_elements(coalesce(snapshot#>'{termination,result,pairs}','[]')) p WHERE p->>'researcher' IS NOT NULL) AS researchers,
        ARRAY(SELECT DISTINCT p->>'procedure' FROM jsonb_array_elements(coalesce(snapshot#>'{termination,result,pairs}','[]')) p WHERE p->>'procedure' IS NOT NULL) AS procedures,
        to_tsvector('public.korean',public.dc_search_text(request->>'query')) AS search_tsv,
        false AS archived,a.query_embedding,a.embedding_key,
        snapshot#>'{termination,result,usage}' AS usage
    FROM dc_admin_runs a JOIN dc_runs r ON r.id=a.run_id
    WHERE NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)
    "#;
    if !archive {
        return native.into();
    }
    format!("{native} UNION ALL
        SELECT id::bigint,created_at,query,status,duration_ms,source,effort,
               researcher_names,procedure_names,search_tsv,true,query_embedding,embedding_key,usage
        FROM augment_runs r WHERE NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=r.id)")
}

pub(super) async fn list(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>, AdminError> {
    let search = parse_search(raw.as_deref())?;
    let source = list_source(Runs(&state.db).has_archive(&project));
    let mut vector: Option<Vec<f64>> = None;
    let mut model = String::new();
    let mut archive_scores = json!({});
    // Serialize profile changes through the SELECT, not just the batch updates.
    let mut history_guard = None;
    if search.semantic && !search.query.is_empty() {
        let history = state
            .shared
            .histories
            .lock()
            .unwrap()
            .entry(project.clone())
            .or_default()
            .clone();
        let mut guard = history.lock_owned().await;
        let settings = state.db.settings(&project).await?;
        let inference = workspace::models(&*state.db, &project, &settings.config.ai).await?;
        let (key, v, scores) = guard
            .prepare(&state, &project, &inference, &search.query)
            .await?;
        model = key;
        vector = Some(v);
        archive_scores = scores;
        history_guard = Some(guard);
    }
    let similarity = "CASE WHEN archived THEN ($8::jsonb->>id::text)::float8
        WHEN embedding_key=$5 AND array_length(query_embedding,1)=array_length($4::float8[],1)
        THEN 1-(query_embedding::vector <=> $4::float8[]::vector) END";
    let query = format!("WITH runs AS ({source}), selected AS (
        SELECT *, CASE WHEN $4::float8[] IS NOT NULL THEN {similarity}
                         WHEN $3 <> '' THEN ts_rank(search_tsv,plainto_tsquery('public.korean',public.dc_search_text($3)))::float8 END AS score
        FROM runs WHERE (cardinality($1::text[])=0 OR researchers && $1)
          AND (cardinality($2::text[])=0 OR procedures && $2)
          AND CASE WHEN $4 IS NOT NULL THEN ({similarity}) >= 0.8
                   WHEN $3 <> '' THEN search_tsv @@ plainto_tsquery('public.korean',public.dc_search_text($3)) ELSE true END
    ), page AS (
        SELECT * FROM selected ORDER BY CASE WHEN $4 IS NOT NULL THEN score END DESC NULLS LAST,id DESC LIMIT $6 OFFSET $7
    )
    SELECT (SELECT count(*) FROM selected),
        coalesce((SELECT jsonb_agg(to_jsonb(page)-'search_tsv'-'query_embedding'-'embedding_key'
            ORDER BY CASE WHEN $4 IS NOT NULL THEN score END DESC NULLS LAST,id DESC) FROM page),'[]'::jsonb)");
    let db = state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?;
    let offset = (search.page - 1) * search.size;
    let row = db
        .query_one(
            &query,
            &[
                &search.researchers,
                &search.procedures,
                &search.query,
                &vector,
                &model,
                &search.size,
                &offset,
                &archive_scores,
            ],
        )
        .await
        .map_err(database_error)?;
    drop(history_guard);
    let raw: Value = row.get(1);
    let items: Vec<_> = array(&raw).iter().map(|entry| {
        let mut result = json!({"id":entry["id"],"createdAt":entry["created_at"],"query":entry["query"],
            "status":entry["status"],"durationMs":entry["duration"],"source":entry["source"],
            "effort":entry["effort"],"researchers":entry["researchers"],"procedures":entry["procedures"]});
        if !entry["usage"].is_null() {
            result["tokens"] = format::token_summary(&entry["usage"]);
        }
        if !search.query.is_empty() && !entry["score"].is_null() {
            result["match"] = json!({"by":if vector.is_some() {"semantic"} else {"keyword"},"score":entry["score"]});
        }
        result
    }).collect();
    Ok(Json(
        json!({"items":items,"total":row.get::<_,i64>(0),"page":search.page,"pageSize":search.size}),
    ))
}

pub(super) async fn filters(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
) -> Result<Json<Value>, AdminError> {
    let source = list_source(Runs(&state.db).has_archive(&project));
    let query = format!("WITH runs AS ({source})
      SELECT ARRAY(SELECT name FROM (SELECT DISTINCT unnest(researchers) AS name FROM runs) t ORDER BY name COLLATE \"C\"),
             ARRAY(SELECT name FROM (SELECT DISTINCT unnest(procedures) AS name FROM runs) t ORDER BY name COLLATE \"C\")");
    let db = state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?;
    let row = db.query_one(&query, &[]).await.map_err(database_error)?;
    Ok(Json(
        json!({"researchers":row.get::<_,Vec<String>>(0),"procedures":row.get::<_,Vec<String>>(1)}),
    ))
}

pub(super) async fn read_detail(
    state: &State,
    project: &str,
    id: i64,
) -> Result<Value, AdminError> {
    let db = state
        .db
        .pool(project)?
        .get()
        .await
        .map_err(database_error)?;
    if let Some(row) = db.query_opt("SELECT r.request,r.snapshot,r.failure,to_jsonb(r.created_at),
      greatest(0,(extract(epoch FROM coalesce(a.finished_at, CASE WHEN r.failure IS NULL
        AND r.snapshot->>'termination' IS NULL THEN now() ELSE r.created_at END)-r.created_at)*1000)::bigint),
        run_activity_brief(a.activity)
      FROM dc_admin_runs a JOIN dc_runs r ON r.id=a.run_id WHERE a.number=$1
        AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)", &[&id]).await.map_err(database_error)? {
        return Ok(format::native(id,row.get(0),row.get(1),row.get(2),row.get(3),row.get(4),row.get(5)));
    }
    let legacy = i32::try_from(id)
        .ok()
        .filter(|_| Runs(&state.db).has_archive(project))
        .ok_or_else(AdminError::missing)?;
    let row = db.query_opt("SELECT to_jsonb(r),ARRAY(SELECT key FROM augment_run_nodes WHERE run_id=r.id ORDER BY key)
      FROM augment_runs r WHERE r.id=$1 AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=r.id)", &[&legacy])
        .await.map_err(database_error)?.ok_or_else(AdminError::missing)?;
    Ok(format::legacy(row.get(0), row.get(1)))
}

pub(super) async fn detail(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i64)>,
) -> Result<Json<Value>, AdminError> {
    Ok(Json(read_detail(&state, &project, id).await?))
}

async fn native_id(state: &State, project: &str, id: i64) -> Result<Option<String>, AdminError> {
    let db = state
        .db
        .pool(project)?
        .get()
        .await
        .map_err(database_error)?;
    Ok(db
        .query_opt(
            "SELECT run_id FROM dc_admin_runs a WHERE number=$1
      AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)",
            &[&id],
        )
        .await
        .map_err(database_error)?
        .map(|row| row.get(0)))
}

pub(super) async fn node(
    Extract(state): Extract<State>,
    Path((project, id, key)): Path<(String, i64, String)>,
) -> Result<Json<Value>, AdminError> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'_' | b'.' | b'-'))
    {
        return Err(AdminError::bad("invalid key"));
    }
    if let Some(run) = native_id(&state, &project, id).await? {
        let detail = read_detail(&state, &project, id).await?;
        let db = state
            .db
            .pool(&project)?
            .get()
            .await
            .map_err(database_error)?;
        let activity = db
            .query_one(
                "SELECT activity FROM dc_admin_runs WHERE run_id=$1",
                &[&run],
            )
            .await
            .map_err(database_error)?
            .get(0);
        return format::node(&detail, &activity, &key)
            .map(Json)
            .ok_or_else(AdminError::missing);
    }
    let legacy = i32::try_from(id)
        .ok()
        .filter(|_| Runs(&state.db).has_archive(&project))
        .ok_or_else(AdminError::missing)?;
    let db = state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?;
    let row = db
        .query_opt(
            "SELECT detail FROM augment_run_nodes n WHERE run_id=$1 AND key=$2
       AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=n.run_id)",
            &[&legacy, &key],
        )
        .await
        .map_err(database_error)?
        .ok_or_else(AdminError::missing)?;
    Ok(Json(row.get(0)))
}

async fn subscribe(
    state: &State,
    project: &str,
    id: i64,
) -> Result<watch::Receiver<Arc<Value>>, AdminError> {
    let key = (project.to_string(), id);
    if let Some(tx) = state
        .shared
        .feeds
        .lock()
        .unwrap()
        .get(&key)
        .and_then(Feed::upgrade)
        .filter(|tx| tx.receiver_count() > 0)
    {
        return Ok(tx.subscribe());
    }
    let initial = read_detail(state, project, id).await?;
    let running = initial["status"] == "running";
    let (tx, rx) = watch::channel(Arc::new(initial));
    if running {
        // A completed run never needs a listener. Bridge the initial read/subscription gap
        // immediately on an existing feed, or on sync once LISTEN is established.
        let (mut changes, mut reconcile) = state.db.ui_changes(Some(project));
        let native = native_id(state, project, id).await?;
        let topic = native.map(|key| format!("detail:{key}"));
        let mut feeds = state.shared.feeds.lock().unwrap();
        if let Some(existing) = feeds
            .get(&key)
            .and_then(Feed::upgrade)
            .filter(|tx| tx.receiver_count() > 0)
        {
            return Ok(existing.subscribe());
        }
        feeds.retain(|_, f| f.strong_count() > 0);
        let tx = Arc::new(tx);
        feeds.insert(key.clone(), Arc::downgrade(&tx));
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tx.closed() => break,
                    _ = std::future::ready(()), if reconcile => reconcile = false,
                    message = changes.recv() => match message {
                        // Offline is emitted on a failed LISTEN attempt. Reconcile until the
                        // connection recovers, including for synchronous augment waiters.
                        Ok(key) if matches!(key.as_str(), "sync" | "offline") || topic.as_ref() == Some(&key) => (),
                        Ok(_) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => (),
                    }
                }
                let Ok(next) = read_detail(&state, &key.0, id).await else {
                    break;
                };
                let terminal = next["status"] != "running";
                tx.send_if_modified(|last| {
                    if !terminal
                        && last.as_object().is_some_and(|o| {
                            o.len() == next.as_object().map_or(0, |v| v.len())
                                && o.iter()
                                    .all(|(k, v)| k == "durationMs" || next.get(k) == Some(v))
                        })
                    {
                        return false;
                    }
                    *last = Arc::new(next);
                    true
                });
                if terminal {
                    break;
                }
            }
        });
    }
    Ok(rx)
}

pub(super) async fn events(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i64)>,
) -> Result<Response, AdminError> {
    let feed = subscribe(&state, &project, id).await?;
    let data = stream::unfold((feed, true), |(mut rx, first)| async move {
        if !first && rx.changed().await.is_err() {
            return None;
        }
        let current = rx.borrow_and_update().clone();
        let event = Event::default().data(current.to_string());
        Some((Ok::<_, Infallible>(event), (rx, false)))
    });
    Ok((
        [("x-accel-buffering", "no")],
        Sse::new(data).keep_alive(KeepAlive::default()),
    )
        .into_response())
}

pub(super) async fn cancel(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i64)>,
) -> Result<(StatusCode, Json<Value>), AdminError> {
    let native = native_id(&state, &project, id)
        .await?
        .ok_or_else(AdminError::missing)?;
    if !Runs(&state.db).cancel(&project, &native).await? {
        return Err(AdminError::missing());
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"runId":id,"status":"cancelling"})),
    ))
}

pub(super) async fn delete(
    Extract(state): Extract<State>,
    Path((project, id)): Path<(String, i64)>,
) -> Result<StatusCode, AdminError> {
    let value = match read_detail(&state, &project, id).await {
        Ok(value) => value,
        Err(AdminError(StatusCode::NOT_FOUND, _)) => return Ok(StatusCode::NO_CONTENT),
        Err(error) => return Err(error),
    };
    if value["status"] == "running" {
        return Err(AdminError(
            StatusCode::CONFLICT,
            "run is still running".into(),
        ));
    }
    state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?
        .execute(
            "INSERT INTO dc_admin_deleted_runs(number) VALUES($1) ON CONFLICT DO NOTHING",
            &[&id],
        )
        .await
        .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(super) struct Wait {
    wait: Option<String>,
}

pub(super) async fn augment(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
    Query(wait): Query<Wait>,
    Json(raw): Json<Value>,
) -> Result<Response, AdminError> {
    let mut request: RunRequest =
        serde_json::from_value(raw).map_err(|error| AdminError::bad(error.to_string()))?;
    request.source = RunSource::Web;
    let uuid = state.app.start_context(&project, request).await?;
    let db = state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?;
    let id: i64 = db
        .query_one("SELECT number FROM dc_admin_runs WHERE run_id=$1", &[&uuid])
        .await
        .map_err(database_error)?
        .get(0);
    drop(db);
    if !matches!(wait.wait.as_deref(), Some("1" | "true")) {
        return Ok((
            StatusCode::ACCEPTED,
            [(
                header::LOCATION,
                format!("/projects/{project}/api/admin/runs/{id}"),
            )],
            Json(json!({"runId":id,"status":"running"})),
        )
            .into_response());
    }
    let mut rx = subscribe(&state, &project, id).await?;
    loop {
        let detail = rx.borrow_and_update().clone();
        match detail["status"].as_str() {
            Some("running") => rx.changed().await.map_err(database_error)? ,
            Some("ok") => return Ok(Json(json!({"runId":id,"context":detail["context"],
                "routing":detail["routing"],"researcherRouting":detail["researcherRouting"],"pairs":detail["pairs"],
                "writer":detail["writer"],"plan":detail["plan"],"answers":detail["answers"]})).into_response()),
            _ => return Ok((StatusCode::BAD_GATEWAY,Json(json!({"runId":id,"error":detail["error"]}))).into_response()),
        }
    }
}

pub(super) async fn status(
    Extract(state): Extract<State>,
    axum::Extension(account): axum::Extension<crate::api::auth::SessionAccount>,
    Path(project): Path<String>,
) -> Result<Json<Value>, AdminError> {
    let db = state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?;
    let row = db.query_one("WITH korean AS (
        SELECT config.oid::regconfig AS id FROM pg_ts_config config
        JOIN pg_namespace ns ON ns.oid=config.cfgnamespace
        WHERE ns.nspname='public' AND config.cfgname='korean'
    ) SELECT current_setting('server_version'),
        (SELECT extversion FROM pg_extension WHERE extname='vector'),
        (SELECT extversion FROM pg_extension WHERE extname='textsearch_ko'),
        EXISTS (SELECT 1 FROM korean),
        (SELECT to_tsvector(id,'한국어 형태소 검색')::text FROM korean),
        (SELECT count(*) FROM dc_runs WHERE request IS NOT NULL AND failure IS NULL AND run_phase='running')",&[]).await.map_err(database_error)?;
    let name = state
        .db
        .catalog(&account.0)
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|entry| entry.id == project)
        .map_or_else(|| project.clone(), |entry| entry.name);
    Ok(Json(
        json!({"postgres":row.get::<_,String>(0),"pgvector":row.get::<_,Option<String>>(1),"textsearchKo":row.get::<_,Option<String>>(2),
        "koreanConfig":row.get::<_,bool>(3),"koreanSample":row.get::<_,Option<String>>(4),"project":{"id":project,"name":name},
        "activeRuns":row.get::<_,i64>(5),"queues":null,"collect":null,"eventLoop":null}),
    ))
}

pub(super) fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
