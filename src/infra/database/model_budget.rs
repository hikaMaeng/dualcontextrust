use super::{source_error, Database};
use crate::domain::AppError;
use sha2::{Digest, Sha256};
use std::{env, sync::Arc, time::Duration};

static RELEASED: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(crate) struct ModelPermit {
    pool: deadpool_postgres::Pool,
    heartbeat: tokio::task::JoinHandle<()>,
    id: String,
}

impl Drop for ModelPermit {
    fn drop(&mut self) {
        self.heartbeat.abort();
        let pool = self.pool.clone();
        let id = std::mem::take(&mut self.id);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Ok(connection) = pool.get().await {
                    let result = connection
                        .execute("DELETE FROM dc_model_slots WHERE id=$1", &[&id])
                        .await;
                    if matches!(result, Ok(1)) {
                        RELEASED.notify_one();
                    }
                }
            });
        }
    }
}

fn limit(variable: &str, default: i64, max: i64) -> i64 {
    env::var(variable)
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(default)
        .clamp(1, max)
}

impl Database {
    pub(crate) async fn reserve_model(
        self: &Arc<Self>,
        event: &ruvent_graph::Event,
        attempt: i64,
        endpoint: &str,
        model: &str,
        tokens: i64,
    ) -> Result<ModelPermit, AppError> {
        let project = self.pool(&event.project)?;
        let call_cap = limit("DC_RUN_MODEL_CALLS", 256, 4096);
        let token_cap = limit("DC_RUN_MODEL_TOKENS", 3_000_000, 100_000_000);
        let permit = acquire(&self.control, &event.project, endpoint, model, || async {
            let active = project.get().await.map_err(source_error)?.query_opt(
                "SELECT 1 FROM dc_run_claims c JOIN dc_runs r ON r.id=c.run_id
                 WHERE r.id=$1 AND c.event_id=$2 AND c.attempt=$3 AND c.leased_until>clock_timestamp()
                   AND r.failure IS NULL AND (
                       (r.snapshot->>'termination' IS NULL AND (r.deadline_at IS NULL OR r.deadline_at>clock_timestamp()))
                       OR ($7::bool AND r.snapshot#>>'{termination,drain}'='true'
                           AND jsonb_path_exists(r.snapshot, '$.pending_finalizers ? (@ > 0)'))
                   ) AND r.model_calls<$4
                   AND r.model_reserved_tokens+$5<=$6",
                &[&event.run,&event.id,&attempt,&call_cap,&tokens,&token_cap,&event.kind.is_finalizer()],
            ).await.map_err(source_error)?.is_some();
            if !active {
                return Err(AppError::Unavailable(
                    "Run expired or its model budget is exhausted".into(),
                ));
            }
        Ok(())
        }).await?;
        let n = project.get().await.map_err(source_error)?.execute(
            "UPDATE dc_runs r SET model_calls=r.model_calls+1,model_reserved_tokens=r.model_reserved_tokens+$5
             WHERE r.id=$1 AND r.failure IS NULL AND (
                 (r.snapshot->>'termination' IS NULL AND (r.deadline_at IS NULL OR r.deadline_at>clock_timestamp()))
                 OR ($7::bool AND r.snapshot#>>'{termination,drain}'='true'
                     AND jsonb_path_exists(r.snapshot, '$.pending_finalizers ? (@ > 0)'))
             )
               AND r.model_calls<$4 AND r.model_reserved_tokens+$5<=$6
               AND EXISTS(SELECT 1 FROM dc_run_claims c WHERE c.run_id=r.id AND c.event_id=$2
                          AND c.attempt=$3 AND c.leased_until>clock_timestamp())",
            &[&event.run,&event.id,&attempt,&call_cap,&tokens,&token_cap,&event.kind.is_finalizer()],
        ).await.map_err(source_error)?;
        if n == 0 {
            return Err(AppError::Unavailable(
                "Run expired or its model budget is exhausted".into(),
            ));
        }
        Ok(permit)
    }
}

pub(super) struct BackgroundBudget {
    pub pool: deadpool_postgres::Pool,
    pub project: String,
}

#[async_trait::async_trait]
impl crate::domain::ModelBudget for BackgroundBudget {
    async fn reserve(
        &self,
        endpoint: &str,
        model: &str,
        _: i64,
    ) -> Result<Box<dyn Send>, AppError> {
        let permit = tokio::time::timeout(
            Duration::from_secs(120),
            acquire(&self.pool, &self.project, endpoint, model, || async {
                Ok(())
            }),
        )
        .await
        .map_err(|_| AppError::Unavailable("Model queue timed out".into()))??;
        Ok(Box::new(permit))
    }
}

