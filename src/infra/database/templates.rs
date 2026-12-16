use super::{database_name, source_error, Database, Failure};
use crate::domain::AppError;
use std::{path::Path, process::Stdio, sync::Arc, time::Duration};
use tokio::process::Command;
use tokio_postgres::Client;

impl Database {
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

    // Only the HTTP process consumes this queue, never the per-project inference workers.
    pub async fn run_templates(self: Arc<Self>) {
        tokio::join!(self.template_lane(false), self.template_lane(true));
    }

    async fn template_lane(&self, offline: bool) {
        loop {
            if let Err(error) = self.template_next(offline).await {
                eprintln!("template queue: {error}");
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    async fn template_next(&self, offline: bool) -> Result<(), Failure> {
        let db = self.control.get().await?;
        let Some(row) = db
            .query_opt(
                "SELECT j.project,j.kind,j.payload FROM dc_template_jobs j
          JOIN dc_project_registry r ON r.id=j.project WHERE r.state='ready' AND r.managed
          AND NOT r.migrated AND j.stage IN ('queued','collecting','indexing')
          AND (j.kind LIKE 'archive%')=$1
          ORDER BY j.updated_at,j.project LIMIT 1",
                &[&offline],
            )
            .await?
        else {
            return Ok(());
        };
        let id: String = row.get(0);
        let kind: String = row.get(1);
        let payload: Option<Vec<u8>> = row.get(2);
        let dir = std::env::temp_dir().join(format!("dc-knowledge-{}", uuid::Uuid::now_v7()));
        tokio::fs::create_dir(&dir).await?;
        let result = self.template_run(&db, &dir, &id, &kind, payload).await;
        let _ = tokio::fs::remove_dir_all(&dir).await;
        let stage = match result {
            Ok(()) => "ready",
            Err(err) => {
                eprintln!("template {id}: {err}");
                let current: String = db
                    .query_one(
                        "SELECT stage FROM dc_template_jobs WHERE project=$1",
                        &[&id],
                    )
                    .await?
                    .get(0);
                match current.as_str() {
                    "collecting" => "collection-failed",
                    _ if err.to_string() == "invalid archive" => "archive-failed",
                    _ => "index-failed",
                }
            }
        };
        db.execute(
            "UPDATE dc_template_jobs SET stage=$2,updated_at=now() WHERE project=$1",
            &[&id, &stage],
        )
        .await?;
        Ok(())
    }

    async fn template_run(
        &self,
        db: &Client,
        dir: &Path,
        id: &str,
        kind: &str,
        payload: Option<Vec<u8>>,
    ) -> Result<(), Failure> {
        let run = |action: &str| {
            let mut c = Command::new("/usr/local/bin/python3.12");
            c.env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("HOME", dir)
                .env("TZ", "Asia/Seoul")
                .env("PYTHONUTF8", "1")
                .args([
                    "-B",
                    "-u",
                    "/opt/dualcontext/commonsense/recipe/worker.py",
                    action,
                ])
                .arg(dir)
                .arg(id)
                .arg(kind)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .kill_on_drop(true);
            c
        };
        let path = dir.join("edition.zip");
        let data = if let Some(bytes) = payload {
            tokio::fs::write(&path, &bytes).await?;
            bytes
        } else {
            db.execute(
                "UPDATE dc_template_jobs SET stage='collecting',updated_at=now() WHERE project=$1",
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
        db.execute("UPDATE dc_template_jobs SET stage='indexing',payload=$2,updated_at=now() WHERE project=$1",&[&id,&data]).await?;
        let role = database_name(id);
        let mut cmd = run("install");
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
        if status.code() == Some(3) {
            return Err("invalid archive".into());
        }
        if !status.success() {
            return Err("indexing failed".into());
        }
        let day = tokio::fs::read_to_string(dir.join("asof")).await?;
        db.execute(
            "UPDATE dc_template_jobs SET collected=$2 WHERE project=$1",
            &[&id, &day],
        )
        .await?;
        Ok(())
    }
}
