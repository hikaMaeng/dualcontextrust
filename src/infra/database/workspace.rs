mod browser_crawl;
mod code_index;
mod crawl_cache;
mod dataset_bm25;
mod dataset_search;
mod files;
mod vectors;
mod web;

use super::{source_error, Database};
use crate::domain::{
    workspace::{
        self, artifacts::RunArtifacts, Ai, Collected, Config, EmbeddingRef, Material, Models, Researcher,
        ResearcherKind, Save, SearchEmbedding, Settings, Store,
    },
    AppError, Sources,
};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

struct Artifacts {
    pool: deadpool_postgres::Pool,
    run: String,
}

#[async_trait]
impl RunArtifacts for Artifacts {
    async fn read(&self, key: &str) -> Result<Option<Value>, AppError> {
        let db = self.pool.get().await.map_err(source_error)?;
        Ok(db.query_opt(
            "SELECT value FROM dc_run_artifacts WHERE run_id=$1 AND key=$2",
            &[&self.run, &key],
        ).await.map_err(source_error)?.map(|row| row.get(0)))
    }

    async fn read_many(&self, keys: &[String]) -> Result<std::collections::HashMap<String, Value>, AppError> {
        let db = self.pool.get().await.map_err(source_error)?;
        Ok(db.query(
            "SELECT key,value FROM dc_run_artifacts WHERE run_id=$1 AND key=ANY($2)",
            &[&self.run, &keys],
        ).await.map_err(source_error)?.into_iter().map(|row| (row.get(0),row.get(1))).collect())
    }

    async fn insert(&self, key: &str, value: &Value) -> Result<(), AppError> {
        self.insert_many(&[(key.to_owned(), value.clone())]).await.map(|_| ())
    }

    async fn insert_many(&self, rows: &[(String, Value)]) -> Result<u64, AppError> {
        let db = self.pool.get().await.map_err(source_error)?;
        let keys: Vec<_> = rows.iter().map(|(key, _)| key).collect();
        let values: Vec<_> = rows.iter().map(|(_, value)| value).collect();
        db.execute(
            "INSERT INTO dc_run_artifacts (run_id,key,value) SELECT $1,key,value
             FROM unnest($2::text[], $3::jsonb[]) AS artifacts(key,value)
             ON CONFLICT DO NOTHING",
            &[&self.run, &keys, &values],
        ).await.map_err(source_error)
    }
}

#[async_trait]
impl Store for Database {
    fn model_budget(&self, project: &str) -> Option<Arc<dyn crate::domain::ModelBudget>> {
        Some(Arc::new(super::model_budget::BackgroundBudget {
            pool: self.control.clone(),
            project: project.to_owned(),
        }))
    }

    fn run_artifacts(
        &self,
        project: &str,
        run: &str,
    ) -> Result<Option<Arc<dyn RunArtifacts>>, AppError> {
        Ok(Some(Arc::new(Artifacts {
            pool: self.pool(project)?.clone(),
            run: run.into(),
        })))
    }

