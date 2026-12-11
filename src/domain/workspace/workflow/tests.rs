use super::*;
use crate::domain::workspace::{
    artifacts::RunArtifacts, Ai, Config, Endpoint, RunRequest, RunResult, RunSource,
    SearchEmbedding, Settings,
};
use crate::domain::{graph, ContextExecutor, Document, Query, Sources};
use async_trait::async_trait;
use axum::{http::StatusCode, routing::post, Json, Router};
use ruvent_graph::{Event, Preparation, Run};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

#[derive(Default)]
struct Memory(Mutex<HashMap<String, Value>>);
#[async_trait]
impl RunArtifacts for Memory {
    async fn read(&self, key: &str) -> std::result::Result<Option<Value>, AppError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    async fn insert(&self, key: &str, value: &Value) -> std::result::Result<(), AppError> {
        self.0
            .lock()
            .unwrap()
            .entry(key.into())
            .or_insert_with(|| value.clone());
        Ok(())
    }
}

struct Fixture {
    artifacts: Arc<Memory>,
    config: Config,
    observed_vectors: Mutex<Vec<(i32, Option<String>)>>,
    second_prefix: String,
}

impl Fixture {
    fn material() -> Vec<Material> {
        let text = "Meridian v2 upload limit is 64 MiB.";
        vec![Material {
            title: "Meridian settings".into(),
            text: text.into(),
            origin: None,
            score: Some(0.95),
            citation: Some(evidence::captured_citation(
                "test",
                "limit",
                None,
                "Meridian settings",
                None,
                text,
            )),
        }]
    }
}

#[async_trait]
impl Store for Fixture {
    async fn settings(&self, _: &str) -> std::result::Result<Settings, AppError> {
        Ok(Settings {
            revision: 1,
            config: self.config.clone(),
        })
    }

    async fn keys(&self, _: &str, _: &Ai) -> std::result::Result<(String, String), AppError> {
        Ok((String::new(), String::new()))
    }

    fn run_artifacts(
        &self,
        _: &str,
        _: &str,
    ) -> std::result::Result<Option<Arc<dyn RunArtifacts>>, AppError> {
        Ok(Some(self.artifacts.clone()))
    }

    async fn collect(
        &self,
        _: &str,
        researcher: &super::super::Researcher,
        query: &str,
        model: &Models,
    ) -> std::result::Result<Vec<Material>, AppError> {
        if researcher.kind == super::super::ResearcherKind::Pgvector {
            let prefix = if researcher.id == 2 {
                &self.second_prefix
            } else {
                ""
            };
            model.embed_cached(&[format!("{prefix}{query}")]).await?;
        }
        Ok(Self::material())
    }

    async fn collect_cited_vector(
        &self,
        _: &str,
        researcher: &super::super::Researcher,
        embedding: &EmbeddingRef,
        query: Option<&str>,
        model: &Models,
    ) -> std::result::Result<Vec<Material>, AppError> {
        let values = model.read_embedding(embedding).await?;
        assert_eq!(
            values
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>()
                .len(),
            2
        );
        self.observed_vectors
            .lock()
            .unwrap()
            .push((researcher.id, query.map(str::to_owned)));
        Ok(Self::material())
    }

    async fn search_embedding(
        &self,
        _: &str,
        researcher: &super::super::Researcher,
    ) -> std::result::Result<Option<SearchEmbedding>, AppError> {
        Ok(Some(SearchEmbedding {
            model: None,
            prefix: if researcher.id == 2 {
                self.second_prefix.clone()
            } else {
                String::new()
            },
            needs_text: researcher.id == 2,
        }))
    }
}

#[async_trait]
impl Sources for Fixture {
    async fn put(&self, _: &str, _: Document) -> std::result::Result<(), AppError> {
        unreachable!()
    }
    async fn snapshot(&self, _: &str) -> std::result::Result<Vec<Document>, AppError> {
        unreachable!()
    }
}

