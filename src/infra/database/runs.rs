use super::{Database, Failure};
use crate::domain::AppError;
use ruvent_graph::transport::Transport;
use ruvent_graph::{
    Activation, Binding, Decision, Error, Event, ExecutionStep, Executor, Inbox, Input, Message,
    Output, Plan, Preparation, Run, Work,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, VecDeque};
use tokio_postgres::types::Type;

const LEASE_SECONDS: i32 = 20;
const MAX_ATTEMPTS: i64 = 64;

struct StoredDecision;

#[async_trait::async_trait]
impl Executor for StoredDecision {
    async fn input(&self, _: &Binding, _: &Inbox) -> ruvent_graph::Result<Input> {
        Err(Error::Invalid("Stored graph receipt has an input handler".into()))
    }
    async fn body(&self, _: &Binding, _: &Activation, _: &[Message]) -> ruvent_graph::Result<Value> {
        Err(Error::Invalid("Stored graph receipt has a body handler".into()))
    }
    async fn output(&self, _: &Binding, _: &Activation, _: &Value) -> ruvent_graph::Result<Output> {
        Err(Error::Invalid("Stored graph receipt has an output handler".into()))
    }
}

async fn commit_stored_results(
    run: &mut Run, events: Vec<Event>, now: u64,
) -> ruvent_graph::Result<Vec<Event>> {
    let mut ready = Vec::new();
    let mut pending = VecDeque::from(events);
    while let Some(event) = pending.pop_front() {
        let mechanical = event.step == ExecutionStep::Result
            || (event.step == ExecutionStep::Transition && event.stage != ruvent_graph::Stage::Input);
        if mechanical && !event.kind.is_finalizer() && event.not_before_ms.is_none() {
            let next = match run.prepare_at(&event, now)? {
                Preparation::Work(work) => run.commit_at(work.evaluate(&StoredDecision).await?, now)?,
                Preparation::Replay(next) => next,
            };
            pending.extend(next);
        } else {
            ready.push(event);
        }
    }
    Ok(ready)
}

#[derive(Debug)]
pub enum SnapshotFault {
    Unsupported,
    Corrupt(Value),
}

impl std::fmt::Display for SnapshotFault {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => output.write_str("Unsupported run snapshot version"),
            Self::Corrupt(_) => output.write_str("Corrupt run snapshot"),
        }
    }
}
impl std::error::Error for SnapshotFault {}

fn encode_snapshot(run: &Run) -> Result<Value, Failure> {
    let mut snapshot = serde_json::to_value(run)?;
    snapshot["_dc_format"] = json!(run.snapshot_version());
    Ok(snapshot)
}

fn decode_snapshot(raw: Value) -> Result<Run, SnapshotFault> {
    let oldest = i64::from(ruvent_graph::OLDEST_SNAPSHOT_VERSION);
    let version = match raw.get("_dc_format") {
        Some(value) => value.as_i64().unwrap_or_default(),
        None => oldest,
    };
    if !(oldest..=i64::from(ruvent_graph::SNAPSHOT_VERSION)).contains(&version) {
        return Err(SnapshotFault::Unsupported);
    }
    serde::Deserialize::deserialize(&raw).map_err(|_| SnapshotFault::Corrupt(raw))
}

pub struct Runs<'a>(pub &'a Database);

pub struct Entry {
    pub project: String,
    pub run: String,
    pub event: Event,
}

pub(crate) enum Claim {
    Closed,
    Busy,
    Replay(Vec<Event>),
    Ready { work: Box<Work>, attempt: i64 },
}

// The same row lock serializes delivery, completion, expiry and finalizer failure.
async fn lock_run(
    tx: &deadpool_postgres::Transaction<'_>,
    id: &str,
) -> Result<Option<(Run, Option<i64>)>, Failure> {
    let Some(row) = tx
        .query_typed_opt(
            "SELECT snapshot, floor(extract(epoch FROM deadline_at)*1000)::bigint
         FROM dc_runs WHERE id=$1 AND failure IS NULL FOR UPDATE",
            &[(&id, Type::TEXT)],
        )
        .await?
    else {
        return Ok(None);
    };
    Ok(Some((decode_snapshot(row.get(0))?, row.get(1))))
}

async fn utc_ms(tx: &deadpool_postgres::Transaction<'_>) -> Result<u64, Failure> {
    let row = tx
        .query_typed_one(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
            &[],
        )
        .await?;
    Ok(u64::try_from(row.get::<_, i64>(0))?)
}