    async fn read_run_activity(&self, project: &str, run: &str) -> Result<Value, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        Ok(db
            .query_opt(
                "SELECT run_activity_brief(activity) FROM dc_admin_runs WHERE run_id=$1",
                &[&run],
            )
            .await
            .map_err(source_error)?
            .map_or(Value::Null, |row| row.get(0)))
    }
    async fn record_run_activity(
        &self,
        project: &str,
        run: &str,
        phase: &str,
        activity: &Value,
    ) -> Result<(), AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        db.execute("UPDATE dc_admin_runs SET activity=activity || jsonb_build_object($2::text,$3::jsonb || jsonb_build_object('at',now())) WHERE run_id=$1 AND finished_at IS NULL",
            &[&run, &phase, activity]).await.map_err(source_error)?;
        Ok(())
    }
    async fn settings(&self, project: &str) -> Result<Settings, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let row = db.query_one("SELECT revision, config, embedding_key <> '', chat_key <> '' FROM dc_workspace WHERE id=1", &[]).await.map_err(source_error)?;
        let mut config: Config = serde_json::from_value(row.get(1)).map_err(source_error)?;
        config.ai.embedding.has_api_key = row.get(2);
        config.ai.chat.has_api_key = row.get(3);
        Ok(Settings {
            revision: row.get(0),
            config,
        })
    }

    async fn keys(&self, project: &str, ai: &Ai) -> Result<(String, String), AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let row = db.query_one("SELECT CASE WHEN config#>>'{ai,embedding,baseUrl}'=$1 THEN embedding_key ELSE '' END,
              CASE WHEN config#>>'{ai,chat,baseUrl}'=$2 THEN chat_key ELSE '' END FROM dc_workspace WHERE id=1",
            &[&ai.embedding.base_url, &ai.chat.base_url]).await.map_err(source_error)?;
        Ok((row.get(0), row.get(1)))
    }

    async fn unready(
        &self,
        project: &str,
        researchers: &[Researcher],
    ) -> Result<BTreeSet<i32>, AppError> {
        let bound: Vec<_> = researchers
            .iter()
            .filter(|r| r.enabled && r.kind.uses_embeddings())
            .filter_map(|r| {
                r.config["datasetId"]
                    .as_i64()
                    .and_then(|id| i32::try_from(id).ok())
                    .map(|id| (r.id, id))
            })
            .collect();
        if bound.is_empty() {
            return Ok(BTreeSet::new());
        }
        let keys: Vec<_> = bound.iter().map(|(_, id)| *id).collect();
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let rows = db.query("SELECT d.id FROM datasets d JOIN dataset_builds b ON b.id=d.active_build_id AND b.dataset_id=d.id
            JOIN dc_legacy_sources s ON s.table_name=b.table_name WHERE d.id=ANY($1) AND b.status='ready'", &[&keys]).await.map_err(source_error)?;
        let ready: BTreeSet<i32> = rows.iter().map(|row| row.get(0)).collect();
        Ok(bound
            .into_iter()
            .filter(|(_, dataset)| !ready.contains(dataset))
            .map(|(id, _)| id)
            .collect())
    }

    async fn cited_job(
        &self,
        project: &str,
        run: &str,
    ) -> Result<Option<workspace::Job>, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let value = db
            .query_opt("SELECT pinned_job FROM dc_runs WHERE id=$1", &[&run])
            .await
            .map_err(source_error)?
            .and_then(|row| row.get::<_, Option<Value>>(0));
        value
            .map(serde_json::from_value)
            .transpose()
            .map_err(source_error)
    }

    async fn unready_cited(
        &self,
        _project: &str,
        researchers: &[Researcher],
    ) -> Result<BTreeSet<i32>, AppError> {
        Ok(researchers
            .iter()
            .filter(|researcher| {
                researcher.enabled
                    && researcher.kind.uses_embeddings()
                    && researcher.config["datasetId"].is_i64()
                    && !researcher.config["citedDatasetBuild"].is_i64()
            })
            .map(|researcher| researcher.id)
            .collect())
    }

    fn has_pinned_cited_job(&self) -> bool {
        true
    }

    async fn pin_cited_sources(
        &self,
        project: &str,
        job: &mut workspace::Job,
    ) -> Result<(), AppError> {
        let has_documents =
            job.settings.config.researchers.iter().any(|researcher| {
                researcher.enabled && researcher.kind == ResearcherKind::Documents
            });
        if has_documents {
            let mut db = self.pool(project)?.get().await.map_err(source_error)?;
            let tx = db.transaction().await.map_err(source_error)?;
            tx.batch_execute("LOCK TABLE dc_documents IN SHARE MODE")
                .await
                .map_err(source_error)?;
            let sequence = tx
                .query_one("SELECT COALESCE(MAX(sequence),0) FROM dc_documents", &[])
                .await
                .map_err(source_error)?
                .get::<_, i64>(0);
            tx.commit().await.map_err(source_error)?;
            for researcher in job
                .settings
                .config
                .researchers
                .iter_mut()
                .filter(|researcher| {
                    researcher.enabled && researcher.kind == ResearcherKind::Documents
                })
            {
                if !researcher.config.is_object() {
                    researcher.config = json!({});
                }
                researcher.config["citedDocumentSequence"] = json!(sequence);
            }
        }
        let researchers = job
            .settings
            .config
            .researchers
            .iter_mut()
            .filter(|researcher| researcher.kind.uses_embeddings());
        let datasets = researchers
            .filter_map(|researcher| {
                let fields = researcher.config.as_object_mut()?;
                fields.remove("citedDatasetBuild");
                let dataset = fields
                    .get("datasetId")?
                    .as_i64()
                    .and_then(|id| i32::try_from(id).ok())?;
                Some((dataset, fields))
            })
            .collect::<Vec<_>>();
        if datasets.is_empty() {
            return Ok(());
        }
        let ids = datasets.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let rows = db.query(
            "SELECT d.id,b.id FROM datasets d JOIN dataset_builds b ON b.id=d.active_build_id AND b.dataset_id=d.id
             JOIN dc_legacy_sources s ON s.table_name=b.table_name WHERE d.id=ANY($1) AND b.status='ready'",
            &[&ids],
        ).await.map_err(source_error)?;
        let builds = rows
            .into_iter()
            .map(|row| (row.get::<_, i32>(0), row.get::<_, i32>(1)))
            .collect::<std::collections::BTreeMap<_, _>>();
        for (id, fields) in datasets {
            fields.insert("citedDatasetBuild".into(), json!(builds.get(&id)));
        }
        Ok(())
    }

    async fn collect(
        &self,
        project: &str,
        researcher: &Researcher,
        query: &str,
        models: &Models,
    ) -> Result<Vec<Material>, AppError> {
        match researcher.kind {
            ResearcherKind::Documents => {
                let documents = self.snapshot_for(project, query).await?;
                let mut materials = workspace::document_materials(query, &documents);
                materials.truncate(top_k(&researcher.config, 6));
                Ok(materials)
            }
            ResearcherKind::Pgvector | ResearcherKind::Hybrid => {
                vectors::search(self, project, researcher, query, models, None).await
            }
            ResearcherKind::Crawler => self.collect_crawl(project, researcher, query, models).await,
            ResearcherKind::Duckduckgo => web::search(&researcher.config, query, models).await,
            ResearcherKind::Folder | ResearcherKind::Codebase => {
                files::search(project, researcher, query).await
            }
        }
    }

    async fn collect_cited(
        &self,
        project: &str,
        researcher: &Researcher,
        query: &str,
        models: &Models,
    ) -> Result<Vec<Material>, AppError> {
        match researcher.kind {
            ResearcherKind::Duckduckgo => {
                web::search_cited(&researcher.config, query, models).await
            }
            ResearcherKind::Documents => {
                let sequence = researcher.config["citedDocumentSequence"].as_i64();
                let documents = self.snapshot_for_at(project, query, sequence).await?;
                Ok(workspace::cited_document_materials(query, &documents)
                    .into_iter()
                    .take(top_k(&researcher.config, 6))
                    .collect())
            }
            ResearcherKind::Pgvector | ResearcherKind::Hybrid
                if researcher.config["datasetId"].is_i64() =>
            {
                let build = researcher.config["citedDatasetBuild"]
                    .as_i64()
                    .and_then(|id| i32::try_from(id).ok())
                    .ok_or_else(|| {
                        unavailable("Dataset had no ready build when this run started")
                    })?;
                vectors::search(
                    self,
                    project,
                    researcher,
                    query,
                    models,
                    Some(build),
                )
                .await
            }
            _ => self.collect(project, researcher, query, models).await,
        }
    }

    async fn collect_cited_vector(
        &self,
        project: &str,
        researcher: &Researcher,
        embedding: &EmbeddingRef,
        query: Option<&str>,
        models: &Models,
    ) -> Result<Vec<Material>, AppError> {
        if !researcher.kind.uses_embeddings() {
            return Err(unavailable("Researcher does not support embedding search"));
        }
        vectors::search_with_vector(self, project, researcher, models, embedding, query).await
    }

    async fn search_embedding(
        &self, project: &str, researcher: &Researcher,
    ) -> Result<Option<SearchEmbedding>, AppError> {
        if !researcher.kind.uses_embeddings() {
            return Ok(None);
        }
        vectors::search_embedding(self, project, researcher).await.map(Some)
    }

    async fn collect_in_graph(
        &self, project: &str, researcher: &Researcher, query: &str, models: &Models,
    ) -> Result<Collected, AppError> {
        if researcher.kind == ResearcherKind::Crawler {
            return self.collect_crawl_state(project, researcher, query, models, false).await;
        }
        self.collect_cited(project, researcher, query, models).await.map(Collected::Materials)
    }
}

