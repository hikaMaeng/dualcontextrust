mod inline;
pub use inline::InlineGraph;

use crate::domain::{AppError, GraphRunner, ModelBudget, Progress, MODEL_BUDGET};
use crate::infra::database::{Claim, Database, Failure, Runs, SnapshotFault};
use async_trait::async_trait;
use ruvent_client::{
    link::Tcp,
    producer::{Producer, ProducerConfig},
    servers::Servers,
    worker::{Retry, Worker},
};
use ruvent_contract::Channel;
use ruvent_graph::{
    transport::{Transport, WorkerSlotConfig},
    Error, Event, Executor, Message, Plan,
};
use serde_json::Value;
use std::{collections::BTreeMap, env, sync::Arc, time::Duration};

const RETRY: Duration = Duration::from_millis(200);
const POLL: Duration = Duration::from_millis(50);
const IN_FLIGHT: usize = 8;
const LEASE_HEARTBEAT: Duration = Duration::from_secs(5);

pub struct Events {
    database: Arc<Database>,
    transport: Transport,
    producer: Producer,
}

impl Events {
    fn endpoint() -> Result<(Transport, Arc<Tcp>, Servers), Failure> {
        let address = env::var("DC_RUVENT_ADDR").unwrap_or_else(|_| "ledger:7400".into());
        let channel = env::var("DC_RUVENT_CHANNEL")
            .unwrap_or_else(|_| "01932c10-0000-7000-8000-000000000001".into());
        let token = env::var("DC_RUVENT_TOKEN")?;
        if token.len() < 32 {
            return Err("DC_RUVENT_TOKEN must be at least 32 bytes".into());
        }
        let transport = Transport::new(channel.parse::<Channel>()?)?;
        let connector = Arc::new(Tcp::new(token));
        let servers = Servers::new([address]);
        Ok((transport, connector, servers))
    }

    pub fn connect(database: Arc<Database>) -> Result<Self, Failure> {
        let (transport, connector, servers) = Self::endpoint()?;
        let producer = Producer::start(connector, &servers, ProducerConfig::default());
        Ok(Self {
            database,
            transport,
            producer,
        })
    }

