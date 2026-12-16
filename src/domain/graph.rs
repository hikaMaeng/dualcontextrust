use super::{
    context::{self, Need, Passage, Retrieved, Scope},
    project_graph,
    workspace::{self, parallel, workflow},
    Answer, Coverage, Sources, WeakJudge,
};
use async_trait::async_trait;
use ruvent_graph::{
    Action, Activation, Binding, Delivery, Error, Executor, Inbox, Input, InputPolicy, Message, Node, Output, Plan,
    Result,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

const REVISION: &str = "citations-v3";
pub(crate) const WORKSPACE_REVISION: &str = "context-v5";
pub(crate) const PREVIOUS_WORKSPACE_REVISION: &str = "context-v4";
const NEED: &str = "scope.need";
const SCOPE: &str = "scope.result";
const CANDIDATES: &str = "candidates";
const EVIDENCE: &str = "evidence";

fn binding(implementation: &str, config: Value) -> Binding {
    Binding {
        implementation: implementation.into(),
        config,
    }
}

fn node(body: &str, inputs: &[&str], output: &str, targets: &[&str]) -> Node {
    node_with_input(body, required_input(inputs), output, targets)
}

pub(super) fn required_input(inputs: &[&str]) -> Binding {
    let mut required = BTreeMap::new();
    for kind in inputs {
        *required.entry((*kind).into()).or_insert(0) += 1;
    }
    Binding::all_of(InputPolicy { required, ..Default::default() })
        .expect("application nodes specify at least one required input")
}

fn node_with_input(body: &str, input: Binding, output: &str, targets: &[&str]) -> Node {
    Node {
        input,
        body: binding(body, Value::Null),
        output: binding(output, Value::Null),
        targets: targets.iter().map(|target| (*target).into()).collect(),
    }
}

pub(super) fn plan(project: &str, judge_profile: Option<&str>) -> Plan {
    let mut review = node(
        "review-evidence.v1",
        &[CANDIDATES],
        "send-evidence.v1",
        &["pack"],
    );
    review.body.config = json!(judge_profile);
    Plan {
        project: project.into(),
        revision: judge_profile.map_or_else(
            || REVISION.into(),
            |profile| format!("{REVISION}/{profile}"),
        ),
        entries: ["retrieve".into()].into(),
        nodes: BTreeMap::from([
            (
                "retrieve".into(),
                node(
                    "retrieve.v2",
                    &["query"],
                    "fork-retrieval.v1",
                    &["resolve", "review"],
                ),
            ),
            (
                "resolve".into(),
                node("resolve-scope.v1", &[NEED], "send-scope.v1", &["pack"]),
            ),
            ("review".into(), review),
            (
                "pack".into(),
                node("pack-context.v1", &[SCOPE, EVIDENCE], "finish.v1", &[]),
            ),
        ]),
        max_activations: 12,
    }
}

pub(crate) const CITED_PLAN_BODY: &str = parallel::PLAN_BODY;
pub(crate) const CONFIGURED_PLAN_BODY: &str = parallel::CONFIGURED_PLAN_BODY;

pub fn workspace_plan(project: &str) -> Plan {
    let mut nodes = workflow::nodes();
    nodes.insert("route".into(), node(
        "context-cite-route.v1", &["context.request"], workflow::REQUEST_OUTPUT, &["cite-plan", "answer-baseline", "answer-release"],
    ));
    nodes.insert("cite-plan".into(), node(
        parallel::CONFIGURED_PLAN_BODY, &["context.routed"], workflow::PLAN_OUTPUT, &["item-start", "researcher-route", "cite-join"],
    ));
    Plan {
        project: project.into(),
        revision: WORKSPACE_REVISION.into(),
        entries: ["route".into()].into(),
        nodes,
        max_activations: workflow::MAX_ACTIVATIONS,
    }
}

pub(crate) fn deadline_result(
    run: &ruvent_graph::Run,
) -> std::result::Result<Value, super::AppError> {
    let fallback = || Answer {
        context: String::new(),
        coverage: Coverage::None,
        citations: vec![],
        missing: vec!["The run deadline expired before evidence was verified.".into()],
    };
    let workspace_fallback = || {
        let mut result = workspace::RunResult::legacy(fallback());
        result.plan = Some(json!({"stop":"deadline"}));
        serde_json::to_value(result)
    };
    let result = match run.plan().revision.split('/').next() {
        Some(WORKSPACE_REVISION) => {
            if let Some(result) = workflow::deadline(run)? {
                let value = serde_json::to_value(result)
                    .map_err(|error| super::AppError::Internal(error.to_string()))?;
                if project_graph::permits_deadline_release(run.plan(), &value) {
                    return Ok(value);
                }
            }
            workspace_fallback()
        }
        Some("context-v3" | PREVIOUS_WORKSPACE_REVISION) => {
            if let Some(plan) = run.completed_bodies(CITED_PLAN_BODY).next() {
                let results = run
                    .deliveries_to("cite-join", parallel::ITEM_RESULT)
                    .cloned()
                    .collect();
                let partial = parallel::deadline(plan.clone(), results)?;
                let value = serde_json::to_value(partial)
                    .map_err(|error| super::AppError::Internal(error.to_string()))?;
                if project_graph::permits_deadline_release(run.plan(), &value) {
                    return Ok(value);
                }
            }
            workspace_fallback()
        }
        Some("context-v1" | "context-v2") => workspace_fallback(),
        _ => serde_json::to_value(fallback()),
    };
    result.map_err(|error| super::AppError::Internal(error.to_string()))
}

pub struct ContextExecutor {
    sources: Arc<dyn Sources>,
    judge: Option<Arc<WeakJudge>>,
    workspace: Option<Arc<dyn workspace::Store>>,
}

impl ContextExecutor {
    pub fn new(sources: Arc<dyn Sources>) -> Self {
        Self {
            sources,
            judge: None,
            workspace: None,
        }
    }

    pub fn with_judge(sources: Arc<dyn Sources>, judge: Arc<WeakJudge>) -> Self {
        Self {
            sources,
            judge: Some(judge),
            workspace: None,
        }
    }

    pub fn with_workspace(mut self, workspace: Arc<dyn workspace::Store>) -> Self {
        self.workspace = Some(workspace);
        self
    }

    fn workspace(&self) -> Result<&dyn workspace::Store> {
        self.workspace
            .as_deref()
            .ok_or_else(|| Error::Executor("Workspace is unavailable".into()))
    }
}

fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|error| Error::Executor(error.to_string()))
}