impl Database {
    pub(crate) fn valid_git_token_env(name: &str) -> bool {
        files::valid_token_env(name)
    }

    pub(crate) fn validate_crawl_patterns(config: &Value) -> Result<(), AppError> {
        web::patterns(config, "includePatterns")?;
        web::patterns(config, "excludePatterns")?;
        Ok(())
    }

    pub(crate) async fn research_file_samples(
        &self,
        project: &str,
        researcher: &Researcher,
        limit: usize,
    ) -> Result<Vec<Material>, AppError> {
        files::sample(project, researcher, limit).await
    }

    pub(crate) async fn start_admin_crawl(
        &self,
        project: &str,
        id: i32,
        config: Value,
    ) -> Result<bool, AppError> {
        let settings = self.settings(project).await?;
        let models = workspace::models(self, project, &settings.config.ai).await?;
        let pool = self.pool(project)?;
        if !crawl_cache::begin(&pool, id).await? {
            return Ok(false);
        }
        Self::spawn_crawl(pool, id, config, models);
        Ok(true)
    }

    fn spawn_crawl(pool: deadpool_postgres::Pool, id: i32, config: Value, models: Models) {
        let models = models.for_background();
        tokio::spawn(async move {
            if let Err(error) = crawl_cache::build(&pool, id, &config, &models).await {
                eprintln!("crawler {id}: {error}");
            }
        });
    }