async fn acquire<F: std::future::Future<Output = Result<(), AppError>>>(
    pool: &deadpool_postgres::Pool,
    project_id: &str,
    endpoint: &str,
    model: &str,
    check: impl Fn() -> F,
) -> Result<ModelPermit, AppError> {
    let model_key = format!(
        "{:x}",
        Sha256::digest(format!("{}\n{model}", endpoint.trim_end_matches('/')))
    );
    let global_limit = limit("DC_MODEL_CONCURRENCY", 6, 128);
    let project_limit = limit("DC_PROJECT_MODEL_CONCURRENCY", 4, 128).min(global_limit);
    let slot = uuid::Uuid::now_v7().to_string();
    let mut backoff = 100;
    loop {
        check().await?;
        {
            let mut db = pool.get().await.map_err(source_error)?;
            let tx = db.transaction().await.map_err(source_error)?;
            tx.query_one(
                "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
                &[&model_key],
            )
            .await
            .map_err(source_error)?;
            tx.execute(
                "DELETE FROM dc_model_slots WHERE model=$1 AND expires_at<=clock_timestamp()",
                &[&model_key],
            )
            .await
            .map_err(source_error)?;
            let n = tx
                .execute(
                    "INSERT INTO dc_model_slots(id,model,project,expires_at)
                     SELECT $1,$2,$3,clock_timestamp()+interval '130 seconds'
                     FROM dc_model_slots WHERE model=$2
                     HAVING count(*)<$4 AND count(*) FILTER (WHERE project=$3)<$5",
                    &[
                        &slot,
                        &model_key,
                        &project_id,
                        &global_limit,
                        &project_limit,
                    ],
                )
                .await
                .map_err(source_error)?;
            tx.commit().await.map_err(source_error)?;
            if n != 0 {
                break;
            }
        }
        let _ = tokio::time::timeout(Duration::from_millis(backoff), RELEASED.notified()).await;
        backoff = (backoff * 2).min(2000);
    }
    let renew_pool = pool.clone();
    let id = slot.clone();
    let heartbeat = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if let Ok(db) = renew_pool.get().await {
                if let Ok(0) = db.execute(
                    "WITH held AS (DELETE FROM dc_model_slots WHERE id=$1 RETURNING id,model,project)
                     INSERT INTO dc_model_slots(id,model,project,expires_at)
                     SELECT id,model,project,clock_timestamp()+interval '130 seconds' FROM held",
                    &[&id]).await {
                    break;
                }
            }
        }
    });
    Ok(ModelPermit {
        pool: pool.clone(),
        id: slot,
        heartbeat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::workspace::{self, Ai};
    use axum::{routing::post, Router};

    #[tokio::test]
    #[ignore = "requires isolated PostgreSQL and a 150 second stream"]
    async fn model_stream_with_postgres() {
        assert_eq!(env::var("DC_CONTRACT_TEST_ISOLATED").as_deref(), Ok("true"));
        assert_eq!(env::var("DC_MODEL_CONCURRENCY").as_deref(), Ok("1"));
        let db = Database::connect().unwrap();
        db.refresh_projects().await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut ai = Ai::default();
        ai.chat.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        ai.chat.model = "slow-test".into();
        let (ready, mut started) = tokio::sync::mpsc::unbounded_channel();
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move || async move {
                ready.send(()).unwrap();
                let chunks = futures_util::stream::unfold(0, |i| async move {
                    if i == 4 {
                        return None;
                    }
                    let line = if i == 3 {
                        "data: [DONE]\n\n"
                    } else {
                        tokio::time::sleep(Duration::from_secs(50)).await;
                        "data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n"
                    };
                    Some((Ok::<_, std::convert::Infallible>(line), i + 1))
                });
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    axum::body::Body::from_stream(chunks),
                )
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let models = workspace::models(&db, "default", &ai).await.unwrap();
        let first = tokio::spawn(async move { models.chat("long", 10).await.unwrap() });
        tokio::time::timeout(Duration::from_secs(8), started.recv())
            .await
            .unwrap()
            .unwrap();
        tokio::time::sleep(Duration::from_secs(131)).await;
        let endpoint = &ai.chat.base_url;
        let second = acquire(
            &db.control,
            "contracttest",
            endpoint,
            "slow-test",
            || async { Ok(()) },
        );
        tokio::pin!(second);
        assert!(tokio::time::timeout(Duration::from_secs(6), &mut second)
            .await
            .is_err());
        assert_eq!(first.await.unwrap(), "xxx");
        let _permit = tokio::time::timeout(Duration::from_secs(5), second)
            .await
            .unwrap()
            .unwrap();
        server.abort();
    }
}
