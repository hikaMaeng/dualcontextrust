mod catalog;
mod templates;
pub(crate) mod model_budget;
pub(crate) mod project_graph;
mod provision;
mod runs;
mod workspace;
pub(crate) use runs::Claim;

#[async_trait::async_trait]
impl crate::domain::ProjectGraphs for Database {
    async fn active_plan(
        &self,
        project: &str,
    ) -> Result<Option<ruvent_graph::Plan>, crate::domain::AppError> {
        self.active_graph(project)
            .await
            .map(|graph| graph.map(|graph| graph.plan))
    }
}

use crate::domain::{AppError, Document, Sources};
use async_trait::async_trait;
use deadpool_postgres::{Manager, Pool};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, sync::RwLock};
use tokio_postgres::{Config, NoTls};

pub(crate) use catalog::{assign_initial_projects, MemberChange};
pub use catalog::{NewProject, ProjectEntry};
pub use provision::{project_control, provision};
pub use runs::{Entry, Runs, SnapshotFault};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;
const MIGRATION: &str = include_str!("schema.sql");

pub struct Database {
    projects: RwLock<BTreeMap<String, (Pool, bool)>>,
    control: Pool,
    settings: Settings,
}

impl Database {
    pub fn connect() -> Result<Self, Failure> {
        let settings = Settings::load()?;
        let control = Pool::builder(Manager::new(
            settings.connect_as("postgres", catalog::ROLE, &settings.password(catalog::ROLE)),
            NoTls,
        ))
        .max_size(6)
        .build()?;
        Ok(Self {
            projects: RwLock::new(BTreeMap::new()),
            control,
            settings,
        })
    }

    pub fn project_ids(&self) -> Vec<String> {
        self.projects.read().unwrap().keys().cloned().collect()
    }

    pub(crate) fn control_pool(&self) -> &Pool {
        &self.control
    }

    pub(crate) fn pool(&self, project: &str) -> Result<Pool, AppError> {
        self.projects
            .read()
            .unwrap()
            .get(project)
            .map(|(pool, _)| pool.clone())
            .ok_or_else(|| AppError::NotFound("Unknown project".into()))
    }

    pub(crate) fn is_migrated(&self, project: &str) -> bool {
        self.projects
            .read()
            .unwrap()
            .get(project)
            .is_some_and(|(_, migrated)| *migrated)
    }

    pub async fn refresh_projects(&self) -> Result<(), Failure> {
        let db = self.control.get().await?;
        let rows = db
            .query(
                "SELECT id,migrated FROM dc_project_registry WHERE state='ready'",
                &[],
            )
            .await?;
        let mut current = self.projects.write().unwrap();
        let mut next = BTreeMap::new();
        for row in rows {
            let project: String = row.get(0);
            let migrated: bool = row.get(1);
            if let Some((pool, previous_mode)) = current
                .remove(&project)
                .filter(|(_, previous_mode)| *previous_mode == migrated)
            {
                next.insert(project, (pool, previous_mode));
                continue;
            }
            let role = database_name(&project);
            let db_name = if migrated {
                format!("dc_{project}")
            } else {
                role.clone()
            };
            let config =
                self.settings
                    .connect_as(&db_name, &role, &self.settings.password(&project));
            let pool = Pool::builder(Manager::new(config, NoTls))
                .max_size(12)
                .build()?;
            next.insert(project, (pool, migrated));
        }
        *current = next;
        Ok(())
    }
}

#[async_trait]
impl Sources for Database {
    async fn put(&self, project: &str, document: Document) -> Result<(), AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let body = serde_json::to_value(&document).map_err(source_error)?;
        let count = db
            .execute(
                "INSERT INTO dc_documents (id, revision, body) VALUES ($1, $2, $3)
             ON CONFLICT (id, revision) DO UPDATE SET body = dc_documents.body
             WHERE dc_documents.body = EXCLUDED.body",
                &[&document.id, &document.revision, &body],
            )
            .await
            .map_err(source_error)?;
        if count == 0 {
            return Err(AppError::Conflict(
                "Document revision already has different content".into(),
            ));
        }
        Ok(())
    }

    async fn snapshot_for(&self, project: &str, query: &str) -> Result<Vec<Document>, AppError> {
        self.snapshot_for_at(project, query, None).await
    }

    async fn snapshot(&self, project: &str) -> Result<Vec<Document>, AppError> {
        self.snapshot_at(project, None).await
    }
}

