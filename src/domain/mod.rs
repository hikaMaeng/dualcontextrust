mod context;
pub(crate) mod graph;
mod judge;
pub mod project_graph;
#[cfg(test)]
mod tests;
pub mod workspace;

use async_trait::async_trait;
use ruvent_graph::{Message, Plan};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt, sync::Arc};

pub use graph::{workspace_plan, ContextExecutor};
pub use judge::WeakJudge;

#[derive(Debug)]
pub enum AppError {
    BadRequest(String),
    Conflict(String),
    NotFound(String),
    Unavailable(String),
    Internal(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, writer: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(message)
            | Self::Conflict(message)
            | Self::NotFound(message)
            | Self::Unavailable(message)
            | Self::Internal(message) => writer.write_str(message),
        }
    }
}

impl std::error::Error for AppError {}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Document {
    pub id: String,
    pub revision: String,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub origin: Option<String>,
}

impl Document {
    pub fn validate(&self) -> Result<(), AppError> {
        validate_key(&self.id, 128, "document ID")?;
        validate_key(&self.revision, 128, "document revision")?;
        if self.text.trim().is_empty() || self.text.len() > 262_144 {
            return Err(AppError::BadRequest(
                "document text must contain 1–262144 bytes".into(),
            ));
        }
        if self.title.trim().is_empty() || self.title.len() > 512 {
            return Err(AppError::BadRequest(
                "document title must contain 1–512 bytes".into(),
            ));
        }
        if self
            .origin
            .as_ref()
            .is_some_and(|origin| origin.len() > 2048)
        {
            return Err(AppError::BadRequest(
                "document origin must contain at most 2048 bytes".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    #[default]
    Light,
    Middle,
    High,
    Xhigh,
}

impl Effort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Middle => "middle",
            Self::High => "high",
            Self::Xhigh => "xhigh",
        }
    }

    fn citation_limit(self) -> usize {
        match self {
            Self::Light => 4,
            Self::Middle => 8,
            Self::High => 12,
            Self::Xhigh => 20,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub(crate) fn token_limit(self) -> u64 {
        match self {
            Self::Small => 1500,
            Self::Medium => 4000,
            Self::Large => 12000,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Small => 1800,
            Self::Medium => 4800,
            Self::Large => 12000,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Query {
    pub query: String,
    #[serde(default)]
    pub effort: Effort,
    #[serde(default)]
    pub size: Option<Size>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Coverage {
    Ok,
    Partial,
    None,
}

impl Coverage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Partial => "partial",
            Self::None => "none",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Citation {
    pub document_id: String,
    pub revision: String,
    pub title: String,
    pub origin: Option<String>,
    pub start_byte: usize,
    pub end_byte: usize,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Answer {
    pub context: String,
    pub coverage: Coverage,
    pub citations: Vec<Citation>,
    pub missing: Vec<String>,
}

#[async_trait]
pub trait Sources: Send + Sync {
    async fn put(&self, project: &str, document: Document) -> Result<(), AppError>;
    async fn snapshot(&self, project: &str) -> Result<Vec<Document>, AppError>;
    async fn snapshot_for(&self, project: &str, _query: &str) -> Result<Vec<Document>, AppError> {
        self.snapshot(project).await
    }
}

pub type Progress = Arc<dyn Fn(&str) + Send + Sync>;

#[async_trait]
pub(crate) trait ModelBudget: Send + Sync {
    async fn reserve(
        &self,
        endpoint: &str,
        model: &str,
        tokens: i64,
    ) -> Result<Box<dyn Send>, AppError>;
}

tokio::task_local! {
    pub(crate) static MODEL_BUDGET: Arc<dyn ModelBudget>;
}

pub fn invocation_key(key: &str) -> Result<String, AppError> {
    uuid::Uuid::parse_str(key)
        .map(|id| id.to_string())
        .map_err(|_| AppError::BadRequest("Invocation key must be a UUID".into()))
}

#[async_trait]
pub trait ProjectGraphs: Send + Sync {
    async fn active_plan(&self, project: &str) -> Result<Option<Plan>, AppError>;
}

#[async_trait]
pub trait GraphRunner: Send + Sync {
    async fn run(&self, plan: Plan, entry: &str, message: Message) -> Result<Value, AppError>;
    async fn run_with_progress(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        _progress: Option<Progress>,
    ) -> Result<Value, AppError> {
        self.run(plan, entry, message).await
    }
    async fn run_invocation(
        &self,
        plan: Plan,
        entry: &str,
        message: Message,
        progress: Option<Progress>,
        _invocation: Option<&str>,
    ) -> Result<Value, AppError> {
        self.run_with_progress(plan, entry, message, progress).await
    }
    async fn cancel_invocation(&self, _project: &str, _key: &str) -> Result<(), AppError> {
        Ok(())
    }
    async fn submit(
        &self,
        _plan: Plan,
        _entry: &str,
        _message: Message,
    ) -> Result<String, AppError> {
        Err(AppError::Unavailable(
            "Background runs are unavailable".into(),
        ))
    }
    /// Registers another input on a previously admitted run and returns its stable event ID.
    async fn register_input(
        &self,
        _project: &str,
        _run: &str,
        _entry: &str,
        _message: Message,
    ) -> Result<String, AppError> {
        Err(AppError::Unavailable(
            "Additional run inputs are unavailable".into(),
        ))
    }
}

#[async_trait]
pub trait Application: Send + Sync {
    async fn put(&self, project: &str, document: Document) -> Result<(), AppError>;
    async fn augment(&self, project: &str, query: Query) -> Result<Answer, AppError>;
    async fn context(
        &self,
        project: &str,
        request: workspace::RunRequest,
    ) -> Result<workspace::RunResult, AppError> {
        self.augment(project, request.query)
            .await
            .map(workspace::RunResult::legacy)
    }
    async fn context_with_progress(
        &self,
        project: &str,
        request: workspace::RunRequest,
        _progress: Option<Progress>,
    ) -> Result<workspace::RunResult, AppError> {
        self.context(project, request).await
    }
    async fn context_invocation(
        &self,
        project: &str,
        request: workspace::RunRequest,
        progress: Option<Progress>,
        _invocation: Option<&str>,
    ) -> Result<workspace::RunResult, AppError> {
        self.context_with_progress(project, request, progress).await
    }
    async fn cancel_invocation(&self, _project: &str, _key: &str) -> Result<(), AppError> {
        Ok(())
    }
    async fn start_context(
        &self,
        _project: &str,
        _request: workspace::RunRequest,
    ) -> Result<String, AppError> {
        Err(AppError::Unavailable(
            "Background runs are unavailable".into(),
        ))
    }
}

pub struct Service {
    sources: Arc<dyn Sources>,
    graph: Arc<dyn GraphRunner>,
    judge_profile: Option<String>,
    workspace: Option<Arc<dyn workspace::Store>>,
    plans: Option<Arc<dyn ProjectGraphs>>,
}

impl Service {
    pub fn new(sources: Arc<dyn Sources>, graph: Arc<dyn GraphRunner>) -> Self {
        Self {
            sources,
            graph,
            judge_profile: None,
            workspace: None,
            plans: None,
        }
    }

    pub fn with_judge(
        sources: Arc<dyn Sources>,
        graph: Arc<dyn GraphRunner>,
        judge: &WeakJudge,
    ) -> Self {
        Self {
            sources,
            graph,
            judge_profile: Some(judge.profile().into()),
            workspace: None,
            plans: None,
        }
    }

    pub fn with_workspace(mut self, store: Arc<dyn workspace::Store>) -> Self {
        self.workspace = Some(store);
        self
    }

    pub fn with_project_graphs(mut self, plans: Arc<dyn ProjectGraphs>) -> Self {
        self.plans = Some(plans);
        self
    }

    async fn context_job(
        &self,
        project: &str,
        request: &mut workspace::RunRequest,
        force: bool,
    ) -> Result<Option<(Plan, Message)>, AppError> {
        validate_project(project)?;
        normalize_query(&mut request.query)?;
        let Some(store) = &self.workspace else {
            return if force {
                Err(AppError::Unavailable("Workspace is unavailable".into()))
            } else {
                Ok(None)
            };
        };
        let mut config = store.settings(project).await?;
        if request.source == workspace::RunSource::Integration
            && config.config.researchers.iter().any(|r| {
                r.enabled
                    && !matches!(
                        r.kind,
                        workspace::ResearcherKind::Documents
                            | workspace::ResearcherKind::Pgvector
                            | workspace::ResearcherKind::Hybrid
                    )
            })
        {
            return Err(AppError::BadRequest(
                "Integration queries require local datasets".into(),
            ));
        }
        let published = if let Some(plans) = &self.plans {
            plans.active_plan(project).await?
        } else {
            None
        };
        if published.is_none() && !force && !config.config.use_workspace() {
            return Ok(None);
        }
        if let Some(override_) = &request.plan_override {
            override_.apply(&mut config.config.plan)?;
        }
        if request
            .writer_id
            .is_some_and(|id| !config.config.writers.iter().any(|writer| writer.id == id))
        {
            return Err(AppError::BadRequest("Unknown writer".into()));
        }
        let value = serde_json::to_value(workspace::Job {
            request: request.clone(),
            settings: config,
            path: None,
            original_query: None,
        })
        .map_err(|error| AppError::Internal(error.to_string()))?;
        Ok(Some((
            published.unwrap_or_else(|| graph::workspace_plan(project)),
            Message {
                id: "context".into(),
                kind: "context.request".into(),
                group: "request".into(),
                value,
            },
        )))
    }
}

#[async_trait]
impl Application for Service {
    async fn put(&self, project: &str, document: Document) -> Result<(), AppError> {
        validate_project(project)?;
        document.validate()?;
        self.sources.put(project, document).await
    }

    async fn augment(&self, project: &str, query: Query) -> Result<Answer, AppError> {
        self.context(project, workspace::RunRequest::api(query))
            .await
            .map(|result| result.answer)
    }

    async fn context(
        &self,
        project: &str,
        request: workspace::RunRequest,
    ) -> Result<workspace::RunResult, AppError> {
        self.context_with_progress(project, request, None).await
    }

    async fn context_with_progress(
        &self,
        project: &str,
        request: workspace::RunRequest,
        progress: Option<Progress>,
    ) -> Result<workspace::RunResult, AppError> {
        self.context_invocation(project, request, progress, None)
            .await
    }

    async fn context_invocation(
        &self,
        project: &str,
        mut request: workspace::RunRequest,
        progress: Option<Progress>,
        invocation: Option<&str>,
    ) -> Result<workspace::RunResult, AppError> {
        if let Some((plan, message)) = self.context_job(project, &mut request, false).await? {
            let entry = plan
                .entries
                .first()
                .cloned()
                .ok_or_else(|| AppError::Internal("Graph has no entry".into()))?;
            return decode_workspace(
                self.graph
                    .run_invocation(plan, &entry, message, progress, invocation)
                    .await?,
            );
        }
        if let Some(callback) = progress.as_ref() {
            callback("Retrieving context");
        }
        let value = serde_json::to_value(&request)
            .map_err(|error| AppError::Internal(error.to_string()))?;
        let result = self
            .graph
            .run_invocation(
                graph::plan(project, self.judge_profile.as_deref()),
                "retrieve",
                Message {
                    id: "query".into(),
                    kind: "query".into(),
                    group: "request".into(),
                    value,
                },
                None,
                invocation,
            )
            .await?;
        decode_workspace(result)
    }

    async fn cancel_invocation(&self, project: &str, key: &str) -> Result<(), AppError> {
        validate_project(project)?;
        self.graph.cancel_invocation(project, key).await
    }

    async fn start_context(
        &self,
        project: &str,
        mut request: workspace::RunRequest,
    ) -> Result<String, AppError> {
        let (plan, message) = self
            .context_job(project, &mut request, true)
            .await?
            .ok_or_else(|| AppError::Unavailable("Workspace is unavailable".into()))?;
        let entry = plan
            .entries
            .first()
            .cloned()
            .ok_or_else(|| AppError::Internal("Graph has no entry".into()))?;
        self.graph.submit(plan, &entry, message).await
    }
}

fn decode_workspace(value: Value) -> Result<workspace::RunResult, AppError> {
    if let Some(error) = value.get("context_error").and_then(Value::as_str) {
        return Err(AppError::Unavailable(error.into()));
    }
    if value.get("coverage").is_some() && value.get("pairs").is_none() {
        return serde_json::from_value(value)
            .map(workspace::RunResult::legacy)
            .map_err(|error| AppError::Internal(format!("invalid citation result: {error}")));
    }
    serde_json::from_value(value)
        .map_err(|error| AppError::Internal(format!("invalid context run result: {error}")))
}

fn normalize_query(query: &mut Query) -> Result<(), AppError> {
    query.query = query.query.trim().into();
    if query.query.is_empty() || query.query.len() > 8192 {
        return Err(AppError::BadRequest(
            "query must contain 1–8192 bytes".into(),
        ));
    }
    Ok(())
}

pub fn validate_project(project: &str) -> Result<(), AppError> {
    validate_key(project, 63, "project ID")?;
    if !project.as_bytes()[0].is_ascii_alphanumeric()
        || project.bytes().any(|b| b.is_ascii_uppercase() || b == b'.')
    {
        return Err(AppError::BadRequest("project ID must start with a lowercase letter or number and use lowercase letters, numbers, underscores, or hyphens".into()));
    }
    Ok(())
}

fn validate_key(key: &str, max_bytes: usize, label: &str) -> Result<(), AppError> {
    if key.is_empty()
        || key.len() > max_bytes
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(AppError::BadRequest(format!("invalid {label}")));
    }
    Ok(())
}
