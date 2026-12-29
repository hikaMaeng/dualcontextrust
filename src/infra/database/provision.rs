use super::{catalog, database_name, Failure, Settings, MIGRATION};
use crate::domain::workspace::{Config, Group, Router, Stage, Writer, WriterEngine, WriterMode};
use std::{future::Future, time::Duration};
use tokio_postgres::{Client, NoTls};

pub async fn provision() -> Result<(), Failure> {
    let settings = Settings::load()?;
    let password = std::env::var("DC_PG_ADMIN_PASSWORD")?;
    let admin = connect(&settings, &password).await?;
    admin
        .query_one("SELECT pg_advisory_lock(718472101)", &[])
        .await?;
    catalog::setup(&admin, &settings).await?;
    let projects = admin
        .query(
            "SELECT id,migrated,managed FROM dc_project_registry WHERE state='ready' ORDER BY id",
            &[],
        )
        .await?;
    for row in projects {
        let project: String = row.get(0);
        if let Err(error) = provision_project(
            &settings,
            &admin,
            &password,
            &project,
            row.get(1),
            row.get(2),
        )
        .await
        {
            let reason = error
                .downcast_ref::<tokio_postgres::Error>()
                .and_then(tokio_postgres::Error::as_db_error)
                .map(|error| error.message().to_owned())
                .unwrap_or_else(|| error.to_string());
            return Err(format!("provision {project}: {reason}").into());
        }
    }
    Ok(())
}

