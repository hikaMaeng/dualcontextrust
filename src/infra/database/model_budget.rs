use super::{source_error, Database};
use crate::domain::AppError;
use sha2::{Digest, Sha256};
use std::{env, sync::Arc, time::Duration};

pub(crate) struct ModelPermit {
    database: Arc<Database>,
    id: String,
}

impl Drop for ModelPermit {
    fn drop(&mut self) {
        let database = self.database.clone();
        let id = std::mem::take(&mut self.id);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Ok(connection) = database.control.get().await {
                    let _ = connection
                        .execute("DELETE FROM dc_model_slots WHERE id=$1", &[&id])
                        .await;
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
        let model_key = format!(
            "{:x}",
            Sha256::digest(format!("{}\n{model}", endpoint.trim_end_matches('/')))
        );
        let global_limit = limit("DC_MODEL_CONCURRENCY", 6, 128);
        let project_limit = limit("DC_PROJECT_MODEL_CONCURRENCY", 4, 128).min(global_limit);
        let call_cap = limit("DC_RUN_MODEL_CALLS", 256, 4096);
        let token_cap = limit("DC_RUN_MODEL_TOKENS", 3_000_000, 100_000_000);
        let project = self.pool(&event.project)?;
        let slot = uuid::Uuid::now_v7().to_string();
        loop {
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
            {
                let mut db = self.control.get().await.map_err(source_error)?;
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
                            &event.project,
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
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let permit = ModelPermit {
            database: self.clone(),
            id: slot,
        };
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
