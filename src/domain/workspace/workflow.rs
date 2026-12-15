mod presentation;
mod reinforcement;
mod research;

use super::{
    artifacts::Artifact,
    evidence::{self, CitedItemResult},
    parallel::{self, Completed, Task},
    routing, telemetry, EmbeddingRef, GapCheck, Job, Material, Mode, Models, Store, Written,
};
use crate::domain::{graph::required_input, AppError, Effort};
use parallel::{decode, delivery, encode, required};
use ruvent_graph::{Activation, Binding, Error, Inbox, Input, Message, Node, Output, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const PLAN_OUTPUT: &str = "context-v5-plan-output.v1";
pub(crate) const ITEM_OUTPUT: &str = "context-v5-item-output.v1";
pub(crate) const REQUEST_OUTPUT: &str = "context-v5-request-output.v1";
const START: &str = "item-start";
const GAP: &str = "gap-check";
const ROUTE: &str = "researcher-route";
const PREPARE_SEARCH: &str = "search-prepare";
const EMBED: &str = "query-embedding";
const SEARCH: &str = "researcher-search";
const PROCEDURE: &str = "procedure-select";
const VERIFY: &str = "evidence-verify";
const SETTLE: &str = "item-settle";
const WRITE: &str = "context-writer";
const ANSWER: &str = "answer-draft";
const BASELINE: &str = "answer-baseline";
const EVALUATE: &str = "answer-evaluate";
const RELEASE: &str = "answer-release";
const WORK: &str = "context.v5.work";
const GAP_JOB: &str = "context.v5.gap";
const SEARCH_JOB: &str = "context.v5.search";
const SEARCH_READY: &str = "context.v5.search-ready";
const EMBEDDING_NEEDED: &str = "context.v5.embedding-needed";
const EMBEDDING_RESOLVED: &str = "context.v5.embedding-resolved";
const SEARCHED: &str = "context.v5.materials";
const CHOSEN: &str = "context.v5.procedures";
const ROUTED: &str = "context.v5.routed";
const PROCEDURE_JOB: &str = "context.v5.procedure";
const PROCEDURE_READY: &str = "context.v5.procedure-ready";
const CHECKED: &str = "context.v5.checked";
const COMPLETED: &str = "context.v5.completed";
const WRITTEN: &str = "context.v5.written";
const DRAFTED: &str = "context.v5.drafted";
const EVALUATED: &str = "context.v5.evaluated";
const WRITE_JOB: &str = "context.v5.write";
const BASELINE_JOB: &str = "context.v5.baseline-job";
const BASELINE_READY: &str = "context.v5.baseline";

// One prepare, embedding compute, embedding delivery, search and procedure per selected
// researcher. An item may repeat the search once. Each round also has its own output nodes.
pub(crate) const MAX_ACTIVATIONS: u64 = 3 + 6 * 6 + (40 + 5 * 8) * (3 + 2 * (3 + 500 * 5));

#[derive(Serialize, Deserialize)]
struct Work {
    task: Task,
    query: String,
    carry: BTreeSet<String>,
    attempt: u8,
    previous: Option<Artifact<CitedItemResult>>,
}

#[derive(Serialize, Deserialize)]
struct Routed {
    work: Work,
    selected: Vec<i32>,
    routing: Vec<Value>,
    calls: Vec<Value>,
}

#[derive(Serialize, Deserialize)]
enum SearchInput {
    Text(String),
    Vector {
        embedding: EmbeddingRef,
        lexical: Option<String>,
    },
    Failed(String),
}

#[derive(Serialize, Deserialize)]
struct SearchJob {
    index: usize,
    researcher: i32,
    input: SearchInput,
    known_embedding: Option<EmbeddingRef>,
    vector_capable: bool,
    needs_procedure: bool,
    local_job: Option<Job>,
    item: String,
}

#[derive(Serialize, Deserialize)]
struct SearchReport {
    index: usize,
    researcher: i32,
    material: Artifact<Vec<Material>>,
    error: Option<String>,
    calls: Vec<Value>,
}

#[derive(Serialize, Deserialize)]
struct ProcedureJob {
    index: usize,
    researcher: i32,
    query: String,
    local_job: Option<Job>,
    item: String,
}

#[derive(Serialize, Deserialize)]
struct EmbeddingRequest {
    key: EmbeddingRef,
    input: String,
    model: Option<String>,
    search: SearchJob,
    group: String,
    lexical: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct EmbeddingOutcome {
    owner: String,
    error: Option<String>,
}

#[derive(Serialize, Deserialize)]
enum SearchStep {
    Ready { search: SearchJob, group: String },
    Need(Box<EmbeddingRequest>),
    Resolved(EmbeddingOutcome),
}

#[derive(Serialize, Deserialize)]
struct ProcedureReport {
    index: usize,
    researcher: i32,
    procedures: Vec<i32>,
    routing: Vec<Value>,
    calls: Vec<Value>,
}

#[derive(Serialize, Deserialize)]
struct Checked {
    routed: Routed,
    reports: Vec<SearchReport>,
    evidence: CitedItemResult,
}

#[derive(Serialize, Deserialize)]
enum ItemStep {
    Research(Work),
    Complete(Completed),
    Assess {
        work: Work,
        parents: Vec<CitedItemResult>,
    },
}

#[derive(Deserialize)]
struct Assessment {
    facts: Vec<Fact>,
}

#[derive(Deserialize)]
struct Fact {
    fact: String,
    source: Option<usize>,
    quote: Option<String>,
    #[serde(default)]
    volatile: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct WriteJob {
    written: Written,
    round: RoundPlan,
    approved: Artifact<Vec<CitedItemResult>>,
    after: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct ContextReady {
    output: Artifact<WriteJob>,
    writer: bool,
    answer: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct RoundPlan {
    plan: evidence::CitedPlan,
    lookup_job: bool,
    round: usize,
    pending: Vec<String>,
    previous: Option<Artifact<Vec<CitedItemResult>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<reinforcement::Review>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    prior_parents: BTreeMap<String, CitedItemResult>,
    history: Vec<Value>,
}

#[derive(Serialize, Deserialize)]
struct Drafted {
    output: Artifact<WriteJob>,
    draft: Option<String>,
    after: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct Evaluation {
    score: u32,
    reason: String,
    #[serde(default)]
    missing: Vec<Missing>,
}

#[derive(Serialize, Deserialize)]
struct Missing {
    name: String,
    #[serde(default, rename = "targetId", skip_serializing_if = "Option::is_none")]
    target_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(
        default,
        deserialize_with = "optional_needs",
        skip_serializing_if = "Vec::is_empty"
    )]
    needs: Vec<String>,
}

fn optional_needs<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Serialize, Deserialize)]
enum EvaluationStep {
    Release(Artifact<WriteJob>),
    Reinforce(RoundPlan),
}

pub(crate) fn nodes() -> BTreeMap<String, Node> {
    let requirements = |kind| required_input(&[kind]);
    let binding = |implementation: &str| Binding {
        implementation: implementation.into(),
        config: Value::Null,
    };
    let node = |id: &str, input: Binding, output: &str, targets: &[&str]| {
        (
            id.into(),
            Node {
                input,
                body: binding(id),
                output: binding(output),
                targets: targets.iter().map(|id| (*id).into()).collect(),
            },
        )
    };
    let dynamic = |id, observed: &[&str]| {
        binding(id)
            .with_observed_input_kinds(observed.iter().copied())
            .expect("distinct event kinds")
    };
    BTreeMap::from([
        node(
            START,
            dynamic(parallel::ITEM_INPUT, &[parallel::TASK, parallel::PARENT]),
            START,
            &[GAP, ROUTE, parallel::ITEM],
        ),
        node(GAP, requirements(GAP_JOB), GAP, &[ROUTE, parallel::ITEM]),
        node(
            ROUTE,
            requirements(WORK),
            ROUTE,
            &[PREPARE_SEARCH, SEARCH, VERIFY, PROCEDURE],
        ),
        node(
            PREPARE_SEARCH,
            requirements(SEARCH_JOB),
            PREPARE_SEARCH,
            &[EMBED, SEARCH],
        ),
        node(
            EMBED,
            dynamic(EMBED, &[EMBEDDING_NEEDED, EMBEDDING_RESOLVED]),
            EMBED,
            &[EMBED, SEARCH],
        ),
        node(
            SEARCH,
            requirements(SEARCH_READY),
            SEARCH,
            &[PROCEDURE, VERIFY, SETTLE],
        ),
        node(
            PROCEDURE,
            required_input(&[PROCEDURE_JOB, PROCEDURE_READY]),
            PROCEDURE,
            &[SETTLE],
        ),
        node(
            VERIFY,
            dynamic(VERIFY, &[ROUTED, SEARCHED]),
            VERIFY,
            &[SETTLE],
        ),
        node(
            SETTLE,
            dynamic(SETTLE, &[CHECKED, CHOSEN]),
            SETTLE,
            &[ROUTE, parallel::ITEM],
        ),
        node(
            parallel::ITEM,
            requirements(COMPLETED),
            ITEM_OUTPUT,
            &[START, parallel::JOIN],
        ),
        node(
            parallel::JOIN,
            dynamic(parallel::JOIN, &[parallel::PLAN, parallel::ITEM_RESULT]),
            parallel::JOIN,
            &[WRITE, ANSWER, RELEASE],
        ),
        node(WRITE, requirements(WRITE_JOB), WRITE, &[ANSWER, RELEASE]),
        node(ANSWER, requirements(WRITTEN), ANSWER, &[EVALUATE, RELEASE]),
        node(BASELINE, requirements(BASELINE_JOB), BASELINE, &[RELEASE]),
        node(
            EVALUATE,
            requirements(DRAFTED),
            EVALUATE,
            &[RELEASE, START, ROUTE, parallel::JOIN],
        ),
        node(
            RELEASE,
            required_input(&[EVALUATED, BASELINE_READY]),
            "finish.v1",
            &[],
        ),
    ])
}

pub(crate) fn input(binding: &str, box_: &Inbox) -> Option<Result<Input>> {
    match binding {
        VERIFY => Some(join_indexed(box_, ROUTED, SEARCHED, "/selected")),
        SETTLE => Some(join_indexed(box_, CHECKED, CHOSEN, "/routed/selected")),
        EMBED => Some(embedding_input(box_)),
        parallel::JOIN => Some(join_items(box_)),
        _ => None,
    }
}

fn embedding_input(inbox: &Inbox) -> Result<Input> {
    let result = inbox
        .pending
        .iter()
        .find(|message| message.kind == EMBEDDING_RESOLVED);
    let requests = inbox
        .pending
        .iter()
        .filter(|message| message.kind == EMBEDDING_NEEDED);
    if let Some(result) = result {
        let outcome: EmbeddingOutcome = decode(&result.value)?;
        let mut requests = requests;
        let Some(request) =
            requests.find(|request| outcome.error.is_none() || request.id == outcome.owner)
        else {
            return Ok(Input::Wait {
                state: inbox.state.clone(),
            });
        };
        let mut take = vec![request.id.clone()];
        let mut read = vec![];
        let state = if outcome.error.is_some() {
            take.push(result.id.clone());
            Value::Null
        } else {
            read.push(result.id.clone());
            inbox.state.clone()
        };
        return Ok(Input::FireAndRecheck {
            key: format!("consume:{}", request.id),
            take,
            read,
            state,
        });
    }
    if inbox.state.is_null() {
        if let Some(request) = requests.into_iter().next() {
            return Ok(Input::Fire {
                key: format!("compute:{}", request.id),
                take: vec![],
                read: vec![request.id.clone()],
                state: json!(request.id),
            });
        }
    }
    Ok(Input::Wait {
        state: inbox.state.clone(),
    })
}

fn join_items(inbox: &Inbox) -> Result<Input> {
    let wait = || Input::Wait { state: Value::Null };
    if inbox.fired.contains(parallel::PLAN) {
        return Ok(wait());
    }
    let Some(plan) = inbox
        .pending
        .iter()
        .find(|message| message.kind == parallel::PLAN)
    else {
        return Ok(wait());
    };
    let pending = plan.value["pending"]
        .as_array()
        .ok_or_else(|| Error::Invalid("Context plan has no pending items".into()))?;
    let results = parallel::items_by_id(&inbox.pending, parallel::ITEM_RESULT)?;
    let mut take = vec![plan.id.clone()];
    for id in pending {
        let id = id
            .as_str()
            .ok_or_else(|| Error::Invalid("Context plan item has no id".into()))?;
        let Some(result) = results.get(id) else {
            return Ok(wait());
        };
        take.push(result.id.clone());
    }
    Ok(Input::Fire {
        key: parallel::PLAN.into(),
        take,
        read: Vec::new(),
        state: Value::Null,
    })
}

fn join_indexed(inbox: &Inbox, manifest: &str, result: &str, path: &str) -> Result<Input> {
    let wait = || Input::Wait { state: Value::Null };
    if inbox.fired.contains(manifest) {
        return Ok(wait());
    }
    let Some(plan) = inbox
        .pending
        .iter()
        .find(|message| message.kind == manifest)
    else {
        return Ok(wait());
    };
    let expected = plan
        .value
        .pointer(path)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            Error::Invalid("Search manifest is missing its ordered researchers".into())
        })?;
    let mut results = BTreeMap::new();
    for message in inbox
        .pending
        .iter()
        .filter(|message| message.kind == result)
    {
        let index = message.value["index"]
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .ok_or_else(|| Error::Invalid("Search result has no valid index".into()))?;
        if expected.get(index) != Some(&message.value["researcher"]) {
            return Err(Error::Invalid(
                "Search result does not match its manifest".into(),
            ));
        }
        results.entry(index).or_insert(&message.id);
    }
    if results.len() != expected.len() {
        return Ok(wait());
    }
    let take = std::iter::once(plan.id.clone())
        .chain(results.into_values().cloned())
        .collect();
    Ok(Input::Fire {
        key: manifest.into(),
        take,
        read: Vec::new(),
        state: Value::Null,
    })
}

pub(crate) fn handles(binding: &str) -> bool {
    matches!(
        binding,
        START
            | GAP
            | ROUTE
            | PREPARE_SEARCH
            | EMBED
            | SEARCH
            | PROCEDURE
            | VERIFY
            | SETTLE
            | parallel::ITEM
            | parallel::JOIN
            | WRITE
            | ANSWER
            | BASELINE
            | EVALUATE
            | RELEASE
    )
}

pub(crate) async fn body(
    name: &str,
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let project = &activation.project;
    let run = &activation.run;
    match name {
        START => research::start_item(store, activation, inputs).await,
        GAP => {
            let (work, parents) = decode(required(inputs, GAP_JOB)?)?;
            research::assess_gap(store, activation, work, parents).await
        }
        ROUTE => research::route_researchers(store, activation, inputs).await,
        PREPARE_SEARCH => {
            let search = decode(required(inputs, SEARCH_JOB)?)?;
            research::prepare_search(store, activation, search).await
        }
        EMBED => research::compute_embedding(store, activation, inputs).await,
        SEARCH => research::read_source(store, activation, inputs).await,
        PROCEDURE => research::select_procedures(store, activation, inputs).await,
        VERIFY => research::verify_evidence(store, activation, inputs).await,
        SETTLE => research::settle_item(store, activation, inputs).await,
        parallel::ITEM => Ok(required(inputs, COMPLETED)?.clone()),
        parallel::JOIN => {
            let mut round: RoundPlan = decode(required(inputs, parallel::PLAN)?)?;
            let artifacts = store.run_artifacts(project, run).map_err(app_error)?;
            let mut results = match round.previous.take() {
                Some(previous) => previous.load(artifacts.as_ref()).await.map_err(app_error)?,
                None => Vec::new(),
            };
            for message in inputs
                .iter()
                .filter(|message| message.kind == parallel::ITEM_RESULT)
            {
                results.push(decode(&message.value)?);
            }
            let (written, retained) = if let Some(review) = round.review.take() {
                let prior = review
                    .before
                    .load(artifacts.as_ref())
                    .await
                    .map_err(app_error)?;
                reinforcement::compare(&mut round, &mut results, prior, &review.targets)
                    .map_err(app_error)?
            } else {
                (
                    evidence::complete_now(round.plan.clone(), results.clone())
                        .map_err(app_error)?,
                    None,
                )
            };
            let approved = Artifact::save(artifacts.as_ref(), "approved", results)
                .await
                .map_err(app_error)?;
            let output = WriteJob {
                written,
                round,
                approved,
                after: retained,
            };
            if output.after.is_some() {
                return presentation::retain_context(store, activation, output).await;
            }
            presentation::ready_context(store, activation, "context-assembled", output).await
        }
        WRITE => {
            presentation::write_context(store, activation, decode(required(inputs, WRITE_JOB)?)?)
                .await
        }
        ANSWER => {
            presentation::draft_answer(store, activation, decode(required(inputs, WRITTEN)?)?).await
        }
        BASELINE => {
            presentation::baseline_answer(
                store,
                activation,
                decode(required(inputs, BASELINE_JOB)?)?,
            )
            .await
        }
        EVALUATE => {
            presentation::evaluate_answer(store, activation, decode(required(inputs, DRAFTED)?)?)
                .await
        }
        RELEASE => {
            let output =
                presentation::load_output(store, activation, decode(required(inputs, EVALUATED)?)?)
                    .await?;
            let before = required(inputs, BASELINE_READY)?;
            presentation::finish_result(store, activation, output, before).await
        }
        _ => Err(Error::Invalid("Unknown context workflow node".into())),
    }
}

pub(crate) fn output(name: &str, activation: &Activation, value: &Value) -> Option<Result<Output>> {
    let group = &activation.group;
    let emit = |to, kind| {
        Ok(Output::Emit(vec![delivery(
            to,
            kind,
            group.clone(),
            value.clone(),
        )]))
    };
    Some(match name {
        REQUEST_OUTPUT => request_output(group, value),
        PLAN_OUTPUT => initial_round(group, value),
        ITEM_OUTPUT => parallel::item_output_to(value, START),
        START | GAP | SETTLE => emit_item_step(value),
        ROUTE => route_output(group, value),
        PREPARE_SEARCH | EMBED => search_step_output(group, value),
        SEARCH => search_output(group, value),
        PROCEDURE => match group.rsplit_once('/') {
            Some((attempt, _)) => Ok(Output::Emit(vec![delivery(
                SETTLE,
                CHOSEN,
                attempt.into(),
                value.clone(),
            )])),
            None => Err(Error::Invalid("Procedure group has no attempt".into())),
        },
        VERIFY => emit(SETTLE, CHECKED),
        parallel::JOIN | WRITE => context_ready_output(group, value),
        ANSWER => emit(EVALUATE, DRAFTED),
        BASELINE => emit(RELEASE, BASELINE_READY),
        EVALUATE => match decode::<EvaluationStep>(value) {
            Ok(EvaluationStep::Release(result)) => release_output(group, &result),
            Ok(EvaluationStep::Reinforce(round)) => match group.rsplit_once('/') {
                Some((request, _)) => fan_out_round(request, round),
                None => Err(Error::Invalid("Evaluation group has no round".into())),
            },
            Err(error) => Err(error),
        },
        _ => return None,
    })
}

fn initial_round(group: &str, value: &Value) -> Result<Output> {
    let prepared: parallel::Prepared = decode(value)?;
    let pending = prepared
        .plan
        .items
        .iter()
        .map(|item| item.id.clone())
        .collect();
    fan_out_round(
        group,
        RoundPlan {
            plan: prepared.plan,
            lookup_job: prepared.lookup_job,
            round: 0,
            pending,
            previous: None,
            review: None,
            prior_parents: BTreeMap::new(),
            history: vec![],
        },
    )
}

fn request_output(group: &str, value: &Value) -> Result<Output> {
    let job: Job = decode(value)?;
    let mut requests = vec![delivery(
        "cite-plan",
        "context.routed",
        group.into(),
        value.clone(),
    )];
    if has_web_answer(&job) {
        requests.push(delivery(
            BASELINE,
            BASELINE_JOB,
            group.into(),
            value.clone(),
        ));
    } else {
        requests.push(delivery(RELEASE, BASELINE_READY, group.into(), Value::Null));
    }
    Ok(Output::Emit(requests))
}

fn has_web_answer(job: &Job) -> bool {
    job.request.source == super::RunSource::Web && !job.settings.config.ai.chat.model.is_empty()
}

fn release_output(group: &str, output: &Artifact<WriteJob>) -> Result<Output> {
    let (request, _) = group
        .rsplit_once('/')
        .ok_or_else(|| Error::Invalid("Release group has no round".into()))?;
    Ok(Output::Emit(vec![delivery(
        RELEASE,
        EVALUATED,
        request.into(),
        encode(output)?,
    )]))
}

fn context_ready_output(group: &str, value: &Value) -> Result<Output> {
    let ready: ContextReady = decode(value)?;
    if ready.writer {
        Ok(Output::Emit(vec![delivery(
            WRITE,
            WRITE_JOB,
            group.into(),
            encode(ready.output)?,
        )]))
    } else if ready.answer {
        Ok(Output::Emit(vec![delivery(
            ANSWER,
            WRITTEN,
            group.into(),
            encode(ready.output)?,
        )]))
    } else {
        release_output(group, &ready.output)
    }
}

fn fan_out_round(request_group: &str, mut round: RoundPlan) -> Result<Output> {
    let group = format!("{request_group}/r{}", round.round);
    let prepared = encode(parallel::Prepared {
        plan: round.plan.clone(),
        lookup_job: round.lookup_job,
    })?;
    let Output::Emit(mut deliveries) = parallel::fan_out_to(&group, &prepared, START)? else {
        return Err(Error::Invalid("Context plan did not emit tasks".into()));
    };
    deliveries.retain(|message| {
        message.kind == parallel::TASK
            && message.value["item"]["id"]
                .as_str()
                .is_some_and(|id| round.pending.iter().any(|item| item == id))
    });
    let mut parents = Vec::new();
    for message in &mut deliveries {
        let mut task: Task = decode(&message.value)?;
        let verification = reinforcement::verification(&round, &task.item.id);
        if let Some(query) = &verification {
            message.value["verificationQuery"] = json!(query);
        }
        // A predecessor from a completed round will not fire again. Send only
        // its approved findings to the ordinary dependency input of this task.
        for id in task
            .item
            .needs
            .iter()
            .filter(|id| !round.pending.contains(id))
        {
            let parent = round
                .prior_parents
                .get(id)
                .filter(|parent| parent.id == *id)
                .ok_or_else(|| Error::Invalid("Missing prior-round dependency".into()))?;
            parents.push(delivery(
                START,
                parallel::PARENT,
                message.group.clone(),
                encode(parent)?,
            ));
        }
        if task.item.needs.is_empty() {
            let (query, carry) = evidence::search_input(&round.plan.job, &task.item, &[])
                .map_err(|reason| Error::Invalid(reason.into()))?;
            if let Some(verification) = verification {
                task.item.query = verification;
            }
            *message = delivery(
                ROUTE,
                WORK,
                format!("{}/a0", message.group),
                encode(Work {
                    task,
                    query,
                    carry,
                    attempt: 0,
                    previous: None,
                })?,
            );
        }
    }
    round.prior_parents.clear();
    deliveries.extend(parents);
    deliveries.push(delivery(
        parallel::JOIN,
        parallel::PLAN,
        group,
        encode(round)?,
    ));
    Ok(Output::Emit(deliveries))
}

pub(crate) fn deadline(
    run: &ruvent_graph::Run,
) -> std::result::Result<Option<super::RunResult>, AppError> {
    let mut latest: Option<RoundPlan> = None;
    for manifest in run.deliveries_to(parallel::JOIN, parallel::PLAN) {
        let round: RoundPlan =
            serde_json::from_value(manifest.clone()).map_err(super::artifacts::invalid)?;
        if latest
            .as_ref()
            .is_none_or(|previous| previous.round < round.round)
        {
            latest = Some(round);
        }
    }
    let Some(round) = latest else { return Ok(None) };
    let mut approved = run
        .deliveries_to(parallel::JOIN, parallel::ITEM_RESULT)
        .cloned()
        .collect::<Vec<_>>();
    reinforcement::guard_deadline(&round, &mut approved);
    let prepared = json!({ "plan": round.plan, "lookup_job": round.lookup_job });
    let mut result = parallel::deadline(prepared, approved)?;
    if let Some(trace) = &mut result.plan {
        let job = &round.plan.job;
        trace["path"] = presentation::path_trace(job, &run.plan().revision);
        trace["presentation"] = json!({
            "status": "deadline", "round": round.round,
            "evidenceBytes": result.answer.context.len(), "addedBytes": 0
        });
        if job.request.mode(&job.settings.config) == Mode::Reevaluate {
            trace["rounds"] = json!(round.history);
            trace["evaluation"] = json!({"stop":"deadline", "coverage":result.answer.coverage});
        }
    }
    Ok(Some(result))
}

fn route_output(group: &str, value: &Value) -> Result<Output> {
    let (routed, searches): (Routed, Vec<SearchJob>) = decode(value)?;
    let query = routed.work.query.clone();
    let mut deliveries = vec![delivery(VERIFY, ROUTED, group.into(), encode(routed)?)];
    for search in searches {
        let search_group = format!("{group}/s{}", search.index);
        let procedure = ProcedureJob {
            index: search.index,
            researcher: search.researcher,
            query: query.clone(),
            local_job: search.local_job.clone(),
            item: search.item.clone(),
        };
        let (node, kind) = if search.vector_capable {
            (PREPARE_SEARCH, SEARCH_JOB)
        } else {
            (SEARCH, SEARCH_READY)
        };
        let needs_procedure = search.needs_procedure;
        deliveries.push(delivery(node, kind, search_group.clone(), encode(search)?));
        if needs_procedure {
            deliveries.push(delivery(
                PROCEDURE,
                PROCEDURE_JOB,
                search_group,
                encode(procedure)?,
            ));
        }
    }
    Ok(Output::Emit(deliveries))
}

fn search_step_output(group: &str, value: &Value) -> Result<Output> {
    let delivery = match decode::<SearchStep>(value)? {
        SearchStep::Ready { search, group } => {
            delivery(SEARCH, SEARCH_READY, group, encode(search)?)
        }
        SearchStep::Need(need) => {
            delivery(EMBED, EMBEDDING_NEEDED, need.key.key.clone(), encode(need)?)
        }
        SearchStep::Resolved(result) => {
            delivery(EMBED, EMBEDDING_RESOLVED, group.into(), encode(result)?)
        }
    };
    Ok(Output::Emit(vec![delivery]))
}

fn search_output(group: &str, value: &Value) -> Result<Output> {
    let (report, has_material, needs_procedure): (SearchReport, bool, bool) = decode(value)?;
    let (item_attempt, _) = group
        .rsplit_once('/')
        .ok_or_else(|| Error::Invalid("Search group has no attempt".into()))?;
    let next = if needs_procedure {
        delivery(
            PROCEDURE,
            PROCEDURE_READY,
            group.into(),
            json!(has_material),
        )
    } else {
        let skipped = ProcedureReport {
            index: report.index,
            researcher: report.researcher,
            procedures: vec![],
            routing: vec![],
            calls: vec![],
        };
        delivery(SETTLE, CHOSEN, item_attempt.into(), encode(skipped)?)
    };
    Ok(Output::Emit(vec![
        delivery(VERIFY, SEARCHED, item_attempt.into(), encode(report)?),
        next,
    ]))
}

fn emit_item_step(value: &Value) -> Result<Output> {
    match decode::<ItemStep>(value)? {
        ItemStep::Research(work) => {
            let group = format!(
                "{}/a{}",
                parallel::item_group(&work.task.parent_group, &work.task.item.id),
                work.attempt
            );
            Ok(Output::Emit(vec![delivery(
                ROUTE,
                WORK,
                group,
                encode(work)?,
            )]))
        }
        ItemStep::Complete(done) => {
            let group = parallel::item_group(&done.parent_group, &done.result.id);
            Ok(Output::Emit(vec![delivery(
                parallel::ITEM,
                COMPLETED,
                group,
                encode(done)?,
            )]))
        }
        ItemStep::Assess { work, parents } => {
            let group = parallel::item_group(&work.task.parent_group, &work.task.item.id);
            Ok(Output::Emit(vec![delivery(
                GAP,
                GAP_JOB,
                group,
                encode((work, parents))?,
            )]))
        }
    }
}

fn completed(task: Task, result: CitedItemResult) -> Completed {
    Completed {
        result,
        children: task.children,
        parent_group: task.parent_group,
    }
}

fn ordered<T: serde::de::DeserializeOwned>(
    inputs: &[Message],
    kind: &str,
    index: impl Fn(&T) -> usize,
) -> Result<Vec<T>> {
    let mut values = inputs
        .iter()
        .filter(|message| message.kind == kind)
        .map(|message| decode(&message.value))
        .collect::<Result<Vec<T>>>()?;
    values.sort_by_key(index);
    Ok(values)
}

async fn load_job(store: &dyn Store, activation: &Activation, local: Option<&Job>) -> Result<Job> {
    match local {
        Some(job) => Ok(job.clone()),
        None => store
            .cited_job(&activation.project, &activation.run)
            .await
            .map_err(app_error)?
            .ok_or_else(|| Error::Executor("Pinned context job is unavailable".into())),
    }
}

async fn models(
    store: &dyn Store,
    activation: &Activation,
    job: &Job,
    item: &str,
) -> Result<Models> {
    let artifacts = store
        .run_artifacts(&activation.project, &activation.run)
        .map_err(app_error)?;
    Ok(super::run_models(
        store,
        &activation.project,
        &activation.run,
        &job.settings.config.ai,
    )
    .await
    .map_err(app_error)?
    .at_node(format!("item:{item}"))
    .with_artifacts(artifacts))
}

fn researcher(job: &Job, id: i32) -> Result<&super::Researcher> {
    job.settings
        .config
        .researchers
        .iter()
        .find(|researcher| researcher.id == id)
        .ok_or_else(|| Error::Invalid("Unknown researcher in context work".into()))
}

fn app_error(error: AppError) -> Error {
    match error {
        AppError::Unavailable(message) => Error::Retryable(message),
        other => Error::Executor(other.to_string()),
    }
}

#[cfg(test)]
mod tests;