pub async fn project_control(shutdown: impl Future<Output = ()>) -> Result<(), Failure> {
    let settings = Settings::load()?;
    let password = std::env::var("DC_PG_ADMIN_PASSWORD")?;
    let admin = connect(&settings, &password).await?;
    admin
        .query_one("SELECT pg_advisory_lock(718472102)", &[])
        .await?;
    let wake = tokio::sync::Notify::new();
    let changes = super::listen(settings.catalog_config(), &wake, None);
    tokio::pin!(changes, shutdown);
    loop {
        let row = admin
            .query_opt(
                "SELECT id,state,migrated,managed FROM dc_project_registry
            WHERE state IN ('starting','deleting') ORDER BY changed_at,id LIMIT 1",
                &[],
            )
            .await?;
        if let Some(row) = row {
            let project: String = row.get(0);
            let state: String = row.get(1);
            let migrated = row.get(2);
            let managed = row.get(3);
            let deleting = state == "deleting";
            let result = if deleting {
                drop_project(&admin, &project, migrated).await
            } else {
                provision_project(&settings, &admin, &password, &project, migrated, managed).await
            };
            let (next, stage, error) = match result {
                Ok(()) if deleting => ("deleted", Some("registry"), None),
                Ok(()) => ("ready", None, None),
                Err(error) => {
                    let reason = error
                        .downcast_ref::<tokio_postgres::Error>()
                        .and_then(tokio_postgres::Error::as_db_error)
                        .map(|error| error.message().to_owned())
                        .unwrap_or_else(|| error.to_string());
                    eprintln!("project {project} {state}: {reason}");
                    (
                        if deleting { "delete-failed" } else { "failed" },
                        deleting.then_some("database"),
                        Some(reason),
                    )
                }
            };
            admin.execute("UPDATE dc_project_registry SET state=$3,delete_stage=$4,error=$5,changed_at=now() WHERE id=$1 AND state=$2",
                &[&project,&state,&next,&stage,&error]).await?;
        } else {
            tokio::select! {
                _ = &mut shutdown => return Ok(()),
                _ = &mut changes => unreachable!(),
                _ = wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
        }
    }
}

async fn connect(settings: &Settings, password: &str) -> Result<Client, Failure> {
    let (admin, connection) = settings
        .connect_as(&settings.catalog_database, "postgres", password)
        .connect(NoTls)
        .await?;
    tokio::spawn(async move {
        if let Err(error) = connection.await {
            eprintln!("postgres: {error}");
        }
    });
    Ok(admin)
}

async fn provision_project(
    settings: &Settings,
    admin: &tokio_postgres::Client,
    password: &str,
    project: &str,
    migrated: bool,
    managed: bool,
) -> Result<(), Failure> {
    let (role, database_name) = names(project, migrated)?;
    let name = format!("\"{role}\"");
    let db_name = format!("\"{database_name}\"");
    if admin
        .query_opt("SELECT 1 FROM pg_roles WHERE rolname=$1", &[&role])
        .await?
        .is_none()
    {
        let role_password = settings.password(project);
        admin.batch_execute(&format!("CREATE ROLE {name} LOGIN PASSWORD '{role_password}' NOSUPERUSER NOCREATEROLE NOCREATEDB NOREPLICATION")).await?;
    }
    if admin
        .query_opt(
            "SELECT 1 FROM pg_database WHERE datname=$1",
            &[&database_name],
        )
        .await?
        .is_none()
    {
        if migrated {
            return Err(format!("Missing restored project database {database_name}").into());
        }
        // Character classification belongs to the database server, not the client.
        let windows: bool = admin
            .query_one("SELECT version() ILIKE '%windows%'", &[])
            .await?
            .get(0);
        let locale = if windows {
            " TEMPLATE template0 ENCODING 'UTF8' LC_COLLATE 'C' LC_CTYPE 'English_United States.1252'"
        } else {
            ""
        };
        admin
            .batch_execute(&format!("CREATE DATABASE {db_name}{locale}"))
            .await?;
    }
    admin
        .batch_execute(&format!(
            "REVOKE ALL ON DATABASE {db_name} FROM PUBLIC; GRANT CONNECT ON DATABASE {db_name} TO {name}"
        ))
        .await?;
    let (mut database, connection) = settings
        .connect_as(&database_name, "postgres", password)
        .connect(NoTls)
        .await?;
    tokio::spawn(async move {
        if let Err(error) = connection.await {
            eprintln!("postgres: {error}");
        }
    });
    database
        .batch_execute(&format!(
            "BEGIN;
             CREATE EXTENSION IF NOT EXISTS vector;
             CREATE EXTENSION IF NOT EXISTS textsearch_ko;
             REVOKE CREATE ON SCHEMA public FROM PUBLIC;
             {MIGRATION}
             {}
             {}
             {}
             {}
             {}
             GRANT USAGE ON SCHEMA public TO {name};
             GRANT SELECT, INSERT, UPDATE ON dc_documents, dc_runs, dc_entry_outbox TO {name};
             GRANT SELECT, INSERT, UPDATE ON dc_integration_bundle TO {name};
             GRANT SELECT, INSERT, UPDATE ON dc_run_claims, dc_run_invocations TO {name};
             GRANT SELECT, INSERT, DELETE ON dc_run_artifacts TO {name};
             GRANT SELECT, INSERT ON dc_graph_revisions TO {name};
             GRANT SELECT, UPDATE ON dc_graph_pointer TO {name};
             GRANT SELECT ON dc_imported_documents TO {name};
             GRANT SELECT, UPDATE ON dc_workspace TO {name};
             GRANT SELECT ON dc_legacy_sources TO {name};
             GRANT USAGE ON SEQUENCE dc_documents_sequence_seq TO {name};
             GRANT SELECT, INSERT, UPDATE, DELETE ON dc_research_admin_ids, dc_routing_authoring TO {name};
             GRANT SELECT, INSERT, UPDATE ON dc_admin_runs, dc_admin_deleted_runs TO {name};
             GRANT USAGE, SELECT ON SEQUENCE dc_admin_runs_number_seq TO {name};
             GRANT SELECT, INSERT, UPDATE, DELETE ON datasets, dataset_builds, dc_dataset_uploads TO {name};
             GRANT SELECT, INSERT, UPDATE ON dc_dataset_bm25_corpus TO {name};
             GRANT SELECT, INSERT ON dc_dataset_bm25_chunks TO {name};
             GRANT SELECT, UPDATE ON hf_settings TO {name};
             GRANT USAGE, SELECT ON SEQUENCE datasets_id_seq, dataset_builds_id_seq TO {name};
             GRANT EXECUTE ON FUNCTION dc_prepare_dataset_table(integer,integer,integer,integer), dc_remove_dataset_table(integer,integer), dc_dataset_run_in_use(integer,integer) TO {name};
             COMMIT;",
            include_str!("research_admin.sql"),
            include_str!("run_admin.sql"),
            include_str!("../../api/data_admin/schema.sql"),
            super::project_graph::SCHEMA,
            include_str!("ui.sql"),
        ))
        .await?;
    if !migrated
        && admin
            .query_opt("SELECT FROM dc_template_jobs WHERE project=$1", &[&project])
            .await?
            .is_some()
    {
        database
            .batch_execute(&format!(
                "CREATE TABLE IF NOT EXISTS dc_template_publication (
                  id integer PRIMARY KEY CHECK (id=1), digest text NOT NULL, collected text NOT NULL);
                 GRANT SELECT, INSERT, UPDATE ON dc_template_publication TO {name};
                 GRANT INSERT, DELETE, UPDATE(body) ON dc_imported_documents TO {name}"
            ))
            .await?;
    }
    if migrated {
        database.batch_execute(&format!(
            "BEGIN; {}
             GRANT SELECT ON datasets, dataset_builds, crawl_pages, crawl_chunks, augment_runs, augment_run_nodes TO {name};
             DO $$ DECLARE source text; BEGIN
                 FOR source IN SELECT table_name FROM dc_legacy_sources LOOP
                     EXECUTE format('GRANT SELECT ON public.%I TO %I', source, '{role}');
                 END LOOP;
             END $$; COMMIT;",
            include_str!("legacy.sql")
        )).await?;
    } else {
        let config = serde_json::to_value(if managed {
            new_config()
        } else {
            Config::default()
        })?;
        let tx = database.transaction().await?;
        let inserted = tx
            .execute(
                "INSERT INTO dc_workspace (id, config) VALUES (1,$1) ON CONFLICT DO NOTHING",
                &[&config],
            )
            .await?;
        if managed && inserted == 1 {
            super::project_graph::seed_verified_writer(&tx, project).await?;
        }
        tx.commit().await?;
    }
    // Fail bootstrap if the configured secret and existing login disagree.
    let (_role, connection) = settings
        .connect_as(&database_name, &role, &settings.password(project))
        .connect(NoTls)
        .await?;
    drop(connection);
    super::project_graph::upgrade_active_policy(&mut database, project).await?;
    Ok(())
}

