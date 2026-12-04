use super::{
    evidence::{self, CitedItem, CitedItemResult, CitedPlan},
    Job, RunResult, Store,
};
use crate::domain::AppError;
use ruvent_graph::{Activation, Delivery, Error, Inbox, Input, Message, Output, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) const PLAN_BODY: &str = "context-cite-plan.v1";
pub(crate) const CONFIGURED_PLAN_BODY: &str = "context-cite-plan.v2";
pub(crate) const ITEM_BODY: &str = "context-cite-item.v1";
pub(crate) const JOIN_BODY: &str = "context-cite-join.v1";
pub(crate) const ITEM_INPUT: &str = "context-cite-item-input.v1";
pub(crate) const JOIN_INPUT: &str = "context-cite-join-input.v1";
pub(crate) const PLAN_OUTPUT: &str = "context-cite-plan-output.v1";
pub(crate) const ITEM_OUTPUT: &str = "context-cite-item-output.v1";

pub(super) const ITEM: &str = "cite-item";
pub(super) const JOIN: &str = "cite-join";
pub(super) const TASK: &str = "context.cite.task";
pub(super) const PARENT: &str = "context.cite.parent";
pub(super) const PLAN: &str = "context.cite.plan";
pub(crate) const ITEM_RESULT: &str = "context.cite.result";

