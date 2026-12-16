use super::{source_error, Database};
use crate::domain::{graph, project_graph::PublishedGraph, AppError};
use serde::Serialize;
use serde_json::Value;
use tokio_postgres::{Client, Row, Transaction};

pub(crate) const SCHEMA: &str = include_str!("project_graph.sql");

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GraphPointer {
    generation: i64,
    active_revision: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GraphRevision {
    revision: String,
    created_at: String,
}

impl Database {
    pub async fn active_graph(&self, project: &str) -> Result<Option<PublishedGraph>, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        db.query_opt(
            "SELECT r.revision, r.definition, r.plan FROM dc_graph_pointer p
             JOIN dc_graph_revisions r ON r.revision = p.active_revision WHERE p.id = 1",
            &[],
        )
        .await
        .map_err(source_error)?
        .as_ref()
        .map(|row| read_graph(project, row))
        .transpose()
    }

    pub(crate) async fn graph_pointer(&self, project: &str) -> Result<GraphPointer, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let row = db
            .query_one(
                "SELECT generation, active_revision FROM dc_graph_pointer WHERE id = 1",
                &[],
            )
            .await
            .map_err(source_error)?;
        Ok(read_pointer(&row))
    }

    pub(crate) async fn graph_revisions(
        &self,
        project: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<GraphRevision>, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let rows = db
            .query(
                "SELECT revision, created_at::text FROM dc_graph_revisions
             ORDER BY created_at DESC, revision DESC LIMIT $1 OFFSET $2",
                &[&limit, &offset],
            )
            .await
            .map_err(source_error)?;
        Ok(rows
            .iter()
            .map(|row| GraphRevision {
                revision: row.get(0),
                created_at: row.get(1),
            })
            .collect())
    }

    pub(crate) async fn graph_revision(
        &self,
        project: &str,
        revision: &str,
    ) -> Result<PublishedGraph, AppError> {
        let db = self.pool(project)?.get().await.map_err(source_error)?;
        let row = db
            .query_opt(
                "SELECT revision, definition, plan FROM dc_graph_revisions WHERE revision = $1",
                &[&revision],
            )
            .await
            .map_err(source_error)?
            .ok_or_else(missing_revision)?;
        read_graph(project, &row)
    }

    pub(crate) async fn publish_graph(
        &self,
        project: &str,
        graph: &PublishedGraph,
        expected_generation: i64,
    ) -> Result<GraphPointer, AppError> {
        let mut db = self.pool(project)?.get().await.map_err(source_error)?;
        let tx = db.transaction().await.map_err(source_error)?;
        let state = check_generation(&tx, expected_generation).await?;
        store_revision(&tx, project, graph).await?;
        let state = move_pointer(&tx, state, Some(&graph.revision)).await?;
        tx.commit().await.map_err(source_error)?;
        Ok(state)
    }

    pub(crate) async fn activate_graph(
        &self,
        project: &str,
        revision: Option<&str>,
        expected_generation: i64,
    ) -> Result<GraphPointer, AppError> {
        let mut db = self.pool(project)?.get().await.map_err(source_error)?;
        let tx = db.transaction().await.map_err(source_error)?;
        let state = check_generation(&tx, expected_generation).await?;
        if let Some(revision) = revision {
            let row = tx
                .query_opt(
                    "SELECT revision, definition, plan FROM dc_graph_revisions WHERE revision = $1",
                    &[&revision],
                )
                .await
                .map_err(source_error)?
                .ok_or_else(missing_revision)?;
            read_graph(project, &row)?;
        }
        let state = move_pointer(&tx, state, revision).await?;
        tx.commit().await.map_err(source_error)?;
        Ok(state)
    }
}

fn verified_graph(project: &str) -> Result<PublishedGraph, AppError> {
    let prompts: Value = serde_json::from_str(include_str!("../../domain/workspace/verified-prompts.json"))
        .map_err(source_error)?;
    let definition = serde_json::from_value(serde_json::json!({
        "request":{"entry":"writer","maxSteps":1,"nodes":{"writer":{
            "body":{"implementation":"context-path.v1", "name":"출처 대조와 계산 검산",
                "writer":"verified", "refined":true, "procedure":false,
                "writerPrompt":prompts["writer"], "evaluatePrompt":prompts["evaluate"]},
            "onPass":{"kind":"resume"}, "onFail":{"kind":"reject"}
        }}}
    })).map_err(source_error)?;
    PublishedGraph::compile(definition, graph::workspace_plan(project))
}

#[test]
fn managed_seed_is_a_regular_editable_verified_path() {
    let graph = verified_graph("test").unwrap();
    graph.verify("test").unwrap();
    let saved = serde_json::to_value(&graph.definition).unwrap();
    let path = &saved["request"]["nodes"]["writer"]["body"];
    assert_eq!(path["writer"], "verified");
    assert_eq!(path["procedure"], false);
    assert!(path.get("mode").is_none());
    assert!(path.get("decompose").is_none());
    assert!(path["writerPrompt"].as_str().unwrap().contains("{{pairs}}"));
    assert!(path["evaluatePrompt"].as_str().unwrap().contains("{{items}}"));
}

