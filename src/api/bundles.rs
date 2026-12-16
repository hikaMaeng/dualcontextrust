//! A bundle only prepares an empty, integration-only project. Switching to this
//! candidate (or back to its predecessor) is a separate Studio-side decision.
mod manifest;

use super::{integrations::Grant, HttpError};
use crate::{
    domain::AppError,
    infra::database::{project_graph::install_bundle_graph, Database},
};
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    routing::{get, post},
    Extension, Json, Router,
};
use manifest::{digest, prepare, Prepared};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_postgres::{GenericClient, Transaction};
use uuid::Uuid;

pub(super) fn routes(db: Arc<Database>) -> Router {
    Router::new()
        .route(
            "/api/integrations/v1/projects/{project}/bundles/preview",
            post(preview),
        )
        .route(
            "/api/integrations/v1/projects/{project}/bundles/{id}/publish",
            post(publish),
        )
        .route(
            "/api/integrations/v1/projects/{project}/operations/{id}",
            get(operation),
        )
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .with_state(db)
}

fn unavailable(_: impl std::fmt::Display) -> AppError {
    AppError::Unavailable("Candidate database unavailable".into())
}

fn missing() -> AppError {
    AppError::NotFound("Unknown candidate".into())
}

fn conflict() -> AppError {
    AppError::Conflict("The candidate changed or expired. Preview a fresh candidate.".into())
}

// Read one MVCC snapshot. Document revisions are immutable and receive a new
// sequence number. Capture count as well as max(sequence) for out-of-order commits.
async fn snapshot(client: &impl GenericClient) -> Result<(Value, Option<String>), AppError> {
    let row = client.query_one(
        "SELECT jsonb_build_object(
            'settingsRevision', w.revision,
            'graphGeneration', g.generation,
            'graphRevision', g.active_revision,
            'bundleHash', (SELECT digest FROM dc_integration_bundle WHERE published_at IS NOT NULL),
            'documents', (SELECT jsonb_build_array(count(*),max(sequence)) FROM dc_documents),
            'datasets', (SELECT jsonb_agg(jsonb_build_array(id,active_build_id) ORDER BY id) FROM datasets)
         ), (SELECT published_revision FROM dc_integration_bundle)
         FROM dc_workspace w CROSS JOIN dc_graph_pointer g WHERE w.id=1 AND g.id=1",
        &[]).await.map_err(unavailable)?;
    Ok((row.get(0), row.get(1)))
}

pub(super) async fn status(db: &Database, project: &str) -> Result<(String, bool), AppError> {
    let client = db.pool(project)?.get().await.map_err(unavailable)?;
    let (state, published) = snapshot(&**client).await?;
    let revision = digest(&state);
    let ready = published.as_ref() == Some(&revision);
    Ok((revision, ready))
}

fn candidate(db: &Database, grant: &Grant, project: &str) -> Result<(), AppError> {
    if grant.project != project
        || !grant.protected
        || project == "commonsense-ko"
        || db.is_migrated(project)
    {
        return Err(missing());
    }
    Ok(())
}

async fn lock_workspace(tx: &Transaction<'_>) -> Result<Value, AppError> {
    let row = tx
        .query_one("SELECT config FROM dc_workspace WHERE id=1 FOR UPDATE", &[])
        .await
        .map_err(unavailable)?;
    Ok(row.get(0))
}

async fn baseline(tx: &Transaction<'_>) -> Result<Value, AppError> {
    tx.query_one(
        "SELECT generation FROM dc_graph_pointer WHERE id=1 FOR UPDATE",
        &[],
    )
    .await
    .map_err(unavailable)?;
    tx.batch_execute("LOCK TABLE dc_documents, datasets IN SHARE MODE")
        .await
        .map_err(unavailable)?;
    let (state, published) = snapshot(tx).await?;
    if published.is_some()
        || !state["datasets"].is_null()
        || state["documents"][0] != 0
        || tx
            .query_opt("SELECT 1 FROM dc_imported_documents LIMIT 1", &[])
            .await
            .map_err(unavailable)?
            .is_some()
    {
        return Err(AppError::Conflict(
            "Use an empty, unpublished candidate project".into(),
        ));
    }
    Ok(state)
}

fn approval_hash(
    grant: &Grant,
    id: &str,
    base: &Value,
    raw: &Value,
    prepared: &Prepared,
) -> String {
    digest(&json!({
        "candidate":id,"project":grant.project,"generation":grant.generation,"token":grant.id,
        "baseline":base,"payload":raw,"graph":prepared.graph.as_ref().map(|g| &g.revision),
        "researchers":prepared.config["researchers"],"procedures":prepared.config["procedures"]
    }))
}