#[derive(Serialize, Deserialize)]
pub(super) struct Prepared {
    pub plan: CitedPlan,
    pub lookup_job: bool,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Task {
    pub item: CitedItem,
    pub children: Vec<String>,
    pub parent_group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_job: Option<Job>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Completed {
    pub result: CitedItemResult,
    pub children: Vec<String>,
    pub parent_group: String,
}

pub(crate) async fn prepare(store: &dyn Store, activation: &Activation, job: Job) -> Result<Value> {
    let plan = evidence::prepare(store, &activation.project, &activation.run, job)
        .await
        .map_err(executor_error)?;
    encode(Prepared {
        plan,
        lookup_job: store.has_pinned_cited_job(),
    })
}

pub(crate) async fn prepare_configured(store: &dyn Store, activation: &Activation, job: Job) -> Result<Value> {
    let plan = evidence::prepare_with_settings(store, &activation.project, &activation.run, job, true)
        .await.map_err(executor_error)?;
    encode(Prepared { plan, lookup_job: store.has_pinned_cited_job() })
}

pub(crate) fn fan_out(activation: &Activation, value: &Value) -> Result<Output> {
    fan_out_to(&activation.group, value, ITEM)
}

pub(super) fn fan_out_to(group: &str, value: &Value, target: &str) -> Result<Output> {
    let Prepared { plan, lookup_job } = decode(value)?;
    let children = outgoing(&plan.items)?;
    let mut deliveries = Vec::with_capacity(plan.items.len() + 1);
    for (item, children) in plan.items.iter().zip(children) {
        let task = Task {
            item: item.clone(),
            children,
            parent_group: group.into(),
            local_job: (!lookup_job).then(|| plan.job.clone()),
        };
        deliveries.push(delivery(
            target,
            TASK,
            item_group(group, &item.id),
            encode(task)?,
        ));
    }
    deliveries.push(delivery(
        JOIN,
        PLAN,
        group.into(),
        encode(plan)?,
    ));
    Ok(Output::Emit(deliveries))
}

pub(crate) fn item_input(snapshot: &Inbox) -> Result<Input> {
    if snapshot.fired.contains(TASK) {
        return Ok(wait());
    }
    let Some(message) = one(&snapshot.pending, TASK)? else {
        return Ok(wait());
    };
    let ids = read_ids(&message.value["item"]["needs"], |id| id.as_str())?;
    select(snapshot, message, PARENT, &ids)
}

pub(crate) async fn execute(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let Task {
        item,
        children,
        parent_group,
        local_job,
    } = decode(required(inputs, TASK)?)?;
    if activation.group != item_group(&parent_group, &item.id) {
        return Err(Error::Invalid(
            "Citation task group does not match its item".into(),
        ));
    }
    let job = if let Some(job) = local_job {
        job
    } else {
        store
            .cited_job(&activation.project, &activation.run)
            .await
            .map_err(executor_error)?
            .ok_or_else(|| Error::Executor("Pinned citation job is unavailable".into()))?
    };
    let parent_values = items_by_id(inputs, PARENT)?;
    let parents = item
        .needs
        .iter()
        .map(|parent| {
            parent_values
                .get(parent.as_str())
                .ok_or_else(|| {
                    Error::Invalid("Ready citation item is missing a prerequisite".into())
                })
                .and_then(|message| decode(&message.value))
        })
        .collect::<Result<Vec<CitedItemResult>>>()?;
    let result = evidence::execute_item(
        store,
        &activation.project,
        &activation.run,
        &job,
        &item,
        &parents,
    )
    .await
    .map_err(executor_error)?;
    if result.id != item.id {
        return Err(Error::Executor(
            "Citation result does not match its task".into(),
        ));
    }
    encode(Completed {
        result,
        children,
        parent_group,
    })
}

pub(crate) fn item_output(value: &Value) -> Result<Output> {
    item_output_to(value, ITEM)
}

pub(super) fn item_output_to(value: &Value, target: &str) -> Result<Output> {
    let Completed {
        result,
        children,
        parent_group,
    } = decode(value)?;
    let mut deliveries = Vec::with_capacity(children.len() + 1);
    if !children.is_empty() {
        let result = encode(result.for_dependency())?;
        for child in children {
            deliveries.push(delivery(
                target,
                PARENT,
                item_group(&parent_group, &child),
                result.clone(),
            ));
        }
    }
    deliveries.push(delivery(JOIN, ITEM_RESULT, parent_group, encode(result)?));
    Ok(Output::Emit(deliveries))
}

pub(crate) fn join_input(snapshot: &Inbox) -> Result<Input> {
    if snapshot.fired.contains(PLAN) {
        return Ok(wait());
    }
    let Some(message) = one(&snapshot.pending, PLAN)? else {
        return Ok(wait());
    };
    let ids = read_ids(&message.value["items"], |item| item["id"].as_str())?;
    select(snapshot, message, ITEM_RESULT, &ids)
}

pub(crate) fn finish(inputs: &[Message]) -> Result<Value> {
    let plan: CitedPlan = decode(required(inputs, PLAN)?)?;
    let results = items_by_id(inputs, ITEM_RESULT)?;
    let ordered = plan
        .items
        .iter()
        .map(|item| {
            results
                .get(item.id.as_str())
                .ok_or_else(|| Error::Invalid("Ready citation join is missing a result".into()))
                .and_then(|message| decode(&message.value))
        })
        .collect::<Result<Vec<_>>>()?;
    encode(evidence::complete_now(plan, ordered).map_err(executor_error)?)
}

pub(crate) fn deadline(
    prepared_body: Value,
    approved_results: Vec<Value>,
) -> std::result::Result<RunResult, AppError> {
    let Prepared { plan, .. } = decode(&prepared_body).map_err(internal)?;
    let mut approved = BTreeMap::new();
    for value in approved_results {
        let result: CitedItemResult = decode(&value).map_err(internal)?;
        if approved.insert(result.id.clone(), result).is_some() {
            return Err(AppError::Internal(
                "Duplicate approved citation result".into(),
            ));
        }
    }
    let ordered = plan
        .items
        .iter()
        .filter_map(|item| approved.remove(&item.id))
        .collect();
    if !approved.is_empty() {
        return Err(AppError::Internal(
            "Approved result does not belong to the citation plan".into(),
        ));
    }
    evidence::expired(plan, ordered)
}

fn outgoing(items: &[CitedItem]) -> Result<Vec<Vec<String>>> {
    let indexes: BTreeMap<_, _> = items
        .iter()
        .enumerate()
        .map(|(index, item)| (item.id.as_str(), index))
        .collect();
    if indexes.len() != items.len()
        || indexes.keys().any(|id| {
            id.is_empty()
                || id.len() > 80
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
    {
        return Err(Error::Invalid(
            "Citation plan has duplicate or invalid item ids".into(),
        ));
    }
    let mut dependents = vec![Vec::new(); items.len()];
    let mut pending = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let mut parents = BTreeSet::new();
        for need in &item.needs {
            let parent = indexes
                .get(need.as_str())
                .ok_or_else(|| Error::Invalid("Citation item has unknown prerequisite".into()))?;
            if !parents.insert(*parent) {
                return Err(Error::Invalid(
                    "Citation item repeats a prerequisite".into(),
                ));
            }
            dependents[*parent].push(index);
        }
        pending.push(parents.len());
    }
    let mut queue: VecDeque<_> = pending
        .iter()
        .enumerate()
        .filter_map(|(index, &count)| (count == 0).then_some(index))
        .collect();
    let mut visited = 0;
    while let Some(index) = queue.pop_front() {
        visited += 1;
        for &child in &dependents[index] {
            pending[child] -= 1;
            if pending[child] == 0 {
                queue.push_back(child);
            }
        }
    }
    if visited != items.len() {
        return Err(Error::Invalid(
            "Citation plan has a dependency cycle".into(),
        ));
    }
    Ok(dependents
        .into_iter()
        .map(|indexes| {
            indexes
                .into_iter()
                .map(|index| items[index].id.clone())
                .collect()
        })
        .collect())
}

fn read_ids(values: &Value, id: impl Fn(&Value) -> Option<&str>) -> Result<Vec<&str>> {
    values
        .as_array()
        .ok_or_else(|| Error::Invalid("Citation message has no item list".into()))?
        .iter()
        .map(|value| id(value).ok_or_else(|| Error::Invalid("Missing citation item id".into())))
        .collect()
}

fn select(snapshot: &Inbox, first: &Message, result_kind: &str, needs: &[&str]) -> Result<Input> {
    let results = items_by_id(&snapshot.pending, result_kind)?;
    if results.keys().any(|id| !needs.contains(id)) {
        return Err(Error::Invalid(
            "Citation message contains an unexpected item result".into(),
        ));
    }
    let mut take = vec![first.id.clone()];
    for need in needs {
        let Some(message) = results.get(need) else {
            return Ok(wait());
        };
        take.push(message.id.clone());
    }
    Ok(Input::Fire {
        key: first.kind.clone(),
        take,
        read: Vec::new(),
        state: Value::Null,
    })
}

pub(super) fn items_by_id<'a>(inputs: &'a [Message], kind: &str) -> Result<BTreeMap<&'a str, &'a Message>> {
    let mut results = BTreeMap::new();
    for message in inputs.iter().filter(|message| message.kind == kind) {
        let id = message.value["id"]
            .as_str()
            .ok_or_else(|| Error::Invalid(format!("Missing item id in {kind}")))?;
        if results.insert(id, message).is_some() {
            return Err(Error::Invalid(format!(
                "Duplicate citation item id in {kind}"
            )));
        }
    }
    Ok(results)
}

fn one<'a>(inputs: &'a [Message], kind: &str) -> Result<Option<&'a Message>> {
    let mut same_kind = inputs.iter().filter(|message| message.kind == kind);
    let first = same_kind.next();
    if same_kind.next().is_some() {
        return Err(Error::Invalid(format!("Duplicate {kind} message")));
    }
    Ok(first)
}

