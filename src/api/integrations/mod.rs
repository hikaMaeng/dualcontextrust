mod query;
pub(super) mod tokens;
use super::{bundles, HttpError};
use crate::{
    domain::{AppError, Application},
    infra::database::Database,
};
use axum::{
    extract::{MatchedPath, RawPathParams, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;
use tokio_postgres::GenericClient;
use uuid::Uuid;

#[derive(Clone)]
pub(super) struct Grant {
    pub(super) id: String,
    pub(super) project: String,
    pub(super) generation: String,
    pub(super) protected: bool,
    manage: bool,
}

const ACTIVE:&str="SELECT t.project,t.generation::text,t.issuer,t.kind,p.integration_only,t.digest
    FROM dc_integration_tokens t JOIN dc_project_registry p ON t.project=p.id AND p.integration_generation=t.generation
    JOIN dc_project_owners o ON o.project=p.id AND o.email=t.issuer
    JOIN dc_auth_users u ON u.email=t.issuer AND u.account_generation=t.issuer_generation
    WHERE t.id=$1 AND t.revoked_at IS NULL AND t.expires_at>now() AND p.state='ready'";

impl Grant {
    pub(super) async fn check(&self, db: &Database) -> Result<(), AppError> {
        let conn = db.control_pool().get().await.map_err(db_error)?;
        if conn
            .query_opt(ACTIVE, &[&self.id])
            .await
            .map_err(db_error)?
            .is_none()
        {
            return Err(AppError::NotFound("Inactive integration".into()));
        }
        Ok(())
    }
}

pub(super) fn routes(db: Arc<Database>, app: Arc<dyn Application>) -> Router {
    Router::new()
        .route(
            "/api/integrations/v1/projects/{project}/status",
            get(status),
        )
        .with_state(db.clone())
        .merge(
            Router::new()
                .route(
                    "/api/integrations/v1/projects/{project}/mcp",
                    post(query::dispatch),
                )
                .with_state((app, Arc::new(Semaphore::new(2)))),
        )
        .merge(bundles::routes(db.clone()))
        .route_layer(middleware::from_fn_with_state(db, authorize))
}

fn db_error(e: impl std::fmt::Display) -> AppError {
    eprintln!("integration storage: {e}");
    AppError::Unavailable("Integration unavailable".into())
}

fn unavailable(e: impl std::fmt::Display) -> StatusCode {
    db_error(e);
    StatusCode::SERVICE_UNAVAILABLE
}

pub(super) async fn legacy_projects(db: &Database) -> Result<Vec<String>, HttpError> {
    let conn = db.control_pool().get().await.map_err(db_error)?;
    let rows=conn.query("SELECT id FROM dc_project_registry WHERE state='ready' AND NOT integration_only
        AND NOT EXISTS (SELECT FROM dc_template_jobs j WHERE j.project=id AND j.stage<>'ready') ORDER BY id",&[]).await.map_err(db_error)?;
    let ids = db.project_ids();
    Ok(rows
        .into_iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|id| ids.contains(id))
        .collect())
}

fn bearer(headers: &HeaderMap) -> Option<(&str, &str)> {
    if headers.contains_key(header::COOKIE) {
        return None;
    }
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, token) = values.next()?.to_str().ok()?.split_once(' ')?;
    if values.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let (id, secret) = token.strip_prefix("dci_")?.split_once('.')?;
    if Uuid::parse_str(id).is_err()
        || secret.len() != 64
        || !secret.bytes().all(|x| x.is_ascii_hexdigit())
    {
        return None;
    }
    Some((id, token))
}

async fn audit(
    conn: &impl GenericClient,
    id: &str,
    project: &str,
    op: &str,
    status: StatusCode,
    run: Option<&str>,
) -> Result<(), StatusCode> {
    conn.execute("INSERT INTO dc_integration_audit(request_id,token_id,project,operation,outcome,studio_run) VALUES ($1,$2,$3,$4,$5,$6)",&[&Uuid::now_v7().to_string(),&id,&project,&op,&i32::from(status.as_u16()),&run]).await.map_err(unavailable)?;
    Ok(())
}

async fn authorize(
    State(db): State<Arc<Database>>,
    path: MatchedPath,
    params: RawPathParams,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let (id, token) = bearer(request.headers()).ok_or(StatusCode::UNAUTHORIZED)?;
    let conn = db.control_pool().get().await.map_err(unavailable)?;
    let row = conn
        .query_opt(ACTIVE, &[&id])
        .await
        .map_err(unavailable)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let digest = row.get::<_, Vec<u8>>(5);
    if !bool::from(Sha256::digest(token.as_bytes()).as_slice().ct_eq(&digest)) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let grant = Grant {
        id: id.to_owned(),
        project: row.get(0),
        generation: row.get(1),
        protected: row.get(4),
        manage: row.get::<_, &str>(3) == "manage",
    };
    if !params
        .iter()
        .any(|(k, v)| k == "project" && v == grant.project)
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let allowed = match path.as_str() {
        "/api/integrations/v1/projects/{project}/status" => true,
        "/api/integrations/v1/projects/{project}/mcp" => !grant.manage,
        "/api/integrations/v1/projects/{project}/bundles/preview"
        | "/api/integrations/v1/projects/{project}/bundles/{id}/publish"
        | "/api/integrations/v1/projects/{project}/operations/{id}" => {
            grant.manage && grant.protected && grant.project != "commonsense-ko"
        }
        _ => false,
    };
    if !allowed {
        return Err(StatusCode::FORBIDDEN);
    }
    conn.execute(
        "UPDATE dc_integration_tokens SET used_at=now() WHERE id=$1 AND revoked_at IS NULL",
        &[&id],
    )
    .await
    .map_err(unavailable)?;
    drop(conn);
    let run = request
        .headers()
        .get("x-studio-run-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(|u| u.to_string());
    request.headers_mut().remove(header::AUTHORIZATION);
    request.extensions_mut().insert(grant.clone());
    let response = next.run(request).await;
    let verified = grant.check(&db).await;
    let result = match verified {
        Ok(()) => response,
        Err(AppError::NotFound(_)) => StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let conn = db.control_pool().get().await.map_err(unavailable)?;
    audit(
        &**conn,
        &grant.id,
        &grant.project,
        path.as_str(),
        result.status(),
        run.as_deref(),
    )
    .await?;
    Ok(result)
}

async fn status(
    State(db): State<Arc<Database>>,
    Extension(grant): Extension<Grant>,
) -> Result<Json<Value>, HttpError> {
    let scopes = if grant.manage {
        vec!["status:read", "bundle:stage", "bundle:publish"]
    } else {
        vec!["status:read", "context:query"]
    };
    let (revision, published) = bundles::status(&db, &grant.project).await?;
    Ok(Json(
        json!({"project":grant.project,"generation":grant.generation,"state":"ready","scopes":scopes,"revision":revision,"protected":grant.protected,"published":published}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_ambiguous_credentials() {
        let mut h = HeaderMap::new();
        assert!(bearer(&h).is_none());
        let value = format!("Bearer dci_{}.{}", Uuid::now_v7(), "a".repeat(64));
        h.insert(header::AUTHORIZATION, value.parse().unwrap());
        assert!(bearer(&h).is_some());
        h.insert(header::COOKIE, "dc_session=other".parse().unwrap());
        assert!(bearer(&h).is_none());
        h.remove(header::COOKIE);
        h.append(header::AUTHORIZATION, value.parse().unwrap());
        assert!(bearer(&h).is_none());
    }
}