fn encode(value: impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| Error::Executor(error.to_string()))
}

fn input<T: DeserializeOwned>(messages: &[Message], kind: &str) -> Result<T> {
    let message = messages
        .iter()
        .find(|message| message.kind == kind)
        .ok_or_else(|| Error::Executor(format!("missing {kind} input")))?;
    decode(&message.value)
}

fn emit(to: &str, kind: &str, group: &str, value: Value) -> Delivery {
    Delivery {
        to: to.into(),
        kind: kind.into(),
        group: group.into(),
        value,
    }
}

#[async_trait]
impl Executor for ContextExecutor {
    async fn input(&self, binding: &Binding, snapshot: &Inbox) -> Result<Input> {
        if let Some(input) = workflow::input(&binding.implementation, snapshot) {
            return input;
        }
        match binding.implementation.as_str() {
            parallel::ITEM_INPUT => return parallel::item_input(snapshot),
            parallel::JOIN_INPUT => return parallel::join_input(snapshot),
            _ => {}
        }
        if binding.implementation != "require-types.v1" {
            return Err(Error::Executor("unknown application input gate".into()));
        }
        let requirements: Vec<String> = decode(&binding.config)?;
        if requirements.is_empty() {
            return Err(Error::Executor("the input gate requires a type".into()));
        }
        let mut take = Vec::with_capacity(requirements.len());
        for kind in requirements {
            let Some(message) = snapshot
                .pending
                .iter()
                .find(|message| message.kind == kind && !take.contains(&message.id))
            else {
                return Ok(Input::Wait { state: Value::Null });
            };
            take.push(message.id.clone());
        }
        let key =
            serde_json::to_string(&take).map_err(|error| Error::Executor(error.to_string()))?;
        Ok(Input::Fire {
            key,
            take,
            read: Vec::new(),
            state: Value::Null,
        })
    }

