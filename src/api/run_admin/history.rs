use super::{database_error, AdminError, State};
use crate::{domain::workspace::Models, infra::database::Runs};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct History {
    query: Option<(String, Instant, Vec<f64>)>,
    archive: HashMap<String, Vec<f64>>,
    bytes: usize,
}

impl History {
    pub(super) async fn prepare(
        &mut self,
        state: &State,
        project: &str,
        models: &Models,
        query: &str,
    ) -> Result<(String, Vec<f64>, Value), AdminError> {
        let key = models.history_key(query);
        let vector = match &self.query {
            Some((old, time, vector))
                if old == &key && time.elapsed() < Duration::from_secs(30) =>
            {
                vector.clone()
            }
            _ => {
                let v = models.embed(&[query.to_owned()], None).await?.remove(0);
                self.query = Some((key, Instant::now(), v.clone()));
                v
            }
        };
        let profile = models.history_profile(vector.len());
        let pool = state.db.pool(project)?;
        // Bound the snapshot even if new runs keep arriving. Never hold a DB
        // connection over an embedding request. Committed batches survive cancellation.
        let mut before = i64::MAX;
        loop {
            let rows = pool.get().await.map_err(database_error)?.query(
                "SELECT a.number,r.request->>'query' FROM dc_admin_runs a JOIN dc_runs r ON r.id=a.run_id
                 WHERE (a.embedding_key IS DISTINCT FROM $1 OR a.query_embedding IS NULL) AND a.number<$2
                 AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)
                 ORDER BY a.number DESC LIMIT 24", &[&profile,&before]).await.map_err(database_error)?;
            if rows.is_empty() {
                break;
            }
            let ids: Vec<i64> = rows.iter().map(|r| r.get(0)).collect();
            before = *ids.last().unwrap();
            let texts: Vec<String> = rows.iter().map(|r| r.get(1)).collect();
            let vectors = models.embed(&texts, None).await?;
            if vectors.iter().any(|v| v.len() != vector.len()) {
                return Err(AdminError::bad("Inconsistent embedding dimensions"));
            }
            let literals: Vec<_> = vectors.iter().map(|v| json!(v).to_string()).collect();
            pool.get().await.map_err(database_error)?.execute(
                "UPDATE dc_admin_runs a SET embedding_key=$1,query_embedding=translate(c.v,'[]','{}')::float8[]
                 FROM unnest($2::bigint[],$3::text[]) c(id,v) WHERE a.number=c.id",
                &[&profile,&ids,&literals]).await.map_err(database_error)?;
            if rows.len() < 24 {
                break;
            }
        }
        // Migrated augment_runs is read-only. Never compare unversioned legacy
        // vectors to the current endpoint or overwrite the original archive.
        let mut scores = json!({});
        if Runs(&state.db).has_archive(project) {
            let mut before = i64::MAX;
            loop {
                let rows = pool
                    .get()
                    .await
                    .map_err(database_error)?
                    .query(
                        "SELECT id::bigint,query FROM augment_runs r WHERE id::bigint<$1
                     AND NOT EXISTS(SELECT FROM dc_admin_deleted_runs d WHERE d.number=r.id)
                     ORDER BY id DESC LIMIT 24",
                        &[&before],
                    )
                    .await
                    .map_err(database_error)?;
                if rows.is_empty() {
                    break;
                }
                let mut missing = Vec::new();
                let mut pending = Vec::new();
                for row in &rows {
                    before = row.get(0);
                    let text: String = row.get(1);
                    let key = models.history_key(&format!("{profile}\n{text}"));
                    if let Some(cached) = self.archive.get(&key) {
                        score(&mut scores, before, &vector, cached)?;
                    } else {
                        pending.push((before, key));
                        missing.push(text);
                    }
                }
                if !missing.is_empty() {
                    let vectors = models.embed(&missing, None).await?;
                    for ((id, key), v) in pending.into_iter().zip(vectors) {
                        score(&mut scores, id, &vector, &v)?;
                        if self.bytes + v.len() * 8 > 32 * 1024 * 1024 {
                            self.archive.clear();
                            self.bytes = 0;
                        }
                        self.bytes += v.len() * 8;
                        self.archive.insert(key, v);
                    }
                }
                if rows.len() < 24 {
                    break;
                }
            }
        }
        Ok((profile, vector, scores))
    }
}

fn score(scores: &mut Value, id: i64, a: &[f64], b: &[f64]) -> Result<(), AdminError> {
    if a.len() != b.len() {
        return Err(AdminError::bad("Inconsistent archive embedding dimensions"));
    }
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(u, v)| u * v).sum::<f64>();
    let value = dot(a, b) / (dot(a, a) * dot(b, b)).sqrt();
    if value.is_finite() && value >= 0.8 {
        scores[id.to_string()] = json!(value);
    }
    Ok(())
}
