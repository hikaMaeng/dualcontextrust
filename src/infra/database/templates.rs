use super::{database_name, source_error, Database, Failure};
use crate::domain::AppError;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;
use tokio_postgres::Client;

struct TemplateJob {
    id: String,
    kind: String,
    payload: Option<Vec<u8>>,
    previous: Option<Vec<u8>>,
}

impl Database {
    pub async fn refresh_template(
        &self,
        project: &str,
        email: &str,
        source: &str,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        let archive = match source {
            "online" | "retry" if bytes.is_empty() => None,
            "archive" if bytes.starts_with(b"PK\x03\x04") => Some(bytes),
            _ => return Err(AppError::BadRequest("Invalid refresh source or ZIP".into())),
        };
        let mut db = self.control.get().await.map_err(source_error)?;
        let tx = db.transaction().await.map_err(source_error)?;
        // Serialize with deletion and never let a member start an outbound collection.
        if tx
            .query_opt(
                "SELECT id FROM dc_project_registry r JOIN dc_project_owners o ON o.project=r.id
             WHERE r.id=$1 AND o.email=$2 AND r.managed AND NOT r.migrated AND r.state='ready'
             FOR UPDATE OF r",
                &[&project, &email],
            )
            .await
            .map_err(source_error)?
            .is_none()
        {
            return Err(AppError::NotFound("Template not available".into()));
        }
        let changed = tx
            .execute(
                "UPDATE dc_template_jobs SET refresh_stage='queued',updated_at=now(),
             refresh_source=CASE WHEN $2='retry' THEN refresh_source ELSE $2 END,
             pending=CASE WHEN $2='retry' THEN pending ELSE $3 END
             WHERE project=$1 AND stage='ready' AND payload IS NOT NULL AND collected IS NOT NULL
               AND (refresh_stage IS NULL OR refresh_stage='ready' OR refresh_stage LIKE '%-failed')
               AND ($2<>'retry' OR (refresh_stage='index-failed' AND pending IS NOT NULL))",
                &[&project, &source, &archive],
            )
            .await
            .map_err(source_error)?;
        if changed != 1 {
            return Err(AppError::Conflict(
                "Template is not ready for this update".into(),
            ));
        }
        tx.commit().await.map_err(source_error)?;
        Ok(())
    }

    pub async fn template_archive(&self, project: &str, email: &str) -> Result<Vec<u8>, AppError> {
        let db = self.control.get().await.map_err(source_error)?;
        db.query_opt(
            "SELECT payload FROM dc_template_jobs j JOIN dc_project_owners o USING(project)
          JOIN dc_project_registry r ON r.id=j.project WHERE j.project=$1 AND o.email=$2
          AND r.state='ready' AND j.stage='ready' AND payload IS NOT NULL",
            &[&project, &email],
        )
        .await
        .map_err(source_error)?
        .map(|r| r.get(0))
        .ok_or_else(|| AppError::NotFound("Template not available".into()))
    }

    pub async fn retry_template(&self, project: &str, email: &str) -> Result<(), AppError> {
        let db = self.control.get().await.map_err(source_error)?;
        let changed = db
            .execute(
                "UPDATE dc_template_jobs j SET stage='queued',updated_at=now()
          FROM dc_project_owners o,dc_project_registry r WHERE j.project=$1 AND o.project=j.project
          AND r.id=j.project AND o.email=$2 AND r.state='ready' AND j.stage LIKE '%-failed'",
                &[&project, &email],
            )
            .await
            .map_err(source_error)?;
        if changed == 0 {
            return Err(AppError::NotFound("Template not available".into()));
        }
        Ok(())
    }

    // The session is never pooled. All template writes use the same connection
    // as the lock, so a previous owner cannot finish a job after takeover.
    pub async fn web_owner(
        &self,
    ) -> Result<
        (
            Client,
            tokio::task::JoinHandle<Result<(), tokio_postgres::Error>>,
        ),
        Failure,
    > {
        let (db, conn) = self
            .settings
            .catalog_config()
            .connect(tokio_postgres::NoTls)
            .await?;
        let session = tokio::spawn(conn);
        if !db
            .query_one("SELECT pg_try_advisory_lock(266805, 1)", &[])
            .await?
            .get::<_, bool>(0)
        {
            return Err("Another web server owns this catalog".into());
        }
        Ok((db, session))
    }

    pub async fn recover_authoring(&self) -> Result<(), Failure> {
        for project in self.project_ids() {
            let db = self.pool(&project)?.get().await?;
            db.batch_execute(include_str!("recover_authoring.sql"))
                .await?;
        }
        Ok(())
    }

    pub async fn run_templates(&self, db: &Client) {
        tokio::join!(self.template_lane(db, false), self.template_lane(db, true));
    }

