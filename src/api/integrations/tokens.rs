use super::{audit, unavailable};
use crate::{api::auth::SessionAccount, infra::database::Database};
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::{delete, get},
    Extension, Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fmt::Write, sync::Arc};
use uuid::Uuid;

pub(crate) fn routes(database: Arc<Database>) -> Router {
    Router::new()
        .route(
            "/api/projects/{project}/integration-tokens",
            get(list).post(issue),
        )
        .route(
            "/api/projects/{project}/integration-tokens/{id}",
            delete(revoke),
        )
        .layer(DefaultBodyLimit::max(4096))
        .with_state(database)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewToken {
    name: String,
    kind: String,
    days: i32,
}

fn secret(id: &str) -> Result<String, StatusCode> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(unavailable)?;
    let mut token = format!("dci_{id}.");
    for b in bytes {
        write!(token, "{b:02x}").unwrap();
    }
    Ok(token)
}

async fn issue(
    State(db): State<Arc<Database>>,
    Extension(owner): Extension<SessionAccount>,
    Path(project): Path<String>,
    Json(body): Json<NewToken>,
) -> Result<(StatusCode, Json<Value>), StatusCode> {
    let name = body.name.trim();
    if name.is_empty()
        || name.chars().count() > 80
        || name.chars().any(char::is_control)
        || !(1..=365).contains(&body.days)
        || !matches!(body.kind.as_str(), "query" | "manage")
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let id = Uuid::now_v7().to_string();
    let token = secret(&id)?;
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    let mut conn = db.control_pool().get().await.map_err(unavailable)?;
    let tx = conn.transaction().await.map_err(unavailable)?;
    let count=tx.execute(
        "INSERT INTO dc_integration_tokens(id, digest, name, project, generation, issuer, issuer_generation, kind, expires_at)
         SELECT $1, $2, $3, p.id, p.integration_generation, u.email, u.account_generation, $4, now()+make_interval(days=>$5::int)
         FROM dc_project_registry p JOIN dc_project_owners o ON o.project=p.id JOIN dc_auth_users u ON o.email=u.email
         WHERE p.state='ready' AND p.id=$6 AND u.email=$7 AND ($4='query' OR (p.integration_only AND p.id<>'commonsense-ko'))
         FOR SHARE OF p,o,u",
        &[&id,&hash,&name,&body.kind,&body.days,&project,&owner.0]
    ).await.map_err(unavailable)?;
    if count == 0 {
        return Err(StatusCode::FORBIDDEN);
    }
    audit(&*tx, &id, &project, "issue", StatusCode::CREATED, None).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok((StatusCode::CREATED, Json(json!({"id":id,"token":token}))))
}

async fn list(
    State(db): State<Arc<Database>>,
    Extension(owner): Extension<SessionAccount>,
    Path(project): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let conn = db.control_pool().get().await.map_err(unavailable)?;
    let row=conn.query_opt(
        "SELECT COALESCE(json_agg(json_build_object('id', t.id, 'name', t.name, 'kind', t.kind, 'expiresAt', t.expires_at,
        'lastUsedAt',t.used_at, 'expired',t.expires_at <= now()) ORDER BY t.id DESC) FILTER (WHERE t.id IS NOT NULL),'[]'::json)
        FROM dc_project_registry p JOIN dc_project_owners o ON o.project=p.id
        LEFT JOIN dc_integration_tokens t ON t.project=p.id AND t.generation=p.integration_generation AND t.issuer=o.email AND t.revoked_at IS NULL
        WHERE p.id=$1 AND p.state='ready' AND o.email=$2 GROUP BY p.id",
        &[&project,&owner.0]).await.map_err(unavailable)?.ok_or(StatusCode::FORBIDDEN)?;
    Ok(Json(row.get(0)))
}

async fn revoke(
    State(db): State<Arc<Database>>,
    Extension(owner): Extension<SessionAccount>,
    Path((project, id)): Path<(String, String)>,
) -> Result<StatusCode, StatusCode> {
    let mut conn = db.control_pool().get().await.map_err(unavailable)?;
    let tx = conn.transaction().await.map_err(unavailable)?;
    let count=tx.execute(
        "UPDATE dc_integration_tokens t SET revoked_at=now() FROM dc_project_registry p JOIN dc_project_owners o ON o.project=p.id
        WHERE t.id=$1 AND t.project=$2 AND p.id=t.project AND p.integration_generation=t.generation
          AND o.email=$3 AND p.state='ready' AND t.revoked_at IS NULL", &[&id,&project,&owner.0]).await.map_err(unavailable)?;
    if count == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    audit(&*tx, &id, &project, "revoke", StatusCode::NO_CONTENT, None).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn independent_secrets_for_same_id() {
        let first = super::secret("id").unwrap();
        assert_eq!(first.len(), "dci_id.".len() + 64);
        assert_ne!(first, super::secret("id").unwrap());
    }
}