// Only called in the transaction which inserted a new managed workspace.
// A disabled graph is a deliberate choice and must stay disabled on restart.
pub(super) async fn seed_verified_writer(tx: &Transaction<'_>, project: &str) -> Result<(), AppError> {
    let pointer = tx.query_one(
        "SELECT generation, active_revision FROM dc_graph_pointer WHERE id = 1 FOR UPDATE", &[],
    ).await.map_err(source_error)?;
    let current = read_pointer(&pointer);
    if current.generation == 0 && current.active_revision.is_none() {
        let graph = verified_graph(project)?;
        store_revision(tx, project, &graph).await?;
        move_pointer(tx, current, Some(&graph.revision)).await?;
    }
    Ok(())
}

pub(super) async fn upgrade_active_policy(db: &mut Client, project: &str) -> Result<(), AppError> {
    let tx = db.transaction().await.map_err(source_error)?;
    let pointer = tx.query_one(
        "SELECT generation, active_revision FROM dc_graph_pointer WHERE id = 1 FOR UPDATE", &[],
    ).await.map_err(source_error)?;
    let current = read_pointer(&pointer);
    if let Some(revision) = &current.active_revision {
        let row = tx.query_one("SELECT revision, definition, plan FROM dc_graph_revisions WHERE revision = $1",
            &[revision]).await.map_err(source_error)?;
        let graph = read_graph(project, &row)?;
        if matches!(graph.plan.revision.split('/').next(), Some("context-v3" | graph::PREVIOUS_WORKSPACE_REVISION)) {
            let upgraded = PublishedGraph::compile(graph.definition, graph::workspace_plan(project))?;
            store_revision(&tx, project, &upgraded).await?;
            move_pointer(&tx, current, Some(&upgraded.revision)).await?;
        }
    }
    tx.commit().await.map_err(source_error)
}

/// Bundle data and its precompiled graph must become visible at the same commit.
pub(crate) async fn install_bundle_graph(
    tx: &Transaction<'_>,
    project: &str,
    graph: Option<&PublishedGraph>,
    expected_generation: i64,
) -> Result<(), AppError> {
    let pointer = check_generation(tx, expected_generation).await?;
    if let Some(graph) = graph {
        store_revision(tx, project, graph).await?;
    }
    move_pointer(tx, pointer, graph.map(|g| g.revision.as_str())).await?;
    Ok(())
}

async fn store_revision(tx: &Transaction<'_>, project: &str, graph: &PublishedGraph) -> Result<(), AppError> {
    graph.verify(project)?;
    let definition = serde_json::to_value(&graph.definition).map_err(source_error)?;
    let plan = serde_json::to_value(&graph.plan).map_err(source_error)?;
    tx.execute(
        "INSERT INTO dc_graph_revisions (revision, definition, plan)
         VALUES ($1, $2, $3) ON CONFLICT (revision) DO NOTHING",
        &[&graph.revision, &definition, &plan],
    )
    .await
    .map_err(source_error)?;
    let row = tx
        .query_one(
            "SELECT revision, definition, plan FROM dc_graph_revisions WHERE revision = $1",
            &[&graph.revision],
        )
        .await
        .map_err(source_error)?;
    read_graph(project, &row)?;
    Ok(())
}

fn read_graph(project: &str, row: &Row) -> Result<PublishedGraph, AppError> {
    let graph = PublishedGraph {
        revision: row.get(0),
        definition: serde_json::from_value(row.get::<_, Value>(1)).map_err(source_error)?,
        plan: serde_json::from_value(row.get::<_, Value>(2)).map_err(source_error)?,
    };
    graph.verify(project)?;
    Ok(graph)
}

fn missing_revision() -> AppError {
    AppError::NotFound("Unknown project graph revision".into())
}

fn read_pointer(row: &Row) -> GraphPointer {
    GraphPointer {
        generation: row.get(0),
        active_revision: row.get(1),
    }
}

async fn check_generation(tx: &Transaction<'_>, expected: i64) -> Result<GraphPointer, AppError> {
    let row = tx
        .query_one(
            "SELECT generation, active_revision FROM dc_graph_pointer WHERE id = 1 FOR UPDATE",
            &[],
        )
        .await
        .map_err(source_error)?;
    let state = read_pointer(&row);
    if state.generation != expected {
        return Err(AppError::Conflict(
            "Project graph pointer changed. Read its current generation before updating.".into(),
        ));
    }
    Ok(state)
}

async fn move_pointer(
    tx: &Transaction<'_>,
    current: GraphPointer,
    revision: Option<&str>,
) -> Result<GraphPointer, AppError> {
    if current.active_revision.as_deref() == revision {
        return Ok(current);
    }
    let row = tx.query_one(
        "UPDATE dc_graph_pointer SET generation = generation + 1, active_revision = $1 WHERE id = 1
         RETURNING generation, active_revision",
        &[&revision],
    ).await.map_err(source_error)?;
    Ok(read_pointer(&row))
}