fn before_deadline(deadline: Option<i64>, now: u64) -> bool {
    deadline.is_none_or(|deadline| u64::try_from(deadline).is_ok_and(|deadline| deadline > now))
}

// Emit a hint at transaction commit, including requests without an admin record.
async fn finish_and_notify(
    tx: &deadpool_postgres::Transaction<'_>,
    id: &str,
) -> Result<(), Failure> {
    tx.query_typed_one(
        "WITH updated AS (
             UPDATE dc_admin_runs SET finished_at=coalesce(finished_at,now()) WHERE run_id=$1
         ) SELECT pg_notify('dc_wakeup','run:' || $1)",
        &[(&id, Type::TEXT)],
    )
    .await?;
    Ok(())
}

async fn record_failure(
    tx: &deadpool_postgres::Transaction<'_>,
    run: &mut Run,
    event: &Event,
    message: &str,
) -> Result<(), Failure> {
    if event.kind.is_finalizer() {
        if run.fail_finalizer(event, message.into())? {
            tx.execute("UPDATE dc_runs SET snapshot=$2 WHERE id=$1",
                &[&event.run, &encode_snapshot(run)?]).await?;
        }
    } else if run.result().is_none() && matches!(run.prepare(event), Ok(Preparation::Work(_))) {
        tx.execute("UPDATE dc_runs SET failure=$2 WHERE id=$1", &[&event.run, &message]).await?;
        finish_and_notify(tx, &event.run).await?;
    }
    Ok(())
}

async fn enqueue(tx: &deadpool_postgres::Transaction<'_>, event: &Event) -> Result<bool, Failure> {
    let payload = serde_json::to_value(event)?;
    let inserted = tx.execute(
        "INSERT INTO dc_entry_outbox (run_id,event_id,event) VALUES ($1,$2,$3)
         ON CONFLICT(run_id,event_id) DO NOTHING",
        &[&event.run, &event.id, &payload],
    ).await?;
    Ok(inserted != 0)
}

fn ingress_error(error: Error) -> Failure {
    match error {
        Error::Capacity => AppError::Unavailable(error.to_string()).into(),
        Error::Conflict | Error::Stopped | Error::InputExpired => AppError::Conflict(error.to_string()).into(),
        Error::Invalid(_) => AppError::BadRequest(error.to_string()).into(),
        _ => error.into(),
    }
}