async fn fixture(
    fail_first: bool,
    second_prefix: &str,
) -> (Arc<Fixture>, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let count = Arc::new(AtomicUsize::new(0));
    let server_count = count.clone();
    let backend = Router::new().route("/embeddings", post(move |Json(body): Json<Value>| {
        let count = server_count.clone();
        async move {
            let request = count.fetch_add(1, Ordering::SeqCst);
            if fail_first && request == 0 {
                return (StatusCode::TOO_MANY_REQUESTS, Json(json!({"error":"retry"})));
            }
            let data = body["input"].as_array().unwrap().iter().enumerate().map(|(index, _)| {
                json!({"index": index, "embedding": [0.12345678901234568, 0.9876543210987654]})
            }).collect::<Vec<_>>();
            (StatusCode::OK, Json(json!({"data": data})))
        }
    })).route("/chat/completions", post({
        let evaluations = Arc::new(AtomicUsize::new(0));
        move |Json(body): Json<Value>| {
            let evaluations = evaluations.clone();
            async move {
        let prompt = body["messages"][1]["content"].as_str().unwrap_or_default();
        let response = if prompt.starts_with("EVAL") && evaluations.fetch_add(1, Ordering::SeqCst) == 0 {
                    r#"{"score":55,"reason":"Missing supplemental constraints","missing":[{"name":"Supplemental constraints","description":"Find the supplemental upload constraints"}]}"#
        } else if prompt.starts_with("EVAL") {
            r#"{"score":100,"reason":"Complete","missing":[]}"#
        } else {
            "The handbook says 64 MiB."
        };
        Json(json!({"choices":[{"message":{"content":response}}]}))
            }
        }
    }));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(socket, backend).await.unwrap();
    });
    let mut config: Config = serde_json::from_value(json!({
        "researchers": [
            {"id":1,"name":"A","type":"pgvector","enabled":true,"keywords":["upload"],"groupId":1},
            {"id":2,"name":"B","type":"pgvector","enabled":true,"keywords":["upload"],"groupId":1}
        ],
        "groups": [{"id":1,"name":"Main","routerId":1}],
        "routers": [{"id":1,"name":"Terms","stage":{"steps":[{"type":"keyword","topK":2}]}}]
    }))
    .unwrap();
    config.ai.embedding = Endpoint {
        base_url: format!("http://{address}"),
        model: "fixture".into(),
        ..Default::default()
    };
    (
        Arc::new(Fixture {
            artifacts: Arc::default(),
            config,
            observed_vectors: Mutex::default(),
            second_prefix: second_prefix.into(),
        }),
        count,
        server,
    )
}

async fn evaluate_event(run: &mut Run, event: &Event, executor: &ContextExecutor) {
    run.accept_delivery(event).unwrap();
    let Preparation::Work(work) = run.prepare(event).unwrap() else {
        return;
    };
    let decision = work
        .evaluate(executor)
        .await
        .unwrap_or_else(|error| panic!("{} {:?}: {error}", event.node, event.stage));
    run.commit(decision).unwrap();
}

async fn run_workflow(store: Arc<Fixture>, reverse: bool) -> (RunResult, usize) {
    run_plan(
        store,
        graph::workspace_plan("test"),
        RunSource::Mcp,
        None,
        reverse,
    )
    .await
}

async fn run_plan(
    store: Arc<Fixture>,
    plan: ruvent_graph::Plan,
    source: RunSource,
    mode: Option<Mode>,
    reverse: bool,
) -> (RunResult, usize) {
    let executor = ContextExecutor::new(store.clone()).with_workspace(store.clone());
    let query = Query {
        query: "Meridian v2 upload limit".into(),
        effort: Effort::Light,
        size: None,
    };
    let job = Job {
        request: RunRequest {
            source,
            mode,
            ..RunRequest::api(query)
        },
        settings: store.settings("test").await.unwrap(),
        original_query: None,
    };
    let mut run = Run::new(plan, "run".into()).unwrap();
    let entry = run.plan().entries.first().unwrap().clone();
    run.register_input(
        &entry,
        Message {
            id: "entry".into(),
            kind: "context.request".into(),
            group: "request".into(),
            value: encode(job).unwrap(),
        },
    )
    .unwrap();
    for iterations in 1..700 {
        let mut ready = run.ready();
        if reverse {
            ready.reverse();
        }
        let event = ready
            .first()
            .unwrap_or_else(|| panic!("workflow stalled after {iterations} events"));
        evaluate_event(&mut run, event, &executor).await;
        if iterations == 30 {
            // Reconstruct the graph while work remains queued, as a new worker does.
            let snapshot = serde_json::to_value(&run).unwrap();
            run = serde_json::from_value(snapshot).unwrap();
        }
        if let Some(result) = run.result() {
            return (
                decode(result).expect("graph should publish a RunResult"),
                iterations,
            );
        }
    }
    panic!("workflow did not finish within the expected event budget")
}

