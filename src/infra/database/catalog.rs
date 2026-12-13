use super::{source_error, Database, Failure, Settings};
use crate::domain::AppError;
use serde::{Deserialize, Serialize};
use tokio_postgres::Client;

pub(super) const ROLE: &str = "dc_workspace_catalog";

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS dc_project_registry (
        id text PRIMARY KEY,
        name text NOT NULL,
        migrated boolean NOT NULL DEFAULT false,
        state text NOT NULL CHECK (state IN ('starting','ready','failed','deleting','delete-failed','deleted')),
        delete_stage text,
        managed boolean NOT NULL DEFAULT true,
        error text,
        changed_at timestamptz NOT NULL DEFAULT now()
    );
    CREATE TABLE IF NOT EXISTS dc_model_slots (
        id text PRIMARY KEY,
        model text NOT NULL,
        project text NOT NULL,
        expires_at timestamptz NOT NULL
    );
    CREATE INDEX IF NOT EXISTS dc_model_slots_model ON dc_model_slots (model,expires_at);
";

#[derive(Deserialize)]
pub struct NewProject {
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_stage: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub creating: bool,
}

impl Database {
    pub async fn catalog(&self) -> Result<Vec<ProjectEntry>, AppError> {
        let db = self.control.get().await.map_err(source_error)?;
        let rows = db.query("SELECT id,name,state,delete_stage FROM dc_project_registry WHERE state <> 'deleted' ORDER BY lower(name),id", &[]).await.map_err(source_error)?;
        drop(db);
        if rows
            .iter()
            .any(|row| row.get::<_, &str>(2) == "ready" && self.pool(row.get(0)).is_err())
        {
            self.refresh_projects().await.map_err(source_error)?;
        }
        Ok(rows
            .into_iter()
            .map(|row| {
                let state: String = row.get(2);
                ProjectEntry {
                    id: row.get(0),
                    name: row.get(1),
                    creating: state == "starting",
                    state,
                    delete_stage: row.get(3),
                }
            })
            .collect())
    }

    pub async fn create_project(&self, project: NewProject) -> Result<(), AppError> {
        let id = project.id.trim();
        let name = project.name.trim();
        if !valid_slug(id) || name.is_empty() || name.chars().count() > 80 {
            return Err(AppError::BadRequest("Invalid project name or ID".into()));
        }
        let db = self.control.get().await.map_err(source_error)?;
        let count = db.execute(
            "INSERT INTO dc_project_registry(id,name,state) VALUES ($1,$2,'starting')
             ON CONFLICT (id) DO UPDATE SET name=EXCLUDED.name, state='starting', migrated=false, managed=true,
             changed_at=now(),error=NULL,delete_stage=NULL WHERE dc_project_registry.state='deleted' OR
             (dc_project_registry.state='failed' AND dc_project_registry.managed AND dc_project_registry.name=EXCLUDED.name)",
            &[&id,&name],
        ).await.map_err(source_error)?;
        if count == 0 {
            return Err(AppError::Conflict("Project ID already exists".into()));
        }
        Ok(())
    }

    pub async fn delete_project(&self, project: &str) -> Result<String, AppError> {
        let db = self.control.get().await.map_err(source_error)?;
        let row = db.query_opt(
            "UPDATE dc_project_registry SET state='deleting', delete_stage=COALESCE(delete_stage,'queued'), changed_at=now()
             WHERE id=$1 AND state NOT IN ('deleted','starting') RETURNING delete_stage",
            &[&project],
        ).await.map_err(source_error)?;
        let Some(row) = row else {
            let starting = db
                .query_opt(
                    "SELECT 1 FROM dc_project_registry WHERE id=$1 AND state='starting'",
                    &[&project],
                )
                .await
                .map_err(source_error)?;
            return Err(if starting.is_some() {
                AppError::Conflict("Project is still starting".into())
            } else {
                AppError::NotFound("Unknown project".into())
            });
        };
        self.projects.write().unwrap().remove(project);
        Ok(row.get(0))
    }
}

pub(super) async fn setup(admin: &Client, settings: &Settings) -> Result<(), Failure> {
    let role = ROLE;
    admin.batch_execute(SCHEMA).await?;
    admin.batch_execute(include_str!("auth.sql")).await?;
    if admin
        .query_opt("SELECT 1 FROM pg_roles WHERE rolname=$1", &[&role])
        .await?
        .is_none()
    {
        let password = settings.password(role);
        admin.batch_execute(&format!("CREATE ROLE {role} LOGIN PASSWORD '{password}' NOSUPERUSER NOCREATEROLE NOCREATEDB NOREPLICATION")).await?;
    }
    admin.batch_execute(&format!("GRANT CONNECT ON DATABASE postgres TO {role};
        GRANT USAGE ON SCHEMA public TO {role};
        GRANT SELECT,INSERT ON dc_project_registry TO {role};
        GRANT SELECT,INSERT,DELETE ON dc_model_slots TO {role};
        GRANT SELECT,INSERT,UPDATE,DELETE ON dc_auth_users, dc_auth_sessions TO {role};
        GRANT UPDATE(name,state,migrated,managed,changed_at,error,delete_stage) ON dc_project_registry TO {role};")).await?;
    for project in &settings.projects {
        let name = if project == "dualcontext" {
            "DualContext"
        } else {
            project
        };
        let migrated = settings.migrated.contains(project);
        admin
            .execute(
                "INSERT INTO dc_project_registry(id,name,migrated,state,managed)
            VALUES ($1,$2,$3,'ready',false) ON CONFLICT DO NOTHING",
                &[&project, &name, &migrated],
            )
            .await?;
    }
    Ok(())
}

pub(super) fn valid_slug(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}
