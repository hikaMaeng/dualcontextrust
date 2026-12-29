use super::{source_error, Database, Failure, Settings};
use crate::domain::AppError;
use serde::{Deserialize, Serialize};
use tokio_postgres::{Client, GenericClient};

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
    CREATE OR REPLACE FUNCTION dc_notify_registry() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN
        PERFORM pg_notify('dc_wakeup', '');
        RETURN NULL;
    END $$;
    CREATE OR REPLACE TRIGGER dc_registry_changed
        AFTER INSERT OR UPDATE OF state,migrated OR DELETE ON dc_project_registry
        FOR EACH ROW EXECUTE FUNCTION dc_notify_registry();
    CREATE TABLE IF NOT EXISTS dc_template_jobs (
        project text PRIMARY KEY REFERENCES dc_project_registry(id) ON DELETE CASCADE,
        kind text NOT NULL,
        stage text NOT NULL DEFAULT 'queued',
        collected text,
        payload bytea,
        updated_at timestamptz NOT NULL DEFAULT now()
    );
    ALTER TABLE dc_template_jobs ADD COLUMN IF NOT EXISTS refresh_stage text;
    ALTER TABLE dc_template_jobs ADD COLUMN IF NOT EXISTS refresh_source text;
    ALTER TABLE dc_template_jobs ADD COLUMN IF NOT EXISTS pending bytea;
    ALTER TABLE dc_template_jobs ADD COLUMN IF NOT EXISTS refreshed_at timestamptz;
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
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default, rename = "integrationOnly")]
    pub integration_only: bool,
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refreshed_at: Option<String>,
    pub id: String,
    pub name: String,
    pub is_owner: bool,
    pub integration_only: bool,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_stage: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub creating: bool,
}

