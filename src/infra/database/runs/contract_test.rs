use super::*;
use crate::domain::{ContextExecutor, Document, GraphRunner, Query, Sources};
use crate::domain::workspace::Store;
use crate::infra::events::InlineGraph;
use async_trait::async_trait;
use ruvent_graph::{Action, Activation, Binding, Delivery, EventKind, ExecutionStep, Executor, GatePlan, Inbox, Input, InputPolicy, Node};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const PROJECT: &str = "contracttest";

fn binding(implementation: &str) -> Binding {
    Binding { implementation: implementation.into(), config: Value::Null }
}

fn node(required: &[&str], wait_ms: Option<u64>, body: &str, output: Binding, targets: &[&str]) -> Node {
    Node {
        input: Binding::all_of(InputPolicy {
            required: required.iter().map(|kind| ((*kind).into(), 1)).collect(),
            max_pending: Some(required.len()),
            wait_ms,
        }).unwrap(),
        body: binding(body),
        output,
        targets: targets.iter().map(|target| (*target).into()).collect(),
    }
}

fn plan(nodes: BTreeMap<String, Node>) -> Plan {
    Plan {
        project: PROJECT.into(),
        revision: "workflow-contract-test".into(),
        entries: ["start".into()].into(),
        nodes,
        max_activations: 20,
    }
}

fn message(id: &str, kind: &str) -> Message {
    Message { id: id.into(), kind: kind.into(), group: "request".into(), value: json!(kind) }
}

fn previous_context_graph() -> Plan {
    use crate::domain::workspace::parallel;
    let mut item = node(&["context.cite.task"], None, parallel::ITEM_BODY,
        binding(parallel::ITEM_OUTPUT), &["cite-item", "cite-join"]);
    item.input = binding(parallel::ITEM_INPUT).with_observed_input_kinds(["context.cite.task", "context.cite.parent"]).unwrap();
    let mut join = node(&["context.cite.plan"], None, parallel::JOIN_BODY, binding("context-written.v1"), &["compare"]);
    join.input = binding(parallel::JOIN_INPUT).with_observed_input_kinds(["context.cite.plan", parallel::ITEM_RESULT]).unwrap();
    Plan {
        project: PROJECT.into(),
        revision: crate::domain::graph::PREVIOUS_WORKSPACE_REVISION.into(),
        entries: ["route".into()].into(),
        nodes: [
            ("route".into(), node(&["context.request"], None, "context-cite-route.v1", binding("context-cite-routed.v1"), &["cite-plan"])),
            ("cite-plan".into(), node(&["context.routed"], None, parallel::PLAN_BODY, binding(parallel::PLAN_OUTPUT), &["cite-item", "cite-join"])),
            ("cite-item".into(), item), ("cite-join".into(), join),
            ("compare".into(), node(&["context.written"], None, "context-compare.v1", binding("finish.v1"), &[])),
        ].into(),
        max_activations: 320,
    }
}

struct Driver;

#[async_trait]
impl Executor for Driver {
    async fn input(&self, _: &Binding, _: &Inbox) -> ruvent_graph::Result<Input> {
        panic!("all-of is evaluated by Ruvent")
    }

    async fn body(&self, _: &Binding, _: &Activation, inputs: &[Message]) -> ruvent_graph::Result<Value> {
        Ok(inputs[0].value.clone())
    }

    async fn output(&self, binding: &Binding, _: &Activation, result: &Value) -> ruvent_graph::Result<ruvent_graph::Output> {
        use ruvent_graph::Output;
        Ok(match binding.implementation.as_str() {
            "first" => Output::Actions(vec![
                Action::Effect { name: "audit".into(), value: json!("effect") },
                Action::Deliver { delivery: Delivery {
                    to: "stop".into(), kind: "complete".into(), group: "request".into(), value: json!("done"),
                } },
            ]),
            "second" => Output::Actions(Vec::new()),
            "stop" => Output::Stop(result.clone()),
            unknown => panic!("unexpected binding {unknown}"),
        })
    }
}

async fn advance_one(runs: &Runs<'_>, transport: &Transport, event: &Event) -> Vec<Event> {
    let Claim::Ready { work, attempt } = runs.claim(event, 0).await.unwrap() else {
        panic!("expected ready work at {}", event.id)
    };
    let decision = work.evaluate(&Driver).await.unwrap();
    runs.commit(transport, event, attempt, decision).await.unwrap()
}

async fn finish_handoff(runs: &Runs<'_>, transport: &Transport, next: Vec<Event>) -> Vec<Event> {
    let [execute] = next.as_slice() else { return next };
    if execute.step != ExecutionStep::Execute {
        return next;
    }
    let result = handoff_result(runs, transport, execute).await;
    advance_one(runs, transport, &result).await
}