pub(super) fn required<'a>(inputs: &'a [Message], kind: &str) -> Result<&'a Value> {
    one(inputs, kind)?
        .map(|message| &message.value)
        .ok_or_else(|| Error::Invalid(format!("Missing {kind} message")))
}

fn wait() -> Input {
    Input::Wait { state: Value::Null }
}

pub(super) fn item_group(group: &str, item: &str) -> String {
    format!("{group}/{item}")
}

pub(super) fn delivery(to: &str, kind: &str, group: String, value: Value) -> Delivery {
    Delivery {
        to: to.into(),
        kind: kind.into(),
        group,
        value,
    }
}

pub(super) fn encode(value: impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| Error::Executor(error.to_string()))
}

pub(super) fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    T::deserialize(value).map_err(|error| Error::Invalid(error.to_string()))
}

fn executor_error(error: AppError) -> Error {
    Error::Executor(error.to_string())
}

fn internal(error: Error) -> AppError {
    AppError::Internal(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use ruvent_graph::{Binding, ExecutionStep, Executor, Node, Plan, Preparation, Run, Stage};
    use serde_json::json;

    struct TestExecutor;

    #[async_trait]
    impl Executor for TestExecutor {
        async fn input(&self, binding: &Binding, snapshot: &Inbox) -> Result<Input> {
            match binding.implementation.as_str() {
                "plan" => Ok(Input::Fire {
                    key: "start".into(),
                    take: snapshot
                        .pending
                        .iter()
                        .map(|message| message.id.clone())
                        .collect(),
                    read: vec![],
                    state: Value::Null,
                }),
                ITEM => item_input(snapshot),
                JOIN => join_input(snapshot),
                _ => unreachable!(),
            }
        }

        async fn body(
            &self,
            binding: &Binding,
            _: &Activation,
            inputs: &[Message],
        ) -> Result<Value> {
            match binding.implementation.as_str() {
                "plan" => Ok(Value::Null),
                ITEM => Ok(json!({"id": required(inputs, TASK)?["item"]["id"]})),
                JOIN => Ok(json!(inputs
                    .iter()
                    .filter(|input| input.kind == ITEM_RESULT)
                    .map(|input| &input.value["id"])
                    .collect::<Vec<_>>())),
                _ => unreachable!(),
            }
        }

        async fn output(
            &self,
            binding: &Binding,
            activation: &Activation,
            result: &Value,
        ) -> Result<Output> {
            let mut next = vec![];
            match binding.implementation.as_str() {
                "plan" => {
                    for (id, needs) in [("fast", vec![]), ("slow", vec![]), ("child", vec!["fast"])]
                    {
                        next.push(delivery(
                            ITEM,
                            TASK,
                            item_group(&activation.group, id),
                            json!({"item":{"id":id,"needs":needs}}),
                        ));
                    }
                    next.push(delivery(
                        JOIN,
                        PLAN,
                        activation.group.clone(),
                        json!({"items":[{"id":"fast"},{"id":"slow"},{"id":"child"}]}),
                    ));
                }
                ITEM => {
                    if result["id"] == "fast" {
                        next.push(delivery(
                            ITEM,
                            PARENT,
                            "request/child".into(),
                            result.clone(),
                        ));
                    }
                    next.push(delivery(
                        JOIN,
                        ITEM_RESULT,
                        "request".into(),
                        result.clone(),
                    ));
                }
                JOIN => return Ok(Output::Stop(result.clone())),
                _ => unreachable!(),
            }
            Ok(Output::Emit(next))
        }
    }

    fn node(name: &str, targets: &[&str]) -> Node {
        let binding = Binding {
            implementation: name.into(),
            config: Value::Null,
        };
        Node {
            input: binding.clone(),
            body: binding.clone(),
            output: binding,
            targets: targets.iter().map(|name| (*name).into()).collect(),
        }
    }

    async fn step(run: &mut Run, node: &str, group: &str, stage: Stage) {
        let mut event = run
            .ready()
            .into_iter()
            .find(|event| event.node == node && event.group == group && event.stage == stage)
            .unwrap();
        for next_step in [Some(ExecutionStep::Execute), Some(ExecutionStep::Result), None] {
            run.accept_delivery(&event).unwrap();
            let Preparation::Work(work) = run.prepare(&event).unwrap() else {
                panic!("ready event was already committed")
            };
            let next = run.commit(work.evaluate(&TestExecutor).await.unwrap()).unwrap();
            if let Some(expected) = next_step {
                let [child] = next.as_slice() else { panic!("expected one execution handoff") };
                assert_eq!(child.step, expected);
                assert_eq!(child.stage, stage);
                event = child.clone();
            }
        }
    }

    async fn complete(run: &mut Run, node: &str, group: &str) {
        for stage in [Stage::Input, Stage::Body, Stage::Output] {
            step(run, node, group, stage).await;
        }
    }

    #[tokio::test]
    async fn child_runs_while_unrelated_item_is_pending_and_join_keeps_plan_order() {
        let plan = Plan {
            project: "test".into(),
            revision: "test-graph".into(),
            entries: ["plan".into()].into(),
            nodes: [
                ("plan".into(), node("plan", &[ITEM, JOIN])),
                (ITEM.into(), node(ITEM, &[ITEM, JOIN])),
                (JOIN.into(), node(JOIN, &[])),
            ]
            .into(),
            max_activations: 5,
        };
        let mut run = Run::new(plan, "test-run".into()).unwrap();
        run.register_input(
            "plan",
            Message {
                id: "start".into(),
                kind: "start".into(),
                group: "request".into(),
                value: Value::Null,
            },
        )
        .unwrap();
        complete(&mut run, "plan", "request").await;
        step(&mut run, ITEM, "request/child", Stage::Input).await;
        assert!(!run
            .ready()
            .iter()
            .any(|event| event.group == "request/child"));
        step(&mut run, ITEM, "request/slow", Stage::Input).await;
        complete(&mut run, ITEM, "request/fast").await;
        complete(&mut run, ITEM, "request/child").await;
        assert!(run
            .ready()
            .iter()
            .any(|event| event.group == "request/slow" && event.stage == Stage::Body));
        for _ in 0..3 {
            step(&mut run, JOIN, "request", Stage::Input).await;
        }
        assert!(!run.ready().iter().any(|event| event.node == JOIN));
        step(&mut run, ITEM, "request/slow", Stage::Body).await;
        step(&mut run, ITEM, "request/slow", Stage::Output).await;
        complete(&mut run, JOIN, "request").await;
        assert_eq!(run.result(), Some(&json!(["fast", "slow", "child"])));
    }
}
