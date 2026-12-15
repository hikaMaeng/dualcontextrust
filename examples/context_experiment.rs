//! Execute an isolated document corpus with the same Ruvent plan and executor as a project.
//! One JSON request and one JSON response per line. No database, publishing or network listener.
use async_trait::async_trait;
use dualcontextrust::domain::{
    project_graph::{GraphDefinition, PublishedGraph},
    workspace::{
        self, Ai, Config, Job, Material, Models, Researcher, ResearcherKind, RunRequest, RunSource,
        Settings, Store,
    },
    workspace_plan, AppError, ContextExecutor, Document, Query, Sources,
};
use ruvent_graph::{Message, Preparation, Run};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    query: String,
    documents: Vec<Document>,
    config: Config,
    definition: GraphDefinition,
}

struct Local {
    documents: Vec<Document>,
    settings: Settings,
    activity: Mutex<Vec<Value>>,
}

#[async_trait]
impl Sources for Local {
    async fn put(&self, _: &str, _: Document) -> Result<(), AppError> {
        Err(AppError::BadRequest("Read-only experiment".into()))
    }

    async fn snapshot(&self, _: &str) -> Result<Vec<Document>, AppError> {
        Ok(self.documents.clone())
    }
}

#[async_trait]
impl Store for Local {
    async fn settings(&self, _: &str) -> Result<Settings, AppError> {
        Ok(self.settings.clone())
    }

    async fn keys(&self, _: &str, _: &Ai) -> Result<(String, String), AppError> {
        Ok((
            String::new(),
            std::env::var("DC_EXPERIMENT_MODEL_KEY").unwrap_or_default(),
        ))
    }

    async fn record_run_activity(
        &self,
        _: &str,
        _: &str,
        phase: &str,
        value: &Value,
    ) -> Result<(), AppError> {
        self.activity
            .lock()
            .unwrap()
            .push(json!({"phase":phase,"value":value}));
        Ok(())
    }

    async fn collect(
        &self,
        _: &str,
        researcher: &Researcher,
        query: &str,
        _: &Models,
    ) -> Result<Vec<Material>, AppError> {
        if researcher.kind != ResearcherKind::Documents {
            return Err(AppError::BadRequest(
                "Only document researchers are available offline".into(),
            ));
        }
        let top = researcher.config["topK"].as_u64().unwrap_or(6).clamp(1, 20);
        Ok(workspace::cited_document_materials(query, &self.documents)
            .into_iter()
            .take(top as usize)
            .collect())
    }
}

async fn execute(line: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let Input {
        query,
        documents,
        config,
        definition,
    } = serde_json::from_str(line)?;
    for doc in &documents {
        doc.validate()?;
    }
    config.validate()?;
    if config.ai.chat.model.trim().is_empty()
        || !config.ai.embedding.base_url.is_empty()
        || config
            .researchers
            .iter()
            .any(|r| r.kind != ResearcherKind::Documents)
    {
        return Err("Expected a configured chat model and document researchers only".into());
    }
    let url = reqwest::Url::parse(&config.ai.chat.base_url)?;
    if !matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Only a loopback model endpoint is allowed".into());
    }
    let graph = PublishedGraph::compile(definition, workspace_plan("experiment"))?;
    graph.verify("experiment")?;
    let settings = Settings {
        revision: 1,
        config,
    };
    let store = Arc::new(Local {
        documents,
        settings: settings.clone(),
        activity: Mutex::default(),
    });
    let executor = ContextExecutor::new(store.clone()).with_workspace(store.clone());
    let mut request = RunRequest::api(Query {
        query,
        effort: Default::default(),
        size: None,
    });
    request.source = RunSource::Web;
    let job = Job {
        request,
        settings,
        original_query: None,
        path: None,
    };
    let entry = graph.plan.entries.first().ok_or("missing entry")?.clone();
    let mut run = Run::new(graph.plan, uuid::Uuid::now_v7().to_string())?;
    run.register_input(
        &entry,
        Message {
            id: "input".into(),
            kind: "context.request".into(),
            group: "request".into(),
            value: serde_json::to_value(&job)?,
        },
    )?;
    let mut nodes = Vec::new();
    while run.result().is_none() {
        let events = run.ready();
        let e = events.first().ok_or("graph stalled")?;
        run.accept_delivery(e)?;
        let Preparation::Work(work) = run.prepare(e)? else {
            continue;
        };
        nodes.push(json!({"node":e.node,"stage":e.stage}));
        run.commit(work.evaluate(&executor).await?)?;
    }
    let activity = store.activity.lock().unwrap();
    let snapshot = serde_json::to_value(&run)?;
    let effective = Run::snapshot_body_result(&snapshot, "cite-plan")
        .and_then(|body| body.pointer("/plan/job"));
    let mut config = effective
        .and_then(|v| v.pointer("/settings/config"))
        .cloned()
        .unwrap_or(Value::Null);
    if let Some(mode) = effective
        .and_then(|v| v.pointer("/request/mode"))
        .filter(|v| v.is_string())
    {
        config["plan"]["mode"] = mode.clone();
    }
    Ok(json!({
        "revision":graph.revision, "result":run.result(), "events":nodes, "activity":*activity,
        "inputConfig":job.settings.config, "config":config, "path":effective.map(|v| &v["path"])
    }))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--capabilities") {
        println!(
            "{}",
            json!({"experimentalDecomposition":cfg!(feature = "experiment-decomposition")})
        );
        return Ok(());
    }
    for line in io::stdin().lock().lines() {
        let response = execute(&line?)
            .await
            .unwrap_or_else(|e| json!({"error":e.to_string()}));
        println!("{response}");
        io::stdout().flush()?;
    }
    Ok(())
}