async fn preview(
    State(db): State<Arc<Database>>,
    Extension(grant): Extension<Grant>,
    Path(project): Path<String>,
    Json(raw): Json<Value>,
) -> Result<Json<Value>, HttpError> {
    candidate(&db, &grant, &project)?;
    let mut conn = db.pool(&project)?.get().await.map_err(unavailable)?;
    let tx = conn.transaction().await.map_err(unavailable)?;
    let config = lock_workspace(&tx).await?;
    let prepared = prepare(&project, &raw, config)?;
    let state = baseline(&tx).await?;
    let id = Uuid::now_v7().to_string();
    let hash = approval_hash(&grant, &id, &state, &raw, &prepared);
    let writes = tx
        .execute(
            "INSERT INTO dc_integration_bundle(id,token_id,generation,digest,baseline,payload)
         VALUES ($1,$2,$3,$4,$5,$6)
         ON CONFLICT(singleton) DO UPDATE SET id=$1,token_id=$2,generation=$3,digest=$4,
            baseline=$5,payload=$6,created_at=clock_timestamp()
         WHERE dc_integration_bundle.published_at IS NULL",
            &[&id, &grant.id, &grant.generation, &hash, &state, &raw],
        )
        .await
        .map_err(unavailable)?;
    if writes != 1 {
        return Err(conflict().into());
    }
    grant.check(&db).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(Json(json!({"id":id,"hash":hash,"changes":prepared.changes,
        "revision":digest(&state),"generation":grant.generation,"baseline":state,
        "documentsHash": digest(&raw["documents"]),
        "graphRevision":prepared.graph.as_ref().map(|g| &g.revision),
        "expiresInSeconds":1800})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Approval {
    hash: String,
    request_id: String,
}

fn receipt(id: &str, revision: &str, current: bool) -> Json<Value> {
    Json(json!({"id":id, "revision":revision, "state": if current {"ready"} else {"changed"}}))
}

async fn publish(
    State(db): State<Arc<Database>>,
    Extension(grant): Extension<Grant>,
    Path((project, id)): Path<(String, String)>,
    Json(approval): Json<Approval>,
) -> Result<Json<Value>, HttpError> {
    candidate(&db, &grant, &project)?;
    if Uuid::parse_str(&approval.request_id).is_err() {
        return Err(AppError::BadRequest("requestId must be a UUID".into()).into());
    }
    let mut conn = db.pool(&project)?.get().await.map_err(unavailable)?;
    let tx = conn.transaction().await.map_err(unavailable)?;
    let config = lock_workspace(&tx).await?;
    let row = tx
        .query_opt(
            "SELECT digest,baseline,payload,request_id,published_revision,
                 created_at+interval '30 minutes' > clock_timestamp()
         FROM dc_integration_bundle WHERE id=$1 AND token_id=$2 AND generation=$3 FOR UPDATE",
            &[&id, &grant.id, &grant.generation],
        )
        .await
        .map_err(unavailable)?
        .ok_or_else(missing)?;
    if row.get::<_, String>(0) != approval.hash {
        return Err(conflict().into());
    }
    if let Some(previous) = row.get::<_, Option<String>>(3) {
        if previous != approval.request_id {
            return Err(conflict().into());
        }
        let revision: String = row.get(4);
        let state = snapshot(&*tx).await?.0;
        return Ok(receipt(&id, &revision, digest(&state) == revision));
    }
    let state = baseline(&tx).await?;
    if !row.get::<_, bool>(5) || state != row.get::<_, Value>(1) {
        return Err(conflict().into());
    }
    let payload: Value = row.get(2);
    let prepared = prepare(&project, &payload, config)?;
    if approval_hash(&grant, &id, &state, &payload, &prepared) != approval.hash {
        return Err(conflict().into());
    }

    // The document source queries dc_documents directly. It has no asynchronous
    // vector build, so even a process crash cannot expose a half-written bundle.
    let documents = json!(prepared.documents);
    tx.execute(
        "INSERT INTO dc_documents (id,revision,body)
            SELECT doc->>'id',doc->>'revision',doc FROM jsonb_array_elements($1::jsonb) AS doc",
        &[&documents],
    )
    .await
    .map_err(unavailable)?;
    let changed = tx
        .execute(
            "UPDATE dc_workspace SET config=$1,revision=revision+1 WHERE id=1 AND revision=$2",
            &[
                &prepared.config,
                &state["settingsRevision"].as_i64().ok_or_else(conflict)?,
            ],
        )
        .await
        .map_err(unavailable)?;
    if changed != 1 {
        return Err(conflict().into());
    }
    install_bundle_graph(
        &tx,
        &project,
        prepared.graph.as_ref(),
        state["graphGeneration"].as_i64().ok_or_else(conflict)?,
    )
    .await?;
    let mut final_state = snapshot(&*tx).await?.0;
    // Unpublished previews must not change /status. Include the approved hash
    // in the revision that becomes visible atomically with the receipt.
    final_state["bundleHash"] = json!(approval.hash);
    let revision = digest(&final_state);
    tx.execute("UPDATE dc_integration_bundle SET request_id=$1,published_revision=$2,published_at=clock_timestamp()
        WHERE id=$3",&[&approval.request_id,&revision,&id]).await.map_err(unavailable)?;
    grant.check(&db).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(receipt(&id, &revision, true))
}

async fn operation(
    State(db): State<Arc<Database>>,
    Extension(grant): Extension<Grant>,
    Path((project, id)): Path<(String, String)>,
) -> Result<Json<Value>, HttpError> {
    candidate(&db, &grant, &project)?;
    let conn = db.pool(&project)?.get().await.map_err(unavailable)?;
    let row = conn
        .query_opt(
            "SELECT published_revision FROM dc_integration_bundle
         WHERE id=$1 AND token_id=$2 AND generation=$3 AND published_at IS NOT NULL",
            &[&id, &grant.id, &grant.generation],
        )
        .await
        .map_err(unavailable)?
        .ok_or_else(missing)?;
    let revision: String = row.get(0);
    let current = digest(&snapshot(&**conn).await?.0);
    Ok(receipt(&id, &revision, current == revision))
}