    async fn body(
        &self,
        binding: &Binding,
        activation: &Activation,
        inputs: &[Message],
    ) -> Result<Value> {
        if project_graph::needs_model(binding) {
            return project_graph::model_body(binding, activation, inputs, self.workspace()?).await;
        }
        if let Some(value) = project_graph::body(binding, inputs)? {
            return Ok(value);
        }
        if workflow::handles(&binding.implementation) {
            return workflow::body(&binding.implementation, self.workspace()?, activation, inputs).await;
        }
        let run = if matches!(
            activation.revision.split('/').next(),
            Some("context-v2" | "context-v3" | PREVIOUS_WORKSPACE_REVISION | WORKSPACE_REVISION)
        ) {
            &activation.run
        } else {
            ""
        };
        match binding.implementation.as_str() {
            "context-cite-route.v1" => input(inputs, "context.request"),
            parallel::PLAN_BODY => {
                let job = input(inputs, "context.routed")?;
                parallel::prepare(self.workspace()?, activation, job).await
            }
            parallel::CONFIGURED_PLAN_BODY => {
                let job = input(inputs, "context.routed")?;
                parallel::prepare_configured(self.workspace()?, activation, job).await
            }
            parallel::ITEM_BODY => parallel::execute(self.workspace()?, activation, inputs).await,
            parallel::JOIN_BODY => parallel::finish(inputs),
            "context-route.v1" => {
                let job = input(inputs, "context.request")?;
                business(workspace::route(self.workspace()?, &activation.project, run, job).await)
            }
            "context-research.v1" => {
                let routed: Value = input(inputs, "context.routed")?;
                if routed.get("context_error").is_some() {
                    return Ok(routed);
                }
                business(
                    workspace::research(
                        self.workspace()?,
                        &activation.project,
                        run,
                        decode(&routed)?,
                    )
                    .await,
                )
            }
            "context-write.v2" => {
                let researched: Value = input(inputs, "context.researched")?;
                if researched.get("context_error").is_some() {
                    return Ok(researched);
                }
                business(
                    workspace::write(
                        self.workspace()?,
                        &activation.project,
                        run,
                        decode(&researched)?,
                    )
                    .await,
                )
            }
            "context-compare.v1" => {
                let written: Value = input(inputs, "context.written")?;
                if written.get("context_error").is_some() {
                    return Ok(written);
                }
                business(
                    workspace::compare(
                        self.workspace()?,
                        &activation.project,
                        run,
                        decode(&written)?,
                    )
                    .await,
                )
            }
            "context-write.v1" => {
                let researched: Value = input(inputs, "context.researched")?;
                if researched.get("context_error").is_some() {
                    return Ok(researched);
                }
                business(
                    workspace::finish(self.workspace()?, &activation.project, decode(&researched)?)
                        .await,
                )
            }
            implementation @ ("retrieve.v1" | "retrieve.v2") => {
                let request: workspace::RunRequest = input(inputs, "query")?;
                let query = request.query;
                let documents = if implementation == "retrieve.v2" {
                    self.sources
                        .snapshot_for(&activation.project, &query.query)
                        .await
                } else {
                    self.sources.snapshot(&activation.project).await
                }
                .map_err(|error| Error::Executor(error.to_string()))?;
                let retrieved = tokio::task::spawn_blocking(move || {
                    context::retrieve_for_source(Need::new(query), &documents, request.source)
                })
                .await
                .map_err(|error| Error::Executor(error.to_string()))?;
                encode(retrieved)
            }
            "resolve-scope.v1" => {
                let (need, scopes) = input(inputs, NEED)?;
                encode(context::scope(need, scopes))
            }
            "review-evidence.v1" => {
                let (need, mut evidence): (Need, Vec<Passage>) = input(inputs, CANDIDATES)?;
                if let Some(profile) = binding.config.as_str() {
                    let judge = self
                        .judge
                        .as_ref()
                        .filter(|judge| judge.profile() == profile)
                        .ok_or_else(|| {
                            Error::Executor("pinned weak model profile is unavailable".into())
                        })?;
                    judge.prioritize(need.query(), &mut evidence).await;
                }
                encode(evidence)
            }
            "pack-context.v1" => {
                let scope: Scope = input(inputs, SCOPE)?;
                let evidence: Vec<Passage> = input(inputs, EVIDENCE)?;
                encode(context::pack(scope, evidence))
            }
            _ => Err(Error::Executor("unknown application body".into())),
        }
    }