impl Database {
    pub(crate) async fn snapshot_for_at(
        &self,
        project: &str,
        query: &str,
        max_sequence: Option<i64>,
    ) -> Result<Vec<Document>, AppError> {
        let mut documents = self.snapshot_at(project, max_sequence).await?;
        let words: Vec<_> = query
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty() && word.len() <= 96)
            .map(str::to_owned)
            .take(24)
            .collect();
        if words.is_empty() {
            return Ok(documents);
        }
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let candidates = db
            .query(
                "WITH input AS (
                SELECT to_tsquery('simple', string_agg(quote_literal(term), ' | ')) AS simple,
                       to_tsquery('public.korean', string_agg(quote_literal(term), ' | ')) AS korean
                FROM (SELECT DISTINCT lower(word) AS term FROM unnest($1::text[]) AS word) words
             )
             SELECT id, revision, title, body, origin
             FROM dc_imported_documents, input
             WHERE search @@ input.simple OR search_ko @@ input.korean
             ORDER BY GREATEST(ts_rank_cd(search, input.simple), ts_rank_cd(search_ko, input.korean)) DESC, id
             LIMIT 160",
                &[&words],
            )
            .await
            .map_err(source_error)?;
        documents.extend(candidates.into_iter().map(|row| Document {
            id: row.get(0),
            revision: row.get(1),
            title: row.get(2),
            text: row.get(3),
            origin: row.get(4),
        }));
        Ok(documents)
    }

    async fn snapshot_at(
        &self,
        project: &str,
        max_sequence: Option<i64>,
    ) -> Result<Vec<Document>, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let rows = db.query(
            "SELECT DISTINCT ON (id) body FROM dc_documents WHERE ($1::bigint IS NULL OR sequence<=$1)
             ORDER BY id, sequence DESC LIMIT 501",
            &[&max_sequence],
        ).await.map_err(source_error)?;
        if rows.len() > 500 {
            return Err(AppError::Unavailable(
                "Project exceeds 500 indexed documents".into(),
            ));
        }
        rows.into_iter()
            .map(|row| serde_json::from_value(row.get(0)).map_err(source_error))
            .collect()
    }
}

fn source_error(error: impl std::fmt::Display) -> AppError {
    eprintln!("database: {error}");
    AppError::Unavailable("Project database operation failed".into())
}

struct Settings {
    host: String,
    port: u16,
    projects: Vec<String>,
    secret: String,
    migrated: std::collections::BTreeSet<String>,
}

impl Settings {
    fn load() -> Result<Self, Failure> {
        let secret = env::var("DC_PROJECT_KEY")?;
        if secret.len() < 32 {
            return Err("DC_PROJECT_KEY must be at least 32 bytes".into());
        }
        let value = env::var("DC_PROJECTS").unwrap_or_else(|_| "default".into());
        let mut projects = value
            .split(',')
            .map(str::trim)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let migrated = env::var("DC_LEGACY_PROJECTS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>();
        projects.extend(migrated.iter().cloned());
        projects.sort();
        projects.dedup();
        if projects.is_empty()
            || projects.iter().any(|name| {
                name.is_empty()
                    || name.len() > 32
                    || !name.starts_with(|ch: char| ch.is_ascii_lowercase())
                    || !name
                        .bytes()
                        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'_')
            })
        {
            return Err("DC_PROJECTS expects lowercase project names separated by commas".into());
        }
        Ok(Self {
            host: env::var("DC_PG_HOST").unwrap_or_else(|_| "postgres".into()),
            port: env::var("DC_PG_PORT")
                .unwrap_or_else(|_| "5432".into())
                .parse()?,
            projects,
            secret,
            migrated,
        })
    }

    fn password(&self, project: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"dualcontextrust project role");
        hasher.update(self.secret.as_bytes());
        hasher.update([0]);
        hasher.update(project.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    fn connect_as(&self, database: &str, user: &str, password: &str) -> Config {
        let mut config = Config::new();
        config
            .host(&self.host)
            .port(self.port)
            .dbname(database)
            .user(user)
            .password(password)
            .connect_timeout(std::time::Duration::from_secs(5));
        config
    }
}

fn database_name(project: &str) -> String {
    format!("dc_rust_{project}")
}