    pub(crate) async fn crawl_cache(
        &self,
        project: &str,
        id: i32,
    ) -> Result<Option<Vec<Material>>, AppError> {
        let pool = self.pool(project)?;
        let conn = pool.get().await.map_err(source_error)?;
        let cache = conn
            .query_opt(
                "SELECT body->'cache' FROM dc_routing_authoring WHERE collection='crawl' AND id=$1",
                &[&id],
            )
            .await
            .map_err(source_error)?
            .and_then(|row| row.get::<_, Option<Value>>(0));
        cache
            .filter(Value::is_array)
            .map(serde_json::from_value)
            .transpose()
            .map_err(source_error)
    }

    async fn collect_crawl(
        &self,
        project: &str,
        researcher: &Researcher,
        query: &str,
        models: &Models,
    ) -> Result<Vec<Material>, AppError> {
        match self.collect_crawl_state(project, researcher, query, models, true).await? {
            Collected::Materials(materials) => Ok(materials),
            Collected::Waiting(_) => Err(unavailable("Crawler did not complete")),
        }
    }

    async fn collect_crawl_state(
        &self, project: &str, researcher: &Researcher, query: &str, models: &Models, wait: bool,
    ) -> Result<Collected, AppError> {
        let id = researcher.id;
        let config = &researcher.config;
        if id <= 0 {
            return web::crawl(config, query).await.map(Collected::Materials);
        }
        let pool = self.pool(project)?;
        let old = crawl_cache::read(&pool, id).await?;
        let fingerprint = crawl_cache::fingerprint(config);
        let refresh =
            Duration::from_secs(config["refreshHours"].as_u64().unwrap_or(24).clamp(1, 720) * 3600);
        let pause = Duration::from_secs(60);
        if let Some(state) = &old {
            let has_cache =
                state.body["cache"].is_array() && state.body["fingerprint"] == fingerprint;
            let failed =
                state.body["status"] == "error" && state.age.is_some_and(|age| age < pause);
            if has_cache {
                let outdated = state.age.is_none_or(|age| age >= refresh);
                let changed = state.body["embedding"] != models.embedding_identity();
                if (outdated || changed) && !failed && crawl_cache::begin(&pool, id).await? {
                    Self::spawn_crawl(pool, id, config.clone(), models.clone());
                }
                return crawl_cache::rank(&state.body, researcher, query, models).await.map(Collected::Materials);
            }
            if failed {
                return Err(unavailable(
                    state.body["error"]
                        .as_str()
                        .unwrap_or("Recent crawl failed"),
                ));
            }
        }
        if old.is_none() && self.is_migrated(project) {
            let archived = vectors::crawl(self, project, researcher, query, models).await?;
            if !archived.is_empty() {
                if crawl_cache::begin(&pool, id).await? {
                    Self::spawn_crawl(pool, id, config.clone(), models.clone());
                }
                return Ok(Collected::Materials(archived));
            }
        }
        if crawl_cache::begin(&pool, id).await? {
            Self::spawn_crawl(pool.clone(), id, config.clone(), models.clone());
        }
        let seconds = config["maxCrawlSeconds"]
            .as_u64()
            .unwrap_or(120)
            .clamp(10, 600);
        let limit = Duration::from_secs(seconds + 120);
        if !wait {
            let age = old.as_ref().and_then(|state| state.started_age).unwrap_or_default();
            if old.as_ref().is_some_and(|state| state.body["status"] == "running") && age >= limit {
                return Err(unavailable("A crawl is in progress"));
            }
            // Keep delayed claims below the graph's per-event attempt limit.
            return Ok(Collected::Waiting(Duration::from_secs(limit.as_secs().div_ceil(55))));
        }
        let state = crawl_cache::wait(&pool, id, limit).await?;
        if state.body["status"] != "ok" || state.body["fingerprint"] != fingerprint {
            return Err(unavailable(
                state.body["error"]
                    .as_str()
                    .unwrap_or("Crawler did not create a current cache"),
            ));
        }
        crawl_cache::rank(&state.body, researcher, query, models).await.map(Collected::Materials)
    }