impl Runs<'_> {
    pub async fn fail_corrupt(&self, event: &Event, raw: &Value) -> Result<bool, Failure> {
        let db = self.0.pool(&event.project)?.get().await?;
        let changed = db.execute("UPDATE dc_runs SET failure='Corrupt run snapshot' WHERE id=$1 AND snapshot=$2 AND failure IS NULL RETURNING pg_notify('dc_wakeup','run:' || id)",
            &[&event.run, raw]).await?;
        Ok(changed != 0)
    }

    pub fn check_project(&self, project: &str) -> Result<(), AppError> {
        self.0.pool(project).map(|_| ())
    }

    pub(crate) fn has_archive(&self, project: &str) -> bool {
        self.0.is_migrated(project)
    }

    pub async fn fail(&self, event: &Event, attempt: i64, message: &str) -> Result<(), Failure> {
        let mut db = self.0.pool(&event.project)?.get().await?;
        let tx = db.transaction().await?;
        let Some((mut run, deadline)) = lock_run(&tx, &event.run).await? else {
            return Ok(());
        };
        let owns = tx
            .query_opt(
                "SELECT 1 FROM dc_run_claims WHERE run_id=$1 AND event_id=$2
                 AND attempt=$3 AND leased_until>clock_timestamp()",
                &[&event.run, &event.id, &attempt],
            )
            .await?.is_some();
        if owns && (run.drains_finalizers() || before_deadline(deadline, utc_ms(&tx).await?)) {
            record_failure(&tx, &mut run, event, message).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn admit(
        &self,
        validate: &Transport,
        plan: Plan,
        id: String,
        node: &str,
        message: Message,
        invocation: Option<&str>,
        timeout: i32,
    ) -> Result<String, Failure> {
        let project = plan.project.clone();
        let request = message.value.get("request").cloned();
        let revision = message
            .value
            .pointer("/settings/revision")
            .and_then(Value::as_i64);
        let pinned = request.as_ref().map(|_| message.value.clone());
        // Keep the executable job, but omit the shared history record for private integration queries.
        let request = request.filter(|r| r["source"] != "integration");
        let fingerprint = invocation
            .map(|_| serde_json::to_vec(request.as_ref().unwrap_or(&message.value)))
            .transpose()?
            .map(|bytes| format!("{:x}", Sha256::digest(bytes)));
        let mut run = Run::new(plan, id.clone())?;
        let event = run.register_input(node, message).map_err(ingress_error)?;
        validate.envelope(&event)?;
        let snapshot = encode_snapshot(&run)?;
        let mut db = self.0.pool(&project)?.get().await?;
        let tx = db.transaction().await?;
        if let Some(key) = invocation {
            tx.execute(
                "INSERT INTO dc_run_invocations(key,fingerprint) VALUES ($1,$2)
                 ON CONFLICT(key) DO NOTHING",
                &[&key, &fingerprint],
            )
            .await?;
            let row = tx.query_one(
                "SELECT fingerprint,run_id,cancelled FROM dc_run_invocations WHERE key=$1 FOR UPDATE",
                &[&key],
            ).await?;
            if row.get::<_, bool>(2) {
                return Err(Box::new(AppError::Conflict(
                    "Invocation was cancelled".into(),
                )));
            }
            if row.get::<_, Option<String>>(0) != fingerprint {
                return Err(Box::new(AppError::Conflict(
                    "Invocation key belongs to a different request".into(),
                )));
            }
            if let Some(existing) = row.get::<_, Option<String>>(1) {
                tx.commit().await?;
                return Ok(existing);
            }
        }
        let limit = std::env::var("DC_PROJECT_ACTIVE_RUNS").ok()
            .and_then(|value| value.parse::<i64>().ok()).unwrap_or(64).clamp(1, 4096);
        // Each project has its own database. Hold this lock through the new run insert.
        tx.query_one("SELECT pg_advisory_xact_lock(718472103)", &[])
            .await?;
        let active: i64 = tx
            .query_one(
                "SELECT count(*) FROM (SELECT 1 FROM dc_runs WHERE failure IS NULL AND (
                (run_phase='running' AND (deadline_at IS NULL OR deadline_at>clock_timestamp()))
                OR run_phase='draining'
             ) LIMIT $1) AS active",
                &[&limit],
            )
            .await?
            .get(0);
        if active >= limit {
            return Err(AppError::Unavailable("Project has reached its active run limit".into()).into());
        }
        tx.execute(
            "INSERT INTO dc_runs (id,snapshot,request,settings_revision,pinned_job,deadline_at,recovery_after)
             VALUES ($1,$2,$3,$4,$5,clock_timestamp()+make_interval(secs=>$6::int),clock_timestamp()+interval '20 seconds')",
            &[&id, &snapshot, &request, &revision, &pinned, &timeout],
        )
        .await?;
        if request.is_some() {
            tx.execute("INSERT INTO dc_admin_runs (run_id) VALUES ($1)", &[&id])
                .await?;
        }
        enqueue(&tx, &event).await?;
        if let Some(key) = invocation {
            tx.execute(
                "UPDATE dc_run_invocations SET run_id=$2 WHERE key=$1",
                &[&key, &id],
            )
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub async fn register_input(
        &self,
        validate: &Transport,
        project: &str,
        id: &str,
        node: &str,
        message: Message,
    ) -> Result<(Event, bool), Failure> {
        let mut db = self.0.pool(project)?.get().await?;
        let tx = db.transaction().await?;
        let Some((mut run, deadline)) = lock_run(&tx, id).await? else {
            return Err(AppError::Conflict("Run is missing or closed".into()).into());
        };
        let event = run.register_input(node, message).map_err(ingress_error)?;
        if tx.query_opt("SELECT 1 FROM dc_entry_outbox WHERE run_id=$1 AND event_id=$2",
            &[&id, &event.id]).await?.is_some() {
            tx.commit().await?;
            return Ok((event, false));
        }
        if !before_deadline(deadline, utc_ms(&tx).await?) {
            return Err(AppError::Conflict("Run deadline has passed".into()).into());
        }
        validate.envelope(&event)?;
        tx.execute("UPDATE dc_runs SET snapshot=$2 WHERE id=$1", &[&id, &encode_snapshot(&run)?]).await?;
        let inserted = enqueue(&tx, &event).await?;
        tx.commit().await?;
        Ok((event, inserted))
    }

    pub(crate) async fn claim(&self, event: &Event, failures: u16) -> Result<Claim, Failure> {
        let mut db = self.0.pool(&event.project)?.get().await?;
        let tx = db.transaction().await?;
        let Some((mut run, deadline)) = lock_run(&tx, &event.run).await? else {
            return Ok(Claim::Closed);
        };
        let now = utc_ms(&tx).await?;
        if !run.drains_finalizers() && !before_deadline(deadline, now) {
            return Ok(Claim::Closed);
        }
        if event.stage == ruvent_graph::Stage::Input && run.accept_delivery(event)? {
            let snapshot = encode_snapshot(&run)?;
            tx.execute(
                "UPDATE dc_runs SET snapshot=$2 WHERE id=$1",
                &[&event.run, &snapshot],
            )
            .await?;
        }
        let remaining = event.not_before_ms.unwrap_or(0).saturating_sub(now);
        let claim = match run.prepare(event)? {
            Preparation::Replay(next) => Claim::Replay(next),
            Preparation::Work(_) if remaining > 0 => return Err(Error::NotDue(remaining).into()),
            Preparation::Work(work) => match tx
                .query_typed_opt(
                    "INSERT INTO dc_run_claims(run_id,event_id,attempt,leased_until)
                 VALUES($1,$2,1,clock_timestamp()+make_interval(secs=>$3::int))
                 ON CONFLICT(run_id,event_id) DO UPDATE
                 SET attempt=dc_run_claims.attempt+1,leased_until=EXCLUDED.leased_until
                 WHERE dc_run_claims.leased_until <= clock_timestamp()
                 RETURNING attempt",
                    &[
                        (&event.run, Type::TEXT),
                        (&event.id, Type::TEXT),
                        (&LEASE_SECONDS, Type::INT4),
                    ],
                )
                .await?
            {
                Some(row) => Claim::Ready {
                    work,
                    attempt: row.get(0),
                },
                None => Claim::Busy,
            },
        };
        if let Claim::Ready { attempt, .. } = &claim {
            if *attempt > MAX_ATTEMPTS || i64::from(failures) >= MAX_ATTEMPTS {
                record_failure(&tx, &mut run, event, "Graph work retry limit exceeded").await?;
                tx.commit().await?;
                return Ok(Claim::Closed);
            }
        }
        tx.commit().await?;
        Ok(claim)
    }

    pub(crate) async fn renew(&self, event: &Event, attempt: i64) -> Result<bool, Failure> {
        let db = self.0.pool(&event.project)?.get().await?;
        let n = db.execute(
            "UPDATE dc_run_claims c SET leased_until=clock_timestamp()+make_interval(secs=>$4::int)
             FROM dc_runs r WHERE c.run_id=r.id AND c.run_id=$1 AND c.event_id=$2 AND c.attempt=$3
             AND c.leased_until>clock_timestamp() AND r.failure IS NULL AND (
                 (r.run_phase='running' AND (r.deadline_at IS NULL OR r.deadline_at>clock_timestamp()))
                 OR ($5::bool AND r.run_phase='draining')
             )",
            &[&event.run,&event.id,&attempt,&LEASE_SECONDS,&event.kind.is_finalizer()],
        ).await?;
        Ok(n != 0)
    }

    pub(crate) async fn release(&self, event: &Event, attempt: i64) -> Result<(), Failure> {
        let db = self.0.pool(&event.project)?.get().await?;
        db.execute(
            "UPDATE dc_run_claims SET leased_until=clock_timestamp()
             WHERE run_id=$1 AND event_id=$2 AND attempt=$3",
            &[&event.run, &event.id, &attempt],
        )
        .await?;
        Ok(())
    }

    pub async fn commit(
        &self,
        validate: &Transport,
        event: &Event,
        attempt: i64,
        decision: Decision,
    ) -> Result<Vec<Event>, Failure> {
        let mut db = self.0.pool(&event.project)?.get().await?;
        let tx = db.transaction().await?;
        let Some((mut run, deadline)) = lock_run(&tx, &event.run).await? else {
            return Ok(Vec::new());
        };
        // Check the lease and sample the database clock after acquiring the row lock.
        let owned = tx
            .query_typed_opt(
                "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint
                 FROM dc_run_claims WHERE run_id=$1 AND event_id=$2 AND attempt=$3
                 AND leased_until > clock_timestamp()",
                &[
                    (&event.run, Type::TEXT),
                    (&event.id, Type::TEXT),
                    (&attempt, Type::INT8),
                ],
            )
            .await?
            .ok_or(ruvent_graph::Error::Stale)?;
        let now = u64::try_from(owned.get::<_, i64>(0))?;
        if !run.drains_finalizers() && !before_deadline(deadline, now) {
            return Ok(Vec::new());
        }
        let mut next = run.commit_at(decision, now)?;
        if run.plan().revision.split('/').next() == Some(crate::domain::graph::WORKSPACE_REVISION) {
            // Record pure result transitions in this commit. Application work remains
            // in its own claim; newly ready work is recovered from the same snapshot.
            next = commit_stored_results(&mut run, next, now).await?;
        }
        validate
            .validate_followups(event, &next)
            .map_err(|error| ruvent_graph::Error::Invalid(error.to_string()))?;
        let snapshot = encode_snapshot(&run)?;
        let implementation = &run.plan().nodes[&event.node].body.implementation;
        let pinned = (event.stage == ruvent_graph::Stage::Body
            && matches!(
                implementation.as_str(),
                crate::domain::graph::CITED_PLAN_BODY | crate::domain::graph::CONFIGURED_PLAN_BODY
            ))
        .then(|| run.completed_bodies(implementation).next())
        .flatten()
        .and_then(|body| body.pointer("/plan/job"));
        let update = tx
            .prepare_cached(
                "UPDATE dc_runs SET snapshot=$2,pinned_job=coalesce($3,pinned_job) WHERE id=$1",
            )
            .await?;
        tx.execute(&update, &[&event.run, &snapshot, &pinned])
            .await?;
        if run.result().is_some() {
            finish_and_notify(&tx, &event.run).await?;
        }
        tx.commit().await?;
        Ok(next)
    }

    pub async fn result(&self, project: &str, id: &str) -> Result<Option<Value>, AppError> {
        let db = self
            .0
            .pool(project)?
            .get()
            .await
            .map_err(super::source_error)?;
        let row = db
            .query_typed_one(
                "SELECT CASE WHEN run_phase<>'running' THEN snapshot END, failure
                 FROM dc_runs WHERE id=$1",
                &[(&id, Type::TEXT)],
            )
            .await
            .map_err(super::source_error)?;
        if let Some(failure) = row.get::<_, Option<String>>(1) {
            return Err(AppError::Internal(failure));
        }
        let Some(snapshot) = row.get::<_, Option<Value>>(0) else { return Ok(None) };
        let run: Run = decode_snapshot(snapshot).map_err(super::source_error)?;
        Ok(run.result().cloned())
    }

    pub(crate) async fn next_deadline(&self, project: &str) -> Result<Option<i64>, Failure> {
        let row = self.0.pool(project)?.get().await?.query_one(
            "SELECT ceil(extract(epoch FROM min(deadline_at)-clock_timestamp())*1000)::bigint
             FROM dc_runs WHERE failure IS NULL AND run_phase='running' AND deadline_at IS NOT NULL",
            &[]).await?;
        Ok(row.get(0))
    }

    pub(crate) async fn expire_due(&self, project: &str) -> Result<(), Failure> {
        let mut db = self.0.pool(project)?.get().await?;
        let tx = db.transaction().await?;
        let rows = tx
            .query(
                "SELECT id,snapshot FROM dc_runs
             WHERE failure IS NULL AND run_phase='running' AND deadline_at<=clock_timestamp()
             ORDER BY deadline_at,id LIMIT 8 FOR UPDATE SKIP LOCKED",
            &[],
        ).await?;
        for row in rows {
            let id: String = row.get(0);
            let mut run: Run = match decode_snapshot(row.get(1)) {
                Ok(run) => run,
                Err(SnapshotFault::Unsupported) => continue,
                Err(SnapshotFault::Corrupt(_)) => {
                    tx.execute(
                        "UPDATE dc_runs SET failure='Corrupt run snapshot' WHERE id=$1",
                        &[&id],
                    )
                    .await?;
                    finish_and_notify(&tx, &id).await?;
                    continue;
                }
            };
            let result = match crate::domain::graph::deadline_result(&run) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("cannot finalize run {id} at deadline: {error}");
                    tx.execute(
                        "UPDATE dc_runs SET failure='Could not verify deadline result' WHERE id=$1",
                        &[&id],
                    )
                    .await?;
                    finish_and_notify(&tx, &id).await?;
                    continue;
                }
            };
            run.finish(result);
            tx.execute(
                "UPDATE dc_runs SET snapshot=$2 WHERE id=$1",
                &[&id, &encode_snapshot(&run)?],
            )
            .await?;
            finish_and_notify(&tx, &id).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn has_live_runs(&self, project: &str) -> Result<bool, Failure> {
        let db = self.0.pool(project)?.get().await?;
        let row = db
            .query_one(
                "SELECT EXISTS (SELECT FROM dc_runs
             WHERE failure IS NULL AND run_phase IN ('running','draining'))",
                &[],
            )
            .await?;
        Ok(row.get(0))
    }

    pub(crate) async fn cleanup_artifacts(&self, project: &str) -> Result<u64, Failure> {
        let db = self.0.pool(project)?.get().await?;
        let removed = db
            .execute(
                "DELETE FROM dc_run_artifacts AS artifact
             USING (SELECT run_id, key FROM dc_run_artifacts a
                 JOIN dc_runs r ON r.id=a.run_id
                 WHERE r.created_at < clock_timestamp() - interval '1 hour'
                   AND (r.failure IS NOT NULL OR r.run_phase='finished')
                 LIMIT 256) expired
             WHERE artifact.run_id=expired.run_id AND artifact.key=expired.key",
                &[],
            )
            .await?;
        Ok(removed)
    }

    /// Revisit committed ready work after a lost delivery or acknowledgment.
    /// A live attempt owns its work until the database lease expires.
    pub(crate) async fn recover_ready(&self, project: &str) -> Result<Vec<Event>, Failure> {
        let mut db = self.0.pool(project)?.get().await?;
        let tx = db.transaction().await?;
        let rows = tx
            .query(
                "WITH due AS (
                SELECT id FROM dc_runs
                WHERE failure IS NULL AND run_phase IN ('running','draining')
                  AND (recovery_after IS NULL OR recovery_after<=statement_timestamp())
                  AND (run_phase='draining' OR deadline_at IS NULL OR deadline_at>clock_timestamp())
                ORDER BY recovery_after NULLS FIRST,id LIMIT 8 FOR UPDATE SKIP LOCKED
             )
             UPDATE dc_runs r SET recovery_after=clock_timestamp()+interval '20 seconds'
             FROM due WHERE r.id=due.id RETURNING r.id,r.snapshot",
                &[],
            )
            .await?;
        let mut events = Vec::new();
        for row in rows {
            let id: String = row.get(0);
            let Ok(run) = decode_snapshot(row.get(1)) else {
                continue;
            };
            let active: BTreeSet<String> = tx.query(
                "SELECT event_id FROM dc_run_claims WHERE run_id=$1 AND leased_until>clock_timestamp()",
                &[&id],
            ).await?.into_iter().map(|row| row.get(0)).collect();
            events.extend(
                run.ready()
                    .into_iter()
                    .filter(|event| !active.contains(&event.id)),
            );
        }
        tx.commit().await?;
        Ok(events)
    }

    pub(crate) async fn cancel_invocation(&self, project: &str, key: &str) -> Result<(), AppError> {
        let mut db = self
            .0
            .pool(project)?
            .get()
            .await
            .map_err(super::source_error)?;
        let tx = db.transaction().await.map_err(super::source_error)?;
        let row = tx
            .query_one(
                "INSERT INTO dc_run_invocations(key,cancelled) VALUES ($1,true)
             ON CONFLICT(key) DO UPDATE SET cancelled=true RETURNING run_id",
                &[&key],
            )
            .await
            .map_err(super::source_error)?;
        if let Some(id) = row.get::<_, Option<String>>(0) {
            tx.execute(
                "WITH cancelled AS (
                     UPDATE dc_runs SET failure='Cancelled' WHERE id=$1 AND failure IS NULL
                       AND run_phase='running' RETURNING id, pg_notify('dc_wakeup','run:' || id)
                 )
                 UPDATE dc_admin_runs SET finished_at=now() WHERE run_id IN (SELECT id FROM cancelled)",
                &[&id],
            ).await.map_err(super::source_error)?;
        }
        tx.commit().await.map_err(super::source_error)?;
        Ok(())
    }

    pub async fn history(
        &self,
        project: &str,
        term: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Value>, AppError> {
        let db = self
            .0
            .pool(project)?
            .get()
            .await
            .map_err(super::source_error)?;
        let legacy = if self.0.is_migrated(project) {
            "UNION ALL SELECT 'legacy-'||id, created_at, query, to_jsonb(r)->>'source',
              to_jsonb(r)->>'effort', status, error, true FROM augment_runs r
              WHERE NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=r.id)"
        } else {
            ""
        };
        let sql = format!("SELECT id,created_at::text,query,source,effort,status,error,legacy FROM (
            SELECT id,created_at,request->>'query' AS query,request->>'source' AS source,request->>'effort' AS effort,
              CASE WHEN failure='Cancelled' THEN 'cancelled'
                   WHEN failure IS NOT NULL OR snapshot#>>'{{termination,result,context_error}}' IS NOT NULL THEN 'error'
                   WHEN run_phase<>'running' THEN 'ok' ELSE 'running' END AS status,
              COALESCE(failure,snapshot#>>'{{termination,result,context_error}}') AS error, false AS legacy
              FROM dc_runs WHERE request IS NOT NULL AND NOT EXISTS (
                SELECT 1 FROM dc_admin_runs a JOIN dc_admin_deleted_runs d ON d.number=a.number WHERE a.run_id=dc_runs.id
              )
            {legacy}
        ) history WHERE $1='' OR position(lower($1) in lower(query))>0 ORDER BY created_at DESC,id DESC LIMIT $2 OFFSET $3");
        let rows = db
            .query(&sql, &[&term, &limit, &offset])
            .await
            .map_err(super::source_error)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                json!({"id":r.get::<_,String>(0), "createdAt":r.get::<_,String>(1),
            "query":r.get::<_,Option<String>>(2), "source":r.get::<_,Option<String>>(3),
            "effort":r.get::<_,Option<String>>(4), "status":r.get::<_,String>(5),
            "error":r.get::<_,Option<String>>(6), "legacy":r.get::<_,bool>(7)})
            })
            .collect())
    }

    pub async fn detail(&self, project: &str, id: &str) -> Result<Value, AppError> {
        let db = self
            .0
            .pool(project)?
            .get()
            .await
            .map_err(super::source_error)?;
        if let Some(legacy) = id
            .strip_prefix("legacy-")
            .and_then(|id| id.parse::<i32>().ok())
        {
            if !self.0.is_migrated(project) {
                return Err(run_not_found());
            }
            let row = db
                .query_opt(
                    "SELECT to_jsonb(r) FROM augment_runs r WHERE id=$1 AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=r.id)",
                    &[&legacy],
                )
                .await
                .map_err(super::source_error)?
                .ok_or_else(run_not_found)?;
            let data: Value = row.get(0);
            let nodes = db
                .query(
                    "SELECT to_jsonb(n) FROM augment_run_nodes n WHERE run_id=$1 LIMIT 500",
                    &[&legacy],
                )
                .await
                .map_err(super::source_error)?;
            return Ok(json!({
                "id":id, "query":data["query"], "source":data["source"], "status":data["status"], "error":data["error"], "legacy":true,
                "result":{"context":data["context"],"pairs":data["pairs"],"routing":data["routing"],"plan":data["plan"],"answers":data["answers"],
                    "nodes":nodes.iter().map(|r| r.get::<_,Value>(0)).collect::<Vec<_>>()}
            }));
        }
        let row = db
            .query_opt(
                "SELECT request, settings_revision, snapshot, failure, created_at::text
            FROM dc_runs WHERE id=$1 AND request IS NOT NULL AND NOT EXISTS (
                SELECT 1 FROM dc_admin_runs a JOIN dc_admin_deleted_runs d ON d.number=a.number WHERE a.run_id=dc_runs.id
            )",
                &[&id],
            )
            .await
            .map_err(super::source_error)?
            .ok_or_else(run_not_found)?;
        let request: Value = row.get(0);
        let snapshot: Value = row.get(2);
        let result = snapshot.pointer("/termination/result");
        let error: Option<String> = row.get::<_, Option<String>>(3).or_else(|| {
            result
                .and_then(|result| result["context_error"].as_str())
                .map(str::to_owned)
        });
        let stage = ["write", "research", "route"].into_iter().find(|stage| {
            snapshot["events"].as_object().is_some_and(|events| {
                events
                    .values()
                    .any(|record| record["event"]["node"].as_str() == Some(*stage))
            })
        });
        Ok(
            json!({"id":id,"createdAt":row.get::<_,String>(4),"query":request["query"],"source":request["source"],
            "effort":request["effort"],"status":status(error.as_deref(),result.is_some()),"error":error,
            "settingsRevision":row.get::<_,Option<i64>>(1), "stage":stage, "result":result.filter(|_| error.is_none())}),
        )
    }

    pub async fn cancel(&self, project: &str, id: &str) -> Result<bool, AppError> {
        let db = self
            .0
            .pool(project)?
            .get()
            .await
            .map_err(super::source_error)?;
        let count = db
            .execute(
                "WITH cancelled AS (
                    UPDATE dc_runs SET failure='Cancelled' WHERE id=$1 AND request IS NOT NULL
                    AND failure IS NULL AND run_phase='running' RETURNING id, pg_notify('dc_wakeup','run:' || id)
                )
                UPDATE dc_admin_runs SET finished_at=now() WHERE run_id IN (SELECT id FROM cancelled)",
                &[&id],
            )
            .await
            .map_err(super::source_error)?;
        Ok(count > 0)
    }

    pub async fn is_cancelled(&self, event: &Event) -> Result<bool, Failure> {
        let db = self.0.pool(&event.project)?.get().await?;
        let row = db
            .query_one(
                "SELECT COALESCE(failure='Cancelled',false) FROM dc_runs WHERE id=$1",
                &[&event.run],
            )
            .await?;
        Ok(row.get(0))
    }

    pub async fn pending(&self, project: &str) -> Result<Vec<Entry>, Failure> {
        let db = self.0.pool(project)?.get().await?;
        let rows = db
            .query(
                "SELECT run_id, event FROM dc_entry_outbox
             WHERE published_at IS NULL ORDER BY run_id,event_id LIMIT 32",
                &[],
            )
            .await?;
        rows.into_iter()
            .map(|row| {
                Ok(Entry {
                    project: project.into(),
                    run: row.get(0),
                    event: serde_json::from_value(row.get(1))?,
                })
            })
            .collect()
    }

    pub fn projects(&self) -> Vec<String> {
        self.0.project_ids()
    }

    pub async fn published(&self, entry: &Entry) -> Result<(), Failure> {
        self.mark_published(&entry.project, &[entry]).await
    }

    pub(crate) async fn mark_published(
        &self,
        project: &str,
        entries: &[&Entry],
    ) -> Result<(), Failure> {
        if entries.is_empty() {
            return Ok(());
        }
        if entries.iter().any(|entry| entry.project != project) {
            return Err("Mixed projects in outbox acknowledgment".into());
        }
        let runs: Vec<_> = entries.iter().map(|entry| entry.run.as_str()).collect();
        let events: Vec<_> = entries
            .iter()
            .map(|entry| entry.event.id.as_str())
            .collect();
        let db = self.0.pool(project)?.get().await?;
        let statement = db
            .prepare_cached(
                "UPDATE dc_entry_outbox o SET published_at=now()
             FROM unnest($1::text[], $2::text[]) AS ack(run_id,event_id)
             WHERE o.run_id=ack.run_id AND o.event_id=ack.event_id AND o.published_at IS NULL",
            )
            .await?;
        db.execute(&statement, &[&runs, &events]).await?;
        Ok(())
    }
}