#[tokio::test]
async fn hybrid_search_shares_embeddings_and_keeps_the_original_query() {
    let (mut store, count, server) = fixture(false, "").await;
    Arc::get_mut(&mut store).unwrap().config.researchers[1].kind =
        super::super::ResearcherKind::Hybrid;
    let (result, events) = run_workflow(store.clone(), true).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let mut seen = store.observed_vectors.lock().unwrap().clone();
    seen.sort_by_key(|(id, _)| *id);
    assert_eq!(
        seen,
        vec![(1, None), (2, Some("Meridian v2 upload limit".into()))]
    );
    assert_eq!(result.answer.coverage, crate::domain::Coverage::Ok);
    assert!(result.answer.context.contains("64 MiB"));
    assert!(events > 30);
    server.abort();
}

#[tokio::test]
async fn failed_embedding_does_not_poison_the_next_consumer() {
    let (store, count, server) = fixture(true, "").await;
    let (result, _) = run_workflow(store.clone(), false).await;
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(store.observed_vectors.lock().unwrap().len(), 1);
    assert_eq!(result.answer.coverage, crate::domain::Coverage::Ok);
    assert_eq!(
        result
            .pairs
            .iter()
            .filter(|pair| pair.error.is_some())
            .count(),
        1
    );
    server.abort();
}

#[tokio::test]
async fn effective_query_prefix_produces_a_distinct_embedding() {
    let (store, count, server) = fixture(false, "query: ").await;
    let (result, _) = run_workflow(store.clone(), false).await;
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(store.observed_vectors.lock().unwrap().len(), 2);
    assert_eq!(result.answer.coverage, crate::domain::Coverage::Ok);
    server.abort();
}

#[tokio::test]
async fn web_reevaluation_enqueues_a_second_round_and_reuses_approved_items() {
    let (mut store, count, server) = fixture(false, "").await;
    let setup = Arc::get_mut(&mut store).unwrap();
    setup.config.ai.chat = setup.config.ai.embedding.clone();
    setup.config.plan.prompts.evaluate = "EVAL {{query}}\n{{context}}".into();
    let (result, _) = run_plan(
        store,
        graph::workspace_plan("test"),
        RunSource::Web,
        Some(Mode::Reevaluate),
        true,
    )
    .await;
    assert_eq!(count.load(Ordering::SeqCst), 2);
    let trace = result.plan.unwrap();
    assert_eq!(trace["rounds"].as_array().unwrap().len(), 2);
    assert_eq!(trace["stop"], "passed");
    let answers = result.answers.unwrap();
    assert!(answers["before"]["text"].is_string());
    assert!(answers["after"]["text"].is_string());
    assert!(result.answer.context.contains("64 MiB"));
    server.abort();
}

#[tokio::test]
async fn project_policy_can_withhold_new_item_results_before_release() {
    use crate::domain::project_graph::{
        Action, Destination, GraphDefinition, PolicyGraph, PolicyNode, PublishedGraph,
    };
    let (store, _, server) = fixture(false, "").await;
    let policy = PolicyGraph {
        entry: "hold".into(),
        max_steps: 1,
        nodes: [(
            "hold".into(),
            PolicyNode {
                body: Action::WithholdResearchItem,
                on_pass: Destination::Resume,
                on_fail: Destination::Reject,
            },
        )]
        .into(),
    };
    let plan = PublishedGraph::compile(
        GraphDefinition {
            research_item: Some(policy),
            ..Default::default()
        },
        graph::workspace_plan("test"),
    )
    .unwrap()
    .plan;
    let (result, _) = run_plan(store, plan, RunSource::Mcp, None, true).await;
    assert!(result.answer.citations.is_empty());
    assert!(result.answer.context.is_empty());
    assert_eq!(result.answer.coverage, crate::domain::Coverage::None);
    server.abort();
}