    async fn output(
        &self,
        binding: &Binding,
        activation: &Activation,
        result: &Value,
    ) -> Result<Output> {
        if let Some(output) = project_graph::policy_output(binding, activation, result)? {
            return Ok(delivery_actions(output));
        }
        let original = project_graph::original_output(binding)?;
        let name = &original.as_ref().unwrap_or(binding).implementation;
        if let Some(output) = workflow::output(name, activation, result) {
            return project_graph::route_output(binding, activation, delivery_actions(output?))
                .map(delivery_actions);
        }
        let group = &activation.group;
        let output = match original.as_ref().unwrap_or(binding).implementation.as_str() {
            "context-cite-routed.v1" => Ok(Output::Emit(vec![emit(
                "cite-plan",
                "context.routed",
                group,
                result.clone(),
            )])),
            parallel::PLAN_OUTPUT => parallel::fan_out(activation, result),
            parallel::ITEM_OUTPUT => parallel::item_output(result),
            "context-routed.v1" => Ok(Output::Emit(vec![emit(
                "research",
                "context.routed",
                group,
                result.clone(),
            )])),
            "context-researched.v1" => Ok(Output::Emit(vec![emit(
                "write",
                "context.researched",
                group,
                result.clone(),
            )])),
            "context-written.v1" => Ok(Output::Emit(vec![emit(
                "compare",
                "context.written",
                group,
                result.clone(),
            )])),
            "fork-retrieval.v1" => {
                let Retrieved {
                    need,
                    scopes,
                    evidence,
                } = decode(result)?;
                Ok(Output::Emit(vec![
                    emit("resolve", NEED, group, encode((need.clone(), scopes))?),
                    emit("review", CANDIDATES, group, encode((need, evidence))?),
                ]))
            }
            "send-scope.v1" => Ok(Output::Emit(vec![emit(
                "pack",
                SCOPE,
                group,
                result.clone(),
            )])),
            "send-evidence.v1" => Ok(Output::Emit(vec![emit(
                "pack",
                EVIDENCE,
                group,
                result.clone(),
            )])),
            "finish.v1" => Ok(Output::Stop(result.clone())),
            _ => Err(Error::Executor("unknown application output gate".into())),
        }?;
        project_graph::route_output(binding, activation, delivery_actions(output))
            .map(delivery_actions)
    }
}

fn delivery_actions(output: Output) -> Output {
    match output {
        Output::Emit(items) => Output::Actions(items.into_iter().map(Action::from).collect()),
        other => other,
    }
}

fn business<T: Serialize>(value: std::result::Result<T, super::AppError>) -> Result<Value> {
    match value {
        Ok(value) => encode(value),
        Err(error) => Ok(json!({"context_error":error.to_string()})),
    }
}
