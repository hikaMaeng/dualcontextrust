//! In-process delivery for a dedicated benchmark instance.

use super::{admission_error, handle, run_timeout, Transport, WorkerSlotConfig, POLL, RETRY};
use crate::domain::{AppError, ContextExecutor, GraphRunner, Progress};
use crate::infra::database::{Database, Failure, Runs};
use async_trait::async_trait;
use futures_util::{stream::FuturesUnordered, StreamExt};
use ruvent_contract::Channel;
use ruvent_graph::{Event, Message, Plan, Run, Stage};
use serde_json::Value;
use std::{collections::BTreeSet, env, sync::Arc, time::Duration};
use tokio::{sync::Semaphore, time::Instant};

pub struct InlineGraph {
    state: Arc<InlineState>,
}

struct InlineState {
    database: Arc<Database>,
    executor: Arc<ContextExecutor>,
    validator: Transport,
    input: Semaphore,
    body: Semaphore,
    output: Semaphore,
}

impl InlineGraph {
    pub fn new(
        database: Arc<Database>,
        executor: Arc<ContextExecutor>,
        workers: usize,
    ) -> Result<Self, Failure> {
        if !(1..=32).contains(&workers) {
            return Err("Inline evaluation worker count must be between 1 and 32".into());
        }
        let channel = env::var("DC_RUVENT_CHANNEL")
            .unwrap_or_else(|_| "01932c10-0000-7000-8000-000000000001".into());
        let slots = WorkerSlotConfig::default();
        Ok(Self {
            state: Arc::new(InlineState {
                database,
                executor,
                validator: Transport::new(channel.parse::<Channel>()?)?,
                input: Semaphore::new(workers * slots.input as usize),
                body: Semaphore::new(workers * slots.body as usize),
                output: Semaphore::new(workers * slots.output as usize),
            }),
        })
    }

    async fn admit(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        invocation: Option<&str>,
    ) -> Result<String, AppError> {
        let id = uuid::Uuid::now_v7().to_string();
        let timeout = run_timeout(&plan);
        let runs = Runs(&self.state.database);
        runs.check_project(&plan.project)?;
        // The database registers this same deterministic event with the pinned plan.
        let event = Run::new(plan.clone(), id.clone())
            .and_then(|mut run| run.register_input(entry, message.clone()))
            .map_err(|error| AppError::Internal(error.to_string()))?;
        let admitted = runs
            .admit(
                &self.state.validator,
                plan,
                id.clone(),
                entry,
                message,
                invocation,
                timeout,
            )
            .await
            .map_err(admission_error)?;
        if admitted == id {
            let state = self.state.clone();
            let deadline = Instant::now() + Duration::from_secs(timeout as u64);
            tokio::spawn(async move { state.drive(event, Some(deadline)).await });
        }
        Ok(admitted)
    }

    async fn wait(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
        invocation: Option<&str>,
    ) -> Result<Value, AppError> {
        let wait = run_timeout(&plan) as u64 + 10;
        let project = plan.project.clone();
        let id = self.admit(plan, entry, message, invocation).await?;
        if let Some(progress) = progress {
            progress("Request admitted");
        }
        let runs = Runs(&self.state.database);
        let poll = if wait > 60 {
            Duration::from_millis(250)
        } else {
            POLL
        };
        tokio::time::timeout(Duration::from_secs(wait), async {
            loop {
                if let Some(result) = runs.result(&project, &id).await? {
                    return Ok(result);
                }
                tokio::time::sleep(poll).await;
            }
        })
        .await
        .map_err(|_| AppError::Unavailable(format!("Request {id} timed out")))?
    }
}

impl InlineState {
    async fn drive(&self, first: Event, deadline: Option<Instant>) {
        let project = first.project.clone();
        let run_id = first.run.clone();
        let mut scheduled = BTreeSet::from([first.id.clone()]);
        let mut work = FuturesUnordered::new();
        work.push(self.dispatch(first, deadline));
        let drive = async {
            while let Some(next) = work.next().await {
                for child in next {
                    if scheduled.insert(child.id.clone()) {
                        work.push(self.dispatch(child, deadline));
                    }
                }
            }
        };
        let Some(deadline) = deadline else {
            drive.await;
            return;
        };
        tokio::pin!(drive);
        let exhausted = tokio::select! {
            _ = &mut drive => true,
            _ = tokio::time::sleep_until(deadline + POLL) => false,
        };
        let runs = Runs(&self.database);
        if exhausted && !matches!(runs.result(&project, &run_id).await, Ok(None)) {
            return;
        }
        // Use the database clock for the partial result, just like the Ruvent recovery loop.
        tokio::time::sleep_until(deadline + POLL).await;
        if let Err(error) = runs.expire_due(&project).await {
            eprintln!("inline deadline {run_id}: {error}");
        }
        // A normal graph stop can leave finalizers running past the application's deadline.
        if !exhausted {
            drive.await;
        }
    }

    async fn dispatch(&self, event: Event, deadline: Option<Instant>) -> Vec<Event> {
        let slots = match event.stage {
            Stage::Input => &self.input,
            Stage::Body => &self.body,
            Stage::Output => &self.output,
        };
        let remaining = event.remaining_delay();
        if !remaining.is_zero() {
            let delay = deadline.map_or(remaining, |cutoff| remaining.min(cutoff.saturating_duration_since(Instant::now())));
            tokio::time::sleep(delay).await;
        }
        let mut failures = 0_u16;
        loop {
            let permit = slots
                .acquire()
                .await
                .expect("inline evaluation slots remain open");
            let next = handle(
                self.database.clone(),
                &self.validator,
                &*self.executor,
                &event,
                failures,
            )
            .await;
            drop(permit);
            match next {
                Ok(next) => return next,
                Err(retry) => {
                    failures = failures.saturating_add(u16::from(retry.failed));
                    tokio::time::sleep(retry.delay.unwrap_or(RETRY)).await;
                }
            }
        }
    }
}

#[async_trait]
impl GraphRunner for InlineGraph {
    async fn run(&self, plan: Plan, entry: &str, message: Message) -> Result<Value, AppError> {
        self.wait(plan, entry, message, None, None).await
    }

    async fn run_with_progress(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
    ) -> Result<Value, AppError> {
        self.wait(plan, entry, message, progress, None).await
    }

    async fn run_invocation(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
        invocation: Option<&str>,
    ) -> Result<Value, AppError> {
        self.wait(plan, entry, message, progress, invocation).await
    }

    async fn submit(&self, plan: Plan, entry: &str, message: Message) -> Result<String, AppError> {
        self.admit(plan, entry, message, None).await
    }

    async fn register_input(&self, project: &str, run: &str, entry: &str, message: Message) -> Result<String, AppError> {
        let (event, inserted) = Runs(&self.state.database)
            .register_input(&self.state.validator, project, run, entry, message)
            .await.map_err(admission_error)?;
        let id = event.id.clone();
        if inserted {
            let state = self.state.clone();
            tokio::spawn(async move { state.drive(event, None).await });
        }
        Ok(id)
    }

    async fn cancel_invocation(&self, project: &str, key: &str) -> Result<(), AppError> {
        Runs(&self.state.database)
            .cancel_invocation(project, key)
            .await
    }
}