impl Database {
    pub async fn catalog(&self, email: &str) -> Result<Vec<ProjectEntry>, AppError> {
        let db = self.control.get().await.map_err(source_error)?;
        let rows = db
            .query(
                "SELECT id,name,state,delete_stage,is_owner,integration_only,j.kind,j.stage,j.collected,j.refresh_stage, to_char(j.refreshed_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI:SS') FROM dc_project_registry
             JOIN dc_project_access a ON a.project=id LEFT JOIN dc_template_jobs j ON j.project=id
             WHERE email=$1 AND state <> 'deleted' ORDER BY lower(name),id",
                &[&email],
            )
            .await
            .map_err(source_error)?;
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
                let mut state: String = row.get(2);
                let template_stage: Option<String> = row.get(7);
                if state == "ready" {
                    if let Some(stage) = template_stage.as_deref() {
                        if stage != "ready" {
                            state = if stage.ends_with("-failed") {
                                "failed"
                            } else {
                                "starting"
                            }
                            .into();
                        }
                    }
                }
                ProjectEntry {
                    template: row.get(6),
                    template_stage,
                    collected: row.get(8),
                    refresh_stage: row.get(9),
                    refreshed_at: row.get(10),
                    id: row.get(0),
                    name: row.get(1),
                    is_owner: row.get(4),
                    integration_only: row.get(5),
                    creating: state == "starting",
                    state,
                    delete_stage: row.get(3),
                }
            })
            .collect())
    }

    pub async fn create_project(
        &self,
        project: NewProject,
        email: &str,
        archive: Option<&[u8]>,
    ) -> Result<(), AppError> {
        let kind = project.template.as_deref();
        if !matches!(
            kind,
            None | Some("knowledge" | "knowledge-text" | "archive" | "archive-text")
        ) || kind.is_some_and(|s| s.starts_with("archive")) != archive.is_some()
            || archive.is_some_and(|data| !data.starts_with(b"PK\x03\x04"))
        {
            return Err(AppError::BadRequest(
                "Invalid project template or archive".into(),
            ));
        }
        let id = project.id.trim();
        let name = project.name.trim();
        if !valid_slug(id) || name.is_empty() || name.chars().count() > 80 {
            return Err(AppError::BadRequest("Invalid project name or ID".into()));
        }
        let mut db = self.control.get().await.map_err(source_error)?;
        let tx = db.transaction().await.map_err(source_error)?;
        let count = tx.execute(
            "INSERT INTO dc_project_registry(id,name,state,integration_only) VALUES ($1,$2,'starting',$4)
             ON CONFLICT (id) DO UPDATE SET name=EXCLUDED.name, state='starting', migrated=false, managed=true,
             integration_only=EXCLUDED.integration_only, integration_generation=gen_random_uuid(),
             changed_at=now(),error=NULL,delete_stage=NULL WHERE dc_project_registry.state='deleted' OR
             (dc_project_registry.state='failed' AND dc_project_registry.managed AND dc_project_registry.name=EXCLUDED.name
              AND EXISTS (SELECT FROM dc_project_owners WHERE project=$1 AND email=$3))",
            &[&id,&name,&email,&project.integration_only],
        ).await.map_err(source_error)?;
        if count == 0 {
            return Err(AppError::Conflict("Project ID already exists".into()));
        }
        tx.execute("DELETE FROM dc_template_jobs WHERE project=$1", &[&id])
            .await
            .map_err(source_error)?;
        if let Some(kind) = kind {
            tx.execute(
                "INSERT INTO dc_template_jobs(project,kind,payload) VALUES ($1,$2,$3)",
                &[&id, &kind, &archive],
            )
            .await
            .map_err(source_error)?;
        }
        tx.execute("DELETE FROM dc_project_members WHERE project=$1", &[&id])
            .await
            .map_err(source_error)?;
        tx.execute(
            "INSERT INTO dc_project_owners(project,email) VALUES ($1,$2)
                    ON CONFLICT(project) DO UPDATE SET email=EXCLUDED.email",
            &[&id, &email],
        )
        .await
        .map_err(source_error)?;
        tx.commit().await.map_err(source_error)?;
        Ok(())
    }

    pub async fn delete_project(&self, project: &str, email: &str) -> Result<String, AppError> {
        let mut db = self.control.get().await.map_err(source_error)?;
        let tx = db.transaction().await.map_err(source_error)?;
        // Take the same lock as refresh_template before reading its queue state.
        tx.query_opt(
            "SELECT id FROM dc_project_registry WHERE id=$1 FOR UPDATE",
            &[&project],
        )
        .await
        .map_err(source_error)?;
        let row = tx.query_opt(
            "UPDATE dc_project_registry SET state='deleting', delete_stage=COALESCE(delete_stage,'queued'), changed_at=now()
             WHERE id=$1 AND state NOT IN ('deleted','starting')
               AND NOT EXISTS (SELECT FROM dc_template_jobs WHERE project=$1 AND
               ((stage<>'ready' AND stage NOT LIKE '%-failed') OR refresh_stage IN ('queued','collecting','indexing')))
             AND EXISTS (SELECT FROM dc_project_owners WHERE project=$1 AND email=$2) RETURNING delete_stage",
            &[&project,&email],
        ).await.map_err(source_error)?;
        let Some(row) = row else {
            let starting = tx
                .query_opt(
                    "SELECT 1 FROM dc_project_registry WHERE id=$1 AND (state='starting'
                    OR EXISTS (SELECT FROM dc_template_jobs WHERE project=$1 AND
                    refresh_stage IN ('queued','collecting','indexing')))",
                    &[&project],
                )
                .await
                .map_err(source_error)?;
            return Err(if starting.is_some() {
                AppError::Conflict("Project is still starting or updating".into())
            } else {
                AppError::NotFound("Unknown project".into())
            });
        };
        tx.execute("UPDATE dc_integration_tokens SET revoked_at=now() WHERE project=$1 AND revoked_at IS NULL", &[&project])
            .await.map_err(source_error)?;
        tx.execute(
            "DELETE FROM dc_project_members WHERE project=$1",
            &[&project],
        )
        .await
        .map_err(source_error)?;
        tx.commit().await.map_err(source_error)?;
        self.projects.write().unwrap().remove(project);
        Ok(row.get(0))
    }

    pub(crate) async fn project_members(
        &self,
        project: &str,
        owner: &str,
        change: MemberChange<'_>,
    ) -> Result<Vec<String>, AppError> {
        let mut db = self.control.get().await.map_err(source_error)?;
        let tx = db.transaction().await.map_err(source_error)?;
        // Serialize changes with deletion and check current ownership under the lock.
        tx.query_opt(
            "SELECT FROM dc_project_registry r JOIN dc_project_owners o ON o.project=r.id
                      WHERE id=$1 AND email=$2 AND state='ready' FOR UPDATE OF r",
            &[&project, &owner],
        )
        .await
        .map_err(source_error)?
        .ok_or_else(|| AppError::NotFound("Unknown project".into()))?;
        match change {
            MemberChange::List => {}
            MemberChange::Add(email) => {
                if email == owner {
                    return Err(AppError::Conflict("Already the owner".into()));
                }
                let added = tx
                    .execute(
                        "INSERT INTO dc_project_members(project,email)
                     SELECT $1,email FROM dc_auth_users WHERE email=$2 ON CONFLICT DO NOTHING",
                        &[&project, &email],
                    )
                    .await
                    .map_err(source_error)?;
                if added == 0 {
                    return Err(AppError::Conflict(
                        "Unknown account or already a member".into(),
                    ));
                }
            }
            MemberChange::Remove(email) => {
                tx.execute(
                    "DELETE FROM dc_project_members WHERE project=$1 AND email=$2",
                    &[&project, &email],
                )
                .await
                .map_err(source_error)?;
            }
        }
        let rows = tx
            .query(
                "SELECT email FROM dc_project_members WHERE project=$1 ORDER BY email",
                &[&project],
            )
            .await
            .map_err(source_error)?;
        tx.commit().await.map_err(source_error)?;
        Ok(rows.into_iter().map(|row| row.get(0)).collect())
    }
}