async fn handoff_result(runs: &Runs<'_>, transport: &Transport, execute: &Event) -> Event {
    assert_eq!(execute.step, ExecutionStep::Execute);
    let results = advance_one(runs, transport, execute).await;
    let [result]: [Event; 1] = results.try_into().expect("execution must persist one result event");
    assert_eq!(result.step, ExecutionStep::Result);
    assert_eq!(result.stage, execute.stage);
    result
}

async fn advance(runs: &Runs<'_>, transport: &Transport, event: &Event) -> Vec<Event> {
    finish_handoff(runs, transport, advance_one(runs, transport, event).await).await
}

#[tokio::test]
#[ignore = "requires a disposable PostgreSQL database provisioned for contracttest"]
async fn workflow_contract_with_postgres() {
    assert_eq!(std::env::var("DC_CONTRACT_TEST_ISOLATED").as_deref(), Ok("true"));
    assert_eq!(std::env::var("DC_PROJECT_ACTIVE_RUNS").as_deref(), Ok("1"));
    let database = Arc::new(Database::connect().unwrap());
    database.refresh_projects().await.unwrap();
    let db = database.pool(PROJECT).unwrap().get().await.unwrap();
    assert_eq!(db.query_one("SELECT count(*) FROM dc_runs", &[]).await.unwrap().get::<_, i64>(0), 0);
    let runs = Runs(&database);
    let transport = Transport::new(ruvent_contract::Channel::new()).unwrap();
    let gates = binding("gates")
        .with_gate_plan(GatePlan {
            handlers: [
                ("first".into(), binding("first")),
                ("second".into(), binding("second")),
            ]
            .into(),
            effects: [("audit".into(), binding("audit"))].into(),
        })
        .unwrap();
    let workflow = plan(
        [
            (
                "start".into(),
                node(&["left", "right"], Some(60_000), "body", gates, &["stop"]),
            ),
            (
                "stop".into(),
                node(&["complete"], None, "body", binding("stop"), &[]),
            ),
        ]
        .into(),
    );
    assert!(!runs.has_live_runs(PROJECT).await.unwrap());
    let wake = tokio::sync::Notify::new();
    let notifications = database.watch_entries(PROJECT, &wake);
    tokio::pin!(notifications);
    tokio::select! {
        _ = &mut notifications => panic!("listener stopped"),
        result = tokio::time::timeout(Duration::from_secs(3), wake.notified()) => result.expect("initial subscription"),
    }
    let (left_id, duplicate_id) = tokio::join!(
        runs.admit(&transport, workflow.clone(), "first-run".into(), "start", message("left-1", "left"), Some("invocation"), 300),
        runs.admit(&transport, workflow.clone(), "duplicate-run".into(), "start", message("left-1", "left"), Some("invocation"), 300),
    );
    let id = left_id.unwrap();
    assert_eq!(duplicate_id.unwrap(), id);
    tokio::select! {
        _ = &mut notifications => panic!("listener stopped"),
        result = tokio::time::timeout(Duration::from_secs(3), wake.notified()) => result.expect("committed outbox insert"),
    }
    assert!(runs.has_live_runs(PROJECT).await.unwrap());
    let artifacts = database.run_artifacts(PROJECT, &id).unwrap().unwrap();
    artifacts.insert_many(&[("test-vector".into(), json!([1, 2])), ("test-source".into(), json!({"title": "sample"}))]).await.unwrap();
    artifacts.insert("test-vector", &json!([3])).await.unwrap();
    let reopened = database.run_artifacts(PROJECT, &id).unwrap().unwrap();
    let stored = reopened.read_many(&["test-source".into(), "test-vector".into()]).await.unwrap();
    assert_eq!(stored["test-vector"], json!([1, 2]));
    assert_eq!(stored["test-source"], json!({"title": "sample"}));
    let capacity = runs.admit(&transport, workflow, "other-run".into(), "start", message("new", "left"), None, 300).await;
    assert!(matches!(capacity.unwrap_err().downcast_ref::<AppError>(), Some(AppError::Unavailable(_))));
    let mut pending = runs.pending(PROJECT).await.unwrap();
    assert_eq!(pending.len(), 1);
    let left = pending.remove(0);
    let wait_events = advance(&runs, &transport, &left.event).await;
    let timer = wait_events.iter().find(|event| event.kind == EventKind::Deadline).unwrap();
    let early = match runs.claim(timer, 0).await {
        Err(error) => error,
        Ok(_) => panic!("future timer was claimed"),
    };
    assert!(matches!(early.downcast_ref::<Error>(), Some(Error::NotDue(ms)) if *ms > 0));
    for event in wait_events.iter().filter(|event| event.kind != EventKind::Deadline) {
        assert!(advance(&runs, &transport, event).await.is_empty());
    }
    let (right, inserted) = runs.register_input(&transport, PROJECT, &id, "start", message("right-1", "right")).await.unwrap();
    assert!(inserted);
    let (replay, inserted) = runs.register_input(&transport, PROJECT, &id, "start", message("right-1", "right")).await.unwrap();
    assert_eq!(replay, right);
    assert!(!inserted);
    let mut altered = message("right-1", "right");
    altered.value = json!("different content");
    assert!(matches!(runs.register_input(&transport, PROJECT, &id, "start", altered).await
        .unwrap_err().downcast_ref::<AppError>(), Some(AppError::Conflict(_))));
    assert!(runs.mark_published("other", &[&left]).await.is_err());
    runs.published(&left).await.unwrap();
    let pending = runs.pending(PROJECT).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].event, right);
    runs.mark_published(PROJECT, &[&left, &pending[0]])
        .await
        .unwrap();
    assert!(runs.pending(PROJECT).await.unwrap().is_empty());

    let body = advance(&runs, &transport, &right).await.remove(0);
    let gates = advance(&runs, &transport, &body).await;
    let first_gate_execution = advance_one(&runs, &transport, &gates[0]).await.remove(0);
    let first_gate_result = handoff_result(&runs, &transport, &first_gate_execution).await;
    let emitted = advance_one(&runs, &transport, &first_gate_result).await;
    let effect = emitted.iter().find(|event| event.kind == EventKind::Effect).unwrap();
    let stop_input = emitted.iter().find(|event| event.kind == EventKind::Standard).unwrap();
    let stop_body = advance(&runs, &transport, stop_input).await.remove(0);
    let stop_output = advance(&runs, &transport, &stop_body).await.remove(0);
    assert!(advance(&runs, &transport, &stop_output).await.is_empty());
    assert_eq!(runs.result(PROJECT, &id).await.unwrap(), Some(json!("done")));

    db.execute("UPDATE dc_runs SET deadline_at=clock_timestamp()-interval '1 second', recovery_after=clock_timestamp()-interval '1 second' WHERE id=$1", &[&id]).await.unwrap();
    db.execute(
        "UPDATE dc_runs SET created_at=now()-interval '2 hours' WHERE id=$1",
        &[&id],
    )
    .await
    .unwrap();
    assert!(runs.has_live_runs(PROJECT).await.unwrap());
    assert_eq!(runs.cleanup_artifacts(PROJECT).await.unwrap(), 0);
    let Claim::Ready { work, attempt } = runs.claim(&gates[1], 0).await.unwrap() else {
        panic!("normal stop should allow a finalizer after the application deadline")
    };
    assert!(runs.renew(&gates[1], attempt).await.unwrap());
    assert_eq!(runs.recover_ready(PROJECT).await.unwrap(), vec![effect.clone()]);
    let Claim::Replay(children) = runs.claim(&first_gate_result, 0).await.unwrap() else {
        panic!("previously committed gate result should replay its uncompleted effect")
    };
    assert_eq!(children, vec![effect.clone()]);
    let effect_steps = advance_one(&runs, &transport, effect).await;
    let [execute_effect] = effect_steps.as_slice() else { panic!("expected an effect execution") };
    assert_eq!(execute_effect.step, ExecutionStep::Execute);
    assert!(matches!(runs.claim(execute_effect, MAX_ATTEMPTS as u16).await.unwrap(), Claim::Closed));
    let finished = work.evaluate(&Driver).await.unwrap();
    let next = runs.commit(&transport, &gates[1], attempt, finished).await.unwrap();
    assert!(finish_handoff(&runs, &transport, next).await.is_empty());
    let snapshot = db.query_one("SELECT snapshot FROM dc_runs WHERE id=$1", &[&id]).await.unwrap().get::<_, Value>(0);
    assert_eq!(snapshot["_dc_format"], ruvent_graph::SNAPSHOT_VERSION);
    let stored = decode_snapshot(snapshot).unwrap();
    for event in [effect, execute_effect] {
        assert_eq!(stored.recorded_failure(&event.id), Some("Graph work retry limit exceeded"));
    }
    assert_eq!(stored.result(), Some(&json!("done")));
    assert!(!stored.drains_finalizers());
    assert!(!runs.has_live_runs(PROJECT).await.unwrap());
    assert_eq!(runs.cleanup_artifacts(PROJECT).await.unwrap(), 2);

    let inline = InlineGraph::new(database.clone(), Arc::new(ContextExecutor::new(database.clone())), 1).unwrap();
    let inline_plan = plan([("start".into(), node(
        &["context.request", "ready"], Some(4_000), "context-cite-route.v1", binding("finish.v1"), &[],
    ))].into());
    let inline_id = inline.submit(inline_plan, "start", message("query", "context.request")).await.unwrap();
    let ready = inline.register_input(PROJECT, &inline_id, "start", message("grant", "ready")).await.unwrap();
    assert_eq!(inline.register_input(PROJECT, &inline_id, "start", message("grant", "ready")).await.unwrap(), ready);
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(result) = runs.result(PROJECT, &inline_id).await.unwrap() {
                break result;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    assert_eq!(result, json!("context.request"));

    let graph = InlineGraph::new(
        database.clone(),
        Arc::new(ContextExecutor::new(database.clone()).with_workspace(database.clone())),
        2,
    ).unwrap();
    database.put(PROJECT, Document {
        id: "meridian-handbook".into(), revision: "2".into(), origin: None,
        title: "Meridian uploads".into(), text: "Meridian v2 upload limit is 64 MiB.".into(),
    }).await.unwrap();
    let settings = crate::domain::workspace::Settings {
        revision: 1,
        config: serde_json::from_value(json!({
            "researchers":[{"id":1,"name":"Handbook","type":"documents","enabled":true,"keywords":["upload"],"groupId":1}],
            "groups":[{"id":1,"name":"Documentation","routerId":1}],
            "routers":[{"id":1,"name":"Research terms","stage":{"steps":[{"type":"keyword","topK":1}]}}]
        })).unwrap(),
    };
    let job = crate::domain::workspace::Job {
        request: crate::domain::workspace::RunRequest::api(Query {
            query: "Meridian v2 upload limit".into(), effort: crate::domain::Effort::Light, size: None,
        }),
        settings,
        path: None,
        original_query: None,
    };
    let result = graph.run(
        crate::domain::graph::workspace_plan(PROJECT), "route",
        Message { id: "v5".into(), kind: "context.request".into(), group: "request".into(), value: json!(job) },
    ).await.unwrap();
    assert_eq!(result["coverage"], "ok");
    assert!(result["context"].as_str().unwrap().contains("64 MiB"));
    let runs = std::env::var("DC_CONTRACT_SAMPLE_COUNT").ok().and_then(|value| value.parse::<usize>().ok()).unwrap_or(1).clamp(1, 40);
    let mut old_times = Vec::new();
    let mut new_times = Vec::new();
    for _ in 0..runs {
        let request = || Message { id: "compare-context".into(), kind: "context.request".into(), group: "request".into(), value: json!(&job) };
        let old = std::time::Instant::now();
        let old_result = graph.run(previous_context_graph(), "route", request()).await.unwrap();
        old_times.push(old.elapsed());
        let new = std::time::Instant::now();
        let new_result = graph.run(crate::domain::graph::workspace_plan(PROJECT), "route", request()).await.unwrap();
        new_times.push(new.elapsed());
        for key in ["context", "citations", "coverage", "missing"] {
            assert_eq!(old_result[key], new_result[key], "contract changed for {key}");
        }
    }
    old_times.sort();
    new_times.sort();
    let p95 = (runs * 95).div_ceil(100) - 1;
    eprintln!("isolated PostgreSQL with inline graph, samples={runs}, p95 v4={:.1}ms v5={:.1}ms",
        old_times[p95].as_secs_f64() * 1000.0, new_times[p95].as_secs_f64() * 1000.0);

    use crate::domain::project_graph::{Action as PolicyAction, Destination, GraphDefinition, PolicyGraph, PolicyNode, PublishedGraph};
    let published = PublishedGraph::compile(GraphDefinition {
        research_item: Some(PolicyGraph {
            entry: "hold".into(), max_steps: 1,
            nodes: [("hold".into(), PolicyNode { body: PolicyAction::WithholdResearchItem,
                on_pass: Destination::Resume, on_fail: Destination::Reject })].into(),
        }), ..Default::default()
    }, previous_context_graph()).unwrap();
    database.publish_graph(PROJECT, &published, 0).await.unwrap();
    let mut connection = database.pool(PROJECT).unwrap().get().await.unwrap();
    super::super::project_graph::upgrade_active_policy(&mut connection, PROJECT).await.unwrap();
    super::super::project_graph::upgrade_active_policy(&mut connection, PROJECT).await.unwrap();
    let active = database.active_graph(PROJECT).await.unwrap().unwrap();
    assert!(active.plan.revision.starts_with(crate::domain::graph::WORKSPACE_REVISION));
    assert_ne!(published.revision, active.revision);
    assert!(database.graph_revision(PROJECT, &published.revision).await.is_ok());
}