    pub async fn save_workspace(&self, project: &str, changes: Save) -> Result<Settings, AppError> {
        changes.config.validate()?;
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let config = serde_json::to_value(&changes.config).map_err(source_error)?;
        let row = db.query_opt("UPDATE dc_workspace SET
              revision=revision+1, config=$2::jsonb,
              embedding_key=COALESCE($3, CASE WHEN config#>>'{ai,embedding,baseUrl}'=$2::jsonb#>>'{ai,embedding,baseUrl}' THEN embedding_key ELSE '' END),
              chat_key=COALESCE($4, CASE WHEN config#>>'{ai,chat,baseUrl}'=$2::jsonb#>>'{ai,chat,baseUrl}' THEN chat_key ELSE '' END)
              WHERE id=1 AND revision=$1 RETURNING revision, embedding_key <> '', chat_key <> ''",
            &[&changes.revision, &config, &changes.embedding_key, &changes.chat_key]).await.map_err(source_error)?;
        let row = row.ok_or_else(|| {
            AppError::Conflict("Settings changed. Reload the project before saving again.".into())
        })?;
        let mut config = changes.config;
        config.ai.embedding.has_api_key = row.get(1);
        config.ai.chat.has_api_key = row.get(2);
        Ok(Settings {
            revision: row.get(0),
            config,
        })
    }

    pub async fn datasets(&self, project: &str) -> Result<Vec<Value>, AppError> {
        let pool = self.pool(project)?;
        let db = pool.get().await.map_err(source_error)?;
        let rows = db
            .query(
                "SELECT d.id, d.name, d.description, d.source->>'type', b.table_name, b.status,
            b.documents_read, b.chunks_made, d.active_build_id
            FROM datasets d LEFT JOIN dataset_builds b ON b.id = d.active_build_id ORDER BY d.name",
                &[],
            )
            .await
            .map_err(source_error)?;
        Ok(rows.into_iter().map(|r| json!({
            "id":r.get::<_,i32>(0), "name":r.get::<_,String>(1), "description":r.get::<_,String>(2),
            "source":r.get::<_,Option<String>>(3), "table":r.get::<_,Option<String>>(4), "status":r.get::<_,Option<String>>(5),
            "documents":r.get::<_,Option<i32>>(6), "chunks":r.get::<_,Option<i32>>(7), "activeBuildId":r.get::<_,Option<i32>>(8)
        })).collect())
    }
}

fn top_k(config: &Value, default: usize) -> usize {
    config["topK"]
        .as_u64()
        .map_or(default, |k| k.clamp(1, 20) as usize)
}

fn unavailable(message: &str) -> AppError {
    AppError::Unavailable(message.into())
}