fn status(error: Option<&str>, completed: bool) -> &'static str {
    match (error, completed) {
        (Some("Cancelled"), _) => "cancelled",
        (Some(_), _) => "error",
        (None, true) => "ok",
        (None, false) => "running",
    }
}

fn run_not_found() -> AppError {
    AppError::NotFound("Run not found in this project".into())
}

#[cfg(test)]
mod contract_test;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untagged_v1_keeps_its_plan_and_event_identity_when_written_again() {
        let plan: Plan = serde_json::from_value(json!({
            "project":"old", "revision":"citations-v2", "entries":["start"], "max_activations":5,
            "nodes":{"start":{"input":{"implementation":"require-types.v1", "config":["query"]},
                "body":{"implementation":"old-body.v1"},"output":{"implementation":"finish.v1"},"targets":[]}}
        })).unwrap();
        let mut run = Run::new(plan, "old-run".into()).unwrap();
        let event = run.register_input("start", Message {
            id:"query-id".into(), kind:"query".into(), group:"request".into(), value:json!("question"),
        }).unwrap();
        let mut stored = encode_snapshot(&run).unwrap();
        let fields = stored.as_object_mut().unwrap();
        assert_eq!(fields.remove("_dc_format"), Some(json!(ruvent_graph::SNAPSHOT_VERSION)));
        assert_eq!(fields.remove("result_references"), Some(json!(true)));
        assert_eq!(fields.remove("split_execution"), Some(json!(true)));
        let restored = decode_snapshot(stored).unwrap();
        assert_eq!(restored.ready(), vec![event]);
        assert_eq!(restored.plan().nodes["start"].input.implementation, "require-types.v1");
        assert_eq!(encode_snapshot(&restored).unwrap()["_dc_format"], 1);
    }

    #[test]
    fn snapshot_read_distinguishes_corrupt_shape_from_newer_format() {
        let corrupt = serde_json::json!({"_dc_format": ruvent_graph::SNAPSHOT_VERSION});
        assert!(matches!(
            decode_snapshot(corrupt),
            Err(SnapshotFault::Corrupt(_))
        ));
        let future = serde_json::json!({"_dc_format": ruvent_graph::SNAPSHOT_VERSION + 1});
        assert!(matches!(
            decode_snapshot(future),
            Err(SnapshotFault::Unsupported)
        ));
    }
}