    async fn template_lane(&self, db: &Client, offline: bool) {
        loop {
            if let Err(error) = self.template_next(db, offline).await {
                eprintln!("template queue: {error}");
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    async fn template_next(&self, db: &Client, offline: bool) -> Result<(), Failure> {
        let Some(row) = db
            .query_opt(
                "SELECT j.project,j.kind,
                 CASE WHEN j.stage='ready' THEN j.pending ELSE j.payload END,
                 CASE WHEN j.stage='ready' THEN j.payload END
                 FROM dc_template_jobs j JOIN dc_project_registry r ON r.id=j.project
                 WHERE r.state='ready' AND r.managed AND NOT r.migrated AND
                   ((j.stage IN ('queued','collecting','indexing') AND (j.kind LIKE 'archive%')=$1)
                   OR (j.stage='ready' AND j.refresh_stage IN ('queued','collecting','indexing')
                       AND (j.refresh_source='archive')=$1))
                 ORDER BY j.updated_at,j.project LIMIT 1",
                &[&offline],
            )
            .await?
        else {
            return Ok(());
        };
        let job = TemplateJob {
            id: row.get(0),
            kind: row.get(1),
            payload: row.get(2),
            previous: row.get(3),
        };
        let refresh = job.previous.is_some();
        let id = job.id.clone();
        let dir = std::env::temp_dir().join(format!("dc-knowledge-{}", uuid::Uuid::now_v7()));
        tokio::fs::create_dir(&dir).await?;
        let result = self.template_run(db, &dir, job).await;
        let _ = tokio::fs::remove_dir_all(&dir).await;
        match result {
            Ok(day) => {
                let sql = if refresh {
                    "UPDATE dc_template_jobs SET payload=pending,pending=NULL,collected=$2,
                     refresh_stage='ready',refreshed_at=now(),updated_at=now() WHERE project=$1"
                } else {
                    "UPDATE dc_template_jobs SET stage='ready',collected=$2,updated_at=now() WHERE project=$1"
                };
                db.execute(sql, &[&id, &day]).await?;
            }
            Err(err) => {
                eprintln!("template {id}: {err}");
                let field = if refresh { "refresh_stage" } else { "stage" };
                let current: String = db
                    .query_one(
                        &format!("SELECT {field} FROM dc_template_jobs WHERE project=$1"),
                        &[&id],
                    )
                    .await?
                    .get(0);
                let stage = match (current.as_str(), err.to_string().as_str()) {
                    ("collecting", _) => "collection-failed",
                    (_, "invalid archive") => "archive-failed",
                    (_, "older edition") => "outdated-failed",
                    (_, "template conflict") => "conflict-failed",
                    _ => "index-failed",
                };
                db.execute(
                    &format!(
                        "UPDATE dc_template_jobs SET {field}=$2,updated_at=now(),
                     pending=CASE WHEN $2='index-failed' THEN pending END WHERE project=$1"
                    ),
                    &[&id, &stage],
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn template_run(
        &self,
        db: &Client,
        dir: &Path,
        job: TemplateJob,
    ) -> Result<String, Failure> {
        let id = job.id.as_str();
        let kind = job.kind.as_str();
        let refresh = job.previous.is_some();
        let (stage, target) = if refresh {
            ("refresh_stage", "pending")
        } else {
            ("stage", "payload")
        };
        let run = |action: &str| {
            let python =
                std::env::var_os("DC_PYTHON").unwrap_or_else(|| "/usr/local/bin/python3.12".into());
            let worker = std::env::var_os("DC_TEMPLATE_WORKER")
                .unwrap_or_else(|| "/opt/dualcontext/commonsense/recipe/worker.py".into());
            let mut c = Command::new(python);
            c.env_clear();
            if let Some(root) = std::env::var_os("SystemRoot") {
                c.env("SystemRoot", root);
            }
            c.env(
                "PATH",
                std::env::var_os("DC_TEMPLATE_PATH")
                    .unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into()),
            )
            .env("TEMP", dir)
            .env("TMP", dir)
            .env("PGCLIENTENCODING", "UTF8")
            .env("HOME", dir)
            .env("TZ", "Asia/Seoul")
            .env("PYTHONUTF8", "1")
            .args(["-B", "-u"])
            .arg(worker)
            .arg(action)
            .arg(dir)
            .arg(id)
            .arg(kind)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true);
            c
        };
        let path = dir.join("edition.zip");
        let data = if let Some(bytes) = job.payload {
            tokio::fs::write(&path, &bytes).await?;
            bytes
        } else {
            db.execute(
                &format!("UPDATE dc_template_jobs SET {stage}='collecting',updated_at=now() WHERE project=$1"),
                &[&id],
            )
            .await?;
            let status =
                tokio::time::timeout(Duration::from_secs(5400), run("collect").status()).await??;
            if !status.success() {
                return Err("source collection failed".into());
            }
            tokio::fs::read(&path).await?
        };
        if data.len() > 16 * 1024 * 1024 {
            return Err("invalid archive".into());
        }
        db.execute(&format!("UPDATE dc_template_jobs SET {stage}='indexing',{target}=$2,updated_at=now() WHERE project=$1"),&[&id,&data]).await?;
        let role = database_name(id);
        let mut cmd = if let Some(previous) = job.previous {
            let old = dir.join("previous");
            tokio::fs::create_dir(&old).await?;
            tokio::fs::write(old.join("edition.zip"), previous).await?;
            run("refresh")
        } else {
            run("install")
        };
        cmd.env("PGHOST", &self.settings.host)
            .env("PGPORT", self.settings.port.to_string())
            .env("PGDATABASE", &role)
            .env("PGUSER", &role)
            .env("PGPASSWORD", self.settings.password(id));
        for key in ["DC_TEMPLATE_GATEWAY", "DC_TEMPLATE_CHAT_MODEL"] {
            if let Ok(v) = std::env::var(key) {
                if !v.is_empty() {
                    cmd.env(key, v);
                }
            }
        }
        let status = tokio::time::timeout(Duration::from_secs(5400), cmd.status()).await??;
        match status.code() {
            Some(0) => Ok(tokio::fs::read_to_string(dir.join("asof")).await?),
            Some(3) => Err("invalid archive".into()),
            Some(4) => Err("older edition".into()),
            Some(5) => Err("template conflict".into()),
            _ => Err("indexing failed".into()),
        }
    }
}