pub(crate) enum MemberChange<'a> {
    List,
    Add(&'a str),
    Remove(&'a str),
}

pub(crate) async fn assign_initial_projects(db: &impl GenericClient) -> Result<(), Failure> {
    db.execute(
        "INSERT INTO dc_project_owners(project,email)
                SELECT id, initial.email FROM dc_project_registry
                CROSS JOIN (SELECT CASE WHEN count(*)=1 THEN min(email) END AS email
                            FROM dc_auth_users HAVING count(*)>0) initial
                WHERE state <> 'deleted' ON CONFLICT DO NOTHING",
        &[],
    )
    .await?;
    Ok(())
}

pub(super) async fn setup(admin: &Client, settings: &Settings) -> Result<(), Failure> {
    let role = ROLE;
    let catalog = &settings.catalog_database;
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
    admin.batch_execute(&format!("GRANT CONNECT ON DATABASE \"{catalog}\" TO {role};
        GRANT USAGE ON SCHEMA public TO {role};
        GRANT SELECT,INSERT ON dc_project_registry TO {role};
        GRANT SELECT,INSERT,UPDATE,DELETE ON dc_template_jobs TO {role};
        GRANT SELECT,INSERT,UPDATE ON dc_project_owners TO {role};
        GRANT SELECT,INSERT,DELETE ON dc_project_members TO {role};
        GRANT SELECT ON dc_project_access TO {role};
        GRANT SELECT,INSERT,DELETE ON dc_model_slots TO {role};
        GRANT SELECT,INSERT,UPDATE,DELETE ON dc_auth_users, dc_auth_sessions TO {role};
        GRANT SELECT, INSERT, UPDATE(revoked_at,used_at) ON dc_integration_tokens TO {role};
        GRANT INSERT ON dc_integration_audit TO {role};
        GRANT UPDATE(name,state,migrated,managed,changed_at,error,delete_stage,integration_generation,integration_only) ON dc_project_registry TO {role};")).await?;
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
    assign_initial_projects(admin).await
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