fn names(project: &str, migrated: bool) -> Result<(String, String), Failure> {
    if project.is_empty()
        || project.len() > 32
        || !project.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
    {
        return Err("Invalid project registry ID".into());
    }
    let role = database_name(project);
    let database = if migrated {
        format!("dc_{project}")
    } else {
        role.clone()
    };
    Ok((role, database))
}

async fn drop_project(admin: &Client, project: &str, migrated: bool) -> Result<(), Failure> {
    let (role, database) = names(project, migrated)?;
    admin.execute("UPDATE dc_project_registry SET delete_stage='database' WHERE id=$1 AND state='deleting'", &[&project]).await?;
    admin
        .batch_execute(&format!(
            "DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)"
        ))
        .await?;
    admin
        .batch_execute(&format!("DROP ROLE IF EXISTS \"{role}\""))
        .await?;
    admin
        .execute("DELETE FROM dc_template_jobs WHERE project=$1", &[&project])
        .await?;
    Ok(())
}

fn new_config() -> Config {
    let mut config = Config {
        routers: vec![Router {
            id: 1,
            name: "전역 라우터".into(),
            stage: Stage::default(),
        }],
        groups: vec![Group {
            id: 1,
            name: "전역".into(),
            description: String::new(),
            router_id: 1,
            procedure_router_id: None,
        }],
        writers: vec![Writer {
            id: 1,
            name: "기본 조립".into(),
            engine: WriterEngine::Template,
            mode: WriterMode::Batch,
            prompt: String::new(),
            active: true,
        }],
        ..Config::default()
    };
    config.plan.reevaluate.max_rounds = 1;
    config.plan.reevaluate.max_new_items = 2;
    config
}