    pub fn worker<E: Executor + Send + Sync + 'static>(
        store: Arc<Database>,
        executor: Arc<E>,
    ) -> Result<Worker, Failure> {
        let (transport, connector, servers) = Self::endpoint()?;
        let mut builder = Worker::builder(connector, &servers);
        let validator = transport.clone();
        let slots = WorkerSlotConfig {
            run_limit: Duration::from_secs(7200),
            ..Default::default()
        };
        for service in transport.services_with_failures(slots, move |event, failures| {
            let store = store.clone();
            let executor = executor.clone();
            let validator = validator.clone();
            async move { handle(store, &validator, &*executor, &event, failures).await }
        }) {
            builder = builder.service(service);
        }
        Ok(builder.start())
    }

    pub async fn publish_entries(self: Arc<Self>, scope: Option<String>) {
        let mut publishers = tokio::task::JoinSet::new();
        let mut running: BTreeMap<String, tokio::task::AbortHandle> = BTreeMap::new();
        let runs = Runs(&self.database);
        loop {
            let mut projects = runs.projects();
            projects.retain(|id| scope.as_ref().is_none_or(|selected| selected == id));
            running.retain(|project, task| {
                if !projects.contains(project) {
                    task.abort();
                    return false;
                }
                !task.is_finished()
            });
            for project in projects {
                let events = self.clone();
                let key = project.clone();
                running.entry(project).or_insert_with(|| {
                    publishers.spawn(async move { events.publish_project(&key).await })
                });
            }
            while let Some(outcome) = publishers.try_join_next() {
                if let Err(error) = outcome {
                    if !error.is_cancelled() {
                        eprintln!("entry publisher stopped: {error}");
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }

    async fn publish_project(&self, project: &str) {
        let signal = tokio::sync::Notify::new();
        let publish = tokio::sync::Notify::new();
        let deadline = tokio::sync::Notify::new();
        tokio::select! {
            _ = self.database.watch_entries(project, &signal) => {}
            _ = async {
                loop {
                    signal.notified().await;
                    publish.notify_one();
                    deadline.notify_one();
                }
            } => {}
            _ = self.deadlines(project, &deadline) => {}
            _ = self.publish_loop(project, &publish) => {}
        }
    }

    // A slow producer must not hold the clock. Re-read the earliest durable
    // deadline after reconnect, new work or a bounded batch of expirations.
    async fn deadlines(&self, project: &str, wake: &tokio::sync::Notify) {
        let runs = Runs(&self.database);
        loop {
            let delay = match runs.next_deadline(project).await {
                Ok(Some(ms)) if ms <= 0 => {
                    if let Err(err) = runs.expire_due(project).await {
                        eprintln!("deadline for {project}: {err}");
                    }
                    Duration::from_millis(100)
                }
                Ok(ms) => Duration::from_millis(ms.unwrap_or(30000).clamp(1, 30000) as u64),
                Err(err) => {
                    eprintln!("deadline lookup for {project}: {err}");
                    Duration::from_secs(1)
                }
            };
            let _ = tokio::time::timeout(delay, wake.notified()).await;
            // Coalesce bursts of outbox writes.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn publish_loop(&self, project: &str, wake: &tokio::sync::Notify) {
        use tokio::time::Instant;
        let runs = Runs(&self.database);
        let mut next_cleanup = Instant::now();
        let mut next_recovery = Instant::now();
        let mut interval = Duration::from_secs(1);
        loop {
            if Instant::now() >= next_cleanup {
                let delay = match runs.cleanup_artifacts(project).await {
                    Ok(256) => 1,
                    Ok(_) => 60,
                    Err(error) => {
                        eprintln!("artifact cleanup for {project}: {error}");
                        60
                    }
                };
                next_cleanup = Instant::now() + Duration::from_secs(delay);
            }
            if Instant::now() >= next_recovery {
                interval = match self.recover(project).await {
                    Ok(false) => (interval * 2).min(Duration::from_secs(15)),
                    Ok(true) => Duration::from_secs(1),
                    Err(error) => {
                        eprintln!("run recovery for {project}: {error}");
                        Duration::from_secs(1)
                    }
                };
                next_recovery = Instant::now() + interval;
            }
            match self.publish_pending(project).await {
                Ok(true) => {
                    // A new run may have a short deadline. Drain queued batches immediately.
                    interval = Duration::from_secs(1);
                    next_recovery = next_recovery.min(Instant::now() + interval);
                    continue;
                }
                Ok(false) => {}
                Err(error) => {
                    eprintln!("entry outbox for {project}: {error}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
            }
            tokio::select! {
                _ = wake.notified() => {}
                _ = tokio::time::sleep_until(next_recovery.min(next_cleanup)) => {}
            }
        }
    }

    async fn publish_pending(&self, project: &str) -> Result<bool, Failure> {
        let runs = Runs(&self.database);
        let entries = runs.pending(project).await?;
        if entries.is_empty() {
            return Ok(false);
        }
        // Preserve order within a run. Pipeline independent runs on the same producer.
        use futures_util::{stream, StreamExt};
        let mut groups = BTreeMap::new();
        let mut confirmed = Vec::with_capacity(entries.len());
        for entry in entries {
            groups
                .entry(entry.run.clone())
                .or_insert_with(Vec::new)
                .push(entry);
        }
        let mut sends = stream::iter(groups.into_values())
            .map(|group| async move {
                let mut sent = Vec::new();
                for entry in group {
                    let outcome = tokio::time::timeout(
                        Duration::from_secs(3),
                        self.transport.send_committed(&self.producer, &entry.event),
                    )
                    .await;
                    match outcome {
                        Ok(Ok(_)) => sent.push(entry),
                        Ok(Err(err)) => return (sent, Some(Failure::from(err))),
                        Err(err) => return (sent, Some(Failure::from(err))),
                    }
                }
                (sent, None)
            })
            .buffer_unordered(IN_FLIGHT);
        let mut failure = None;
        while let Some((sent, error)) = sends.next().await {
            confirmed.extend(sent);
            failure = failure.or(error);
        }
        let refs: Vec<_> = confirmed.iter().collect();
        runs.mark_published(project, &refs).await?;
        if let Some(err) = failure {
            return Err(err);
        }
        Ok(true)
    }

    async fn recover(&self, project: &str) -> Result<bool, Failure> {
        use futures_util::{stream, StreamExt};
        let runs = Runs(&self.database);
        if !runs.has_live_runs(project).await? {
            return Ok(false);
        }
        stream::iter(runs.recover_ready(project).await?)
            .for_each_concurrent(IN_FLIGHT, |event| async move {
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    self.transport.send_committed(&self.producer, &event),
                )
                .await;
            })
            .await;
        Ok(true)
    }

    async fn wait_for_run(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
        invocation: Option<&str>,
    ) -> Result<Value, AppError> {
        let wait = run_timeout(&plan) as u64 + 10;
        let project = plan.project.clone();
        let id = self
            .submit_invocation(plan, entry, message, invocation)
            .await?;
        let runs = Runs(&self.database);
        // Subscribe before the first read so a racing commit cannot be missed.
        let mut completed = self.database.watch_result(&project, &id);
        let mut stage = String::new();
        let mut last = std::time::Instant::now();
        let mut report_at = last;
        if let Some(progress) = &progress {
            progress("Request admitted");
        }
        let result = tokio::time::timeout(Duration::from_secs(wait), async {
            loop {
                if let Some(answer) = runs.result(&project, &id).await? {
                    return Ok(answer);
                }
                if let Some(progress) = &progress {
                    let now = std::time::Instant::now();
                    if now >= report_at {
                        let current = self.run_stage(&project, &id).await.unwrap_or_default();
                        if stage != current || now.duration_since(last) >= Duration::from_secs(10) {
                            let label = match current.as_str() {
                                "compare" => "Comparing answers",
                                "write" => "Writing context",
                                "research" | "cite-item" | "cite-plan" | "researcher-search" => "Researching sources",
                                "cite-join" => "Verifying citations",
                                "route" => "Routing query",
                                "" => "Waiting for worker",
                                stage => stage,
                            };
                            progress(label);
                            stage = current;
                            last = now;
                        }
                        report_at = now + Duration::from_millis(700);
                    }
                }
                // LISTEN can disconnect. Recheck durable state and keep reporting progress.
                let fallback = if progress.is_some() { 700 } else { 1000 };
                let _ = tokio::time::timeout(Duration::from_millis(fallback), completed.changed())
                    .await;
            }
        })
        .await
        .map_err(|_| AppError::Unavailable(format!("Request {id} timed out")))?;
        result
    }

    async fn run_stage(&self, project: &str, id: &str) -> Result<String, Failure> {
        let db = self.database.pool(project)?.get().await?;
        let row = db.query_one("SELECT CASE
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"answer-draft\" && @.stage == \"body\")') THEN 'compare'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"context-writer\" && @.stage == \"body\")') THEN 'write'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"compare\")') THEN 'compare'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"write\")') THEN 'write'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"cite-join\" && @.stage == \"body\")') THEN 'cite-join'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"cite-item\")') THEN 'cite-item'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"researcher-search\")') THEN 'researcher-search'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"cite-plan\")') THEN 'cite-plan'
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"research\")') THEN
                coalesce(nullif(concat_ws(': ',a.activity#>>'{progress,stage}',a.activity#>>'{progress,detail}'),''),'research')
            WHEN jsonb_path_exists(r.snapshot, '$.events.*.event ? (@.node == \"route\")') THEN 'route'
            ELSE '' END FROM dc_runs r LEFT JOIN dc_admin_runs a ON a.run_id=r.id WHERE r.id=$1", &[&id]).await?;
        Ok(row.get(0))
    }

    async fn submit_invocation(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        invocation: Option<&str>,
    ) -> Result<String, AppError> {
        let id = uuid::Uuid::now_v7().to_string();
        let runs = Runs(&self.database);
        let timeout = run_timeout(&plan);
        runs.check_project(&plan.project)?;
        runs.admit(
            &self.transport,
            plan,
            id.clone(),
            entry,
            message,
            invocation,
            timeout,
        )
        .await
        .map_err(|error| match error.downcast::<AppError>() {
            Ok(error) => *error,
            Err(error) => {
                eprintln!("cannot admit run {id}: {error}");
                AppError::Unavailable("Could not persist the request".into())
            }
        })
    }
}

fn admission_error(error: Failure) -> AppError {
    match error.downcast::<AppError>() {
        Ok(error) => *error,
        Err(error) => {
            eprintln!("graph input admission: {error}");
            AppError::Unavailable("Could not persist the request".into())
        }
    }
}

fn run_timeout(plan: &Plan) -> i32 {
    match plan.revision.split('/').next() {
        Some("context-v3" | crate::domain::graph::PREVIOUS_WORKSPACE_REVISION | crate::domain::graph::WORKSPACE_REVISION) => env::var("DC_RUN_TIMEOUT_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(600)
            .clamp(1, 7200),
        Some("context-v1" | "context-v2") => 7200,
        _ => 45,
    }
}

#[async_trait]
impl GraphRunner for Events {
    async fn run(&self, plan: Plan, entry: &str, message: Message) -> Result<Value, AppError> {
        self.wait_for_run(plan, entry, message, None, None).await
    }

    async fn run_with_progress(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
    ) -> Result<Value, AppError> {
        self.wait_for_run(plan, entry, message, progress, None)
            .await
    }

    async fn submit(&self, plan: Plan, entry: &str, message: Message) -> Result<String, AppError> {
        self.submit_invocation(plan, entry, message, None).await
    }

    async fn register_input(&self, project: &str, run: &str, entry: &str, message: Message) -> Result<String, AppError> {
        Runs(&self.database).register_input(&self.transport, project, run, entry, message)
            .await.map(|(event, _)| event.id).map_err(admission_error)
    }

    async fn run_invocation(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
        invocation: Option<&str>,
    ) -> Result<Value, AppError> {
        self.wait_for_run(plan, entry, message, progress, invocation)
            .await
    }

    async fn cancel_invocation(&self, project: &str, key: &str) -> Result<(), AppError> {
        Runs(&self.database).cancel_invocation(project, key).await
    }
}

async fn handle<E: Executor>(
    database: Arc<Database>,
    transport: &Transport,
    executor: &E,
    event: &Event,
    failures: u16,
) -> Result<Vec<Event>, Retry> {
    let runs = Runs(&database);
    if runs.check_project(&event.project).is_err() {
        database
            .refresh_projects()
            .await
            .map_err(|_| Retry::later(RETRY))?;
        if runs.check_project(&event.project).is_err() {
            return Ok(Vec::new());
        }
    }
    match process(&runs, database.clone(), transport, executor, event, failures).await {
        Ok(next) => Ok(next),
        Err(error) => {
            if let Some(snapshot) = error.downcast_ref::<SnapshotFault>() {
                match snapshot {
                    SnapshotFault::Corrupt(raw) => {
                        let changed = runs
                            .fail_corrupt(event, raw)
                            .await
                            .map_err(|_| Retry::later(RETRY))?;
                        if !changed {
                            return Err(Retry::later(RETRY));
                        }
                        return Ok(Vec::new());
                    }
                    SnapshotFault::Unsupported => {
                        return Err(
                            Retry::later(Duration::from_secs(30)).because(snapshot.to_string())
                        )
                    }
                }
            }
            if let Some(graph) = error.downcast_ref::<Error>() {
                if matches!(
                    graph,
                    Error::UnknownEvent | Error::Conflict | Error::Stopped
                ) {
                    return Ok(Vec::new());
                }
                if let Error::NotDue(ms) = graph {
                    return Err(Retry::later(Duration::from_millis(*ms)));
                }
                if matches!(graph, Error::Stale) {
                    return Err(Retry::later(RETRY));
                }
                if graph.is_retryable() {
                    return Err(Retry::failed(RETRY).because(graph.to_string()));
                }
                eprintln!("graph delivery {}: {error}", event.id);
                return Ok(Vec::new());
            }
            Err(Retry::later(RETRY).because(error.to_string()))
        }
    }
}

async fn process<E: Executor>(
    runs: &Runs<'_>,
    database: Arc<Database>,
    transport: &Transport,
    executor: &E,
    event: &Event,
    failures: u16,
) -> Result<Vec<Event>, Failure> {
    let (work, attempt) = match runs.claim(event, failures).await? {
        Claim::Closed => return Ok(Vec::new()),
        Claim::Busy => return Err(Error::Stale.into()),
        Claim::Replay(next) => return Ok(next),
        Claim::Ready { work, attempt } => (work, attempt),
    };
    let budget = Arc::new(WorkerBudget {
        database,
        event: event.clone(),
        attempt,
    });
    let result = tokio::select! {
        decision = MODEL_BUDGET.scope(budget, work.evaluate(executor)) => match decision {
            Ok(decision) => runs.commit(transport, event, attempt, decision).await,
            Err(error) => Err(error.into()),
        },
        result = async {
            loop {
                tokio::time::sleep(LEASE_HEARTBEAT).await;
                if !runs.renew(event, attempt).await? { return Ok::<(),Failure>(()); }
            }
        } => {
            result.and(Err(Error::Stale.into()))
        }
    };
    if let Err(error) = &result {
        if let Some(graph) = error.downcast_ref::<Error>() {
            if !graph.is_retryable() && !matches!(graph, Error::Stopped | Error::Conflict | Error::UnknownEvent) {
                eprintln!("graph work {}: {error}", event.id);
                let reason = if event.kind.is_finalizer() { graph.to_string() } else { "Graph work failed".into() };
                runs.fail(event, attempt, &reason).await?;
                return Ok(Vec::new());
            }
        }
        runs.release(event, attempt).await?;
    }
    result
}

struct WorkerBudget {
    database: Arc<Database>,
    event: Event,
    attempt: i64,
}

#[async_trait]
impl ModelBudget for WorkerBudget {
    async fn reserve(
        &self,
        endpoint: &str,
        model: &str,
        tokens: i64,
    ) -> Result<Box<dyn Send>, AppError> {
        Ok(Box::new(
            self.database
                .reserve_model(&self.event, self.attempt, endpoint, model, tokens)
                .await?,
        ))
    }
}
