pub mod artifacts;
mod budget;
pub(crate) mod evidence;
mod model;
pub(crate) mod parallel;
mod planner;
pub mod research_preview;
mod routing;
pub(crate) mod telemetry;
#[cfg(test)]
mod tests;
pub(crate) mod workflow;
mod writer;

use super::{Answer, AppError, Citation, Coverage, Effort, Query};
use async_trait::async_trait;
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub use model::EmbeddingRef;
pub use model::Models;
pub(crate) use model::ANSWER_PROMPT;

#[derive(Clone, Debug)]
pub struct SearchEmbedding {
    pub model: Option<String>,
    pub prefix: String,
    pub needs_text: bool,
}

pub enum Collected {
    Materials(Vec<Material>),
    Waiting(std::time::Duration),
}
pub(crate) use routing::cosine;

pub(crate) fn document_materials(query: &str, documents: &[super::Document]) -> Vec<Material> {
    let request = Query {
        query: query.into(),
        effort: Effort::High,
        size: None,
    };
    let found = super::context::retrieve(super::context::Need::new(request), documents);
    let scope = super::context::scope(found.need, found.scopes);
    super::context::pack(scope, found.evidence)
        .citations
        .into_iter()
        .map(|citation| Material {
            title: citation.title.clone(),
            text: citation.text.clone(),
            origin: citation.origin.clone(),
            score: None,
            citation: Some(citation),
        })
        .collect()
}

pub fn cited_document_materials(query: &str, documents: &[super::Document]) -> Vec<Material> {
    super::context::source_candidates(query, documents)
        .into_iter()
        .map(|(citation, score)| Material {
            title: citation.title.clone(),
            text: citation.text.clone(),
            origin: citation.origin.clone(),
            score: Some(score as f64),
            citation: Some(citation),
        })
        .collect()
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub researchers: Vec<Researcher>,
    pub procedures: Vec<Procedure>,
    pub groups: Vec<Group>,
    pub routers: Vec<Router>,
    pub routing: Routing,
    pub writers: Vec<Writer>,
    pub plan: PlanConfig,
    pub ai: Ai,
}

impl Config {
    pub fn use_workspace(&self) -> bool {
        !self.researchers.is_empty()
    }

    pub fn validate(&self) -> Result<(), AppError> {
        fn ids<T>(items: &[T], id: impl Fn(&T) -> i32) -> Result<BTreeSet<i32>, AppError> {
            let keys: BTreeSet<_> = items.iter().map(id).collect();
            if items.len() > 500 || keys.len() != items.len() || keys.iter().any(|id| *id < 1) {
                return Err(invalid("IDs must be unique positive integers"));
            }
            Ok(keys)
        }
        ids(&self.researchers, |r| r.id)?;
        ids(&self.writers, |w| w.id)?;
        let procedures = ids(&self.procedures, |p| p.id)?;
        let groups = ids(&self.groups, |g| g.id)?;
        let routers = ids(&self.routers, |r| r.id)?;
        if self.writers.iter().filter(|writer| writer.active).count() > 1 {
            return Err(invalid("Only one writer can be active"));
        }
        for group in &self.groups {
            if !routers.contains(&group.router_id)
                || group
                    .procedure_router_id
                    .is_some_and(|id| !routers.contains(&id))
            {
                return Err(invalid("Group refers to an unknown router"));
            }
        }
        for r in &self.researchers {
            if !groups.contains(&r.group_id)
                || r.procedure_ids.iter().any(|id| !procedures.contains(id))
                || r.default_procedure_id
                    .is_some_and(|id| !r.procedure_ids.contains(&id))
            {
                return Err(invalid(
                    "Researcher refers to an unknown group or procedure",
                ));
            }
        }
        for stage in self
            .routers
            .iter()
            .map(|r| &r.stage)
            .chain(self.researchers.iter().filter_map(|r| r.router.as_ref()))
            .chain([&self.routing.procedure])
        {
            if stage.steps.len() > 12
                || stage
                    .steps
                    .iter()
                    .any(|step| !(1..=100).contains(&step.top_k()))
            {
                return Err(invalid(
                    "A router accepts at most 12 steps and topK must be 1–100",
                ));
            }
        }
        model::validate_endpoint(&self.ai.embedding.base_url)?;
        model::validate_endpoint(&self.ai.chat.base_url)?;
        Ok(())
    }
}

fn invalid(message: &str) -> AppError {
    AppError::BadRequest(message.into())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub revision: i64,
    pub config: Config,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Save {
    pub revision: i64,
    pub config: Config,
    pub embedding_key: Option<String>,
    pub chat_key: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Researcher {
    pub id: i32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub enabled: bool,
    #[serde(rename = "type")]
    pub kind: ResearcherKind,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub procedure_ids: Vec<i32>,
    pub default_procedure_id: Option<i32>,
    pub group_id: i32,
    pub router: Option<Stage>,
    pub routing: Option<Profile>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ResearcherKind {
    Documents,
    Pgvector,
    Hybrid,
    Duckduckgo,
    Folder,
    Codebase,
    Crawler,
}

impl ResearcherKind {
    pub(crate) fn uses_embeddings(self) -> bool {
        matches!(self, Self::Pgvector | Self::Hybrid)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub embedding_text: String,
    pub scope: String,
    pub exclude: String,
    pub examples: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Procedure {
    pub id: i32,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub applies_when: Vec<String>,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub impacts: Vec<String>,
    #[serde(default)]
    pub output_format: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: i32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub router_id: i32,
    pub procedure_router_id: Option<i32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Router {
    pub id: i32,
    pub name: String,
    pub stage: Stage,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Routing {
    pub split: Split,
    pub procedure: Stage,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Split {
    pub method: SplitMethod,
    pub max_parts: usize,
    pub min_chars: usize,
    pub part_top_k: usize,
    pub prompt: String,
}

impl Default for Split {
    fn default() -> Self {
        Self {
            method: SplitMethod::Heuristic,
            max_parts: 4,
            min_chars: 12,
            part_top_k: 1,
            prompt: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitMethod {
    None,
    Heuristic,
    Llm,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Stage {
    pub steps: Vec<Step>,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            steps: vec![Step::Keyword {
                top_k: 2,
                parts: true,
            }],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Step {
    Keyword {
        top_k: usize,
        #[serde(default = "yes")]
        parts: bool,
    },
    Embedding {
        top_k: usize,
        #[serde(default)]
        min_score: f64,
        #[serde(default = "wide_margin")]
        margin: f64,
        #[serde(default = "yes")]
        parts: bool,
        #[serde(default)]
        on_error: OnError,
        #[serde(default)]
        text: String,
        #[serde(default)]
        examples: bool,
    },
    Llm {
        top_k: usize,
        #[serde(default = "yes")]
        parts: bool,
        #[serde(default)]
        on_error: OnError,
        #[serde(default)]
        prompt: String,
        #[serde(default)]
        show_scores: bool,
        #[serde(default)]
        allow_none: bool,
        #[serde(default)]
        scope: bool,
    },
}

fn yes() -> bool {
    true
}
fn wide_margin() -> f64 {
    2.0
}

impl Step {
    fn top_k(&self) -> usize {
        match self {
            Self::Keyword { top_k, .. }
            | Self::Embedding { top_k, .. }
            | Self::Llm { top_k, .. } => *top_k,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnError {
    Skip,
    #[default]
    Keyword,
    None,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Writer {
    pub id: i32,
    pub name: String,
    pub engine: WriterEngine,
    pub mode: WriterMode,
    pub prompt: String,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WriterEngine {
    Template,
    Llm,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WriterMode {
    #[default]
    Batch,
    PerPair,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Ai {
    pub embedding: Endpoint,
    pub chat: Endpoint,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Endpoint {
    pub base_url: String,
    pub model: String,
    pub context_tokens: usize,
    pub has_api_key: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanConfig {
    pub mode: Mode,
    pub max_levels: usize,
    pub max_needs_per_item: usize,
    pub max_items: usize,
    pub max_provided_chars: usize,
    pub dedupe: Dedupe,
    pub gap_check: GapCheck,
    pub reevaluate: Reevaluate,
    pub prompts: Prompts,
}

impl Default for PlanConfig {
    fn default() -> Self {
        Self {
            mode: Mode::Classic,
            max_levels: 3,
            max_needs_per_item: 4,
            max_items: 16,
            max_provided_chars: 3000,
            dedupe: Dedupe::Llm,
            gap_check: GapCheck::On,
            reevaluate: Reevaluate::default(),
            prompts: Prompts::default(),
        }
    }
}

impl PlanConfig {
    pub(crate) fn validate_limits(&self) -> Result<(), AppError> {
        for (key, value, min, max) in [
            ("maxLevels", self.max_levels, 1, 6),
            ("maxNeedsPerItem", self.max_needs_per_item, 1, 8),
            ("maxItems", self.max_items, 1, 40),
            ("maxProvidedChars", self.max_provided_chars, 500, 20_000),
            ("reevaluate.maxRounds", self.reevaluate.max_rounds, 0, 5),
            (
                "reevaluate.passScore",
                self.reevaluate.pass_score as usize,
                0,
                100,
            ),
            ("reevaluate.maxMissing", self.reevaluate.max_missing, 0, 40),
            (
                "reevaluate.maxNewItems",
                self.reevaluate.max_new_items,
                1,
                8,
            ),
        ] {
            if !(min..=max).contains(&value) {
                return Err(AppError::BadRequest(format!(
                    "{key} must be between {min} and {max}"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Classic,
    Decompose,
    Reevaluate,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Dedupe {
    #[default]
    Name,
    Llm,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GapCheck {
    #[default]
    Off,
    Shadow,
    On,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reevaluate {
    pub max_rounds: usize,
    pub pass_score: u32,
    pub max_missing: usize,
    pub max_new_items: usize,
}

impl Default for Reevaluate {
    fn default() -> Self {
        Self {
            max_rounds: 2,
            pass_score: 80,
            max_missing: 0,
            max_new_items: 4,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Prompts {
    pub analyze: String,
    pub prerequisites: String,
    pub evaluate: String,
    pub dedupe: String,
    pub assess: String,
    pub synthesize: String,
}

impl Default for Prompts {
    fn default() -> Self {
        let prompts = &plan_defaults()["prompts"];
        let text = |key: &str| {
            prompts[key]
                .as_str()
                .expect("default plan prompt")
                .to_owned()
        };
        Self {
            analyze: text("analyze"),
            prerequisites: text("prerequisites"),
            evaluate: text("evaluate"),
            dedupe: text("dedupe"),
            assess: text("assess"),
            synthesize: text("synthesize"),
        }
    }
}

pub(crate) fn plan_defaults() -> &'static Value {
    static DEFAULTS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(|| {
        serde_json::from_str(include_str!("plan-defaults.json")).expect("checked default plan")
    })
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    #[serde(flatten)]
    pub query: Query,
    pub writer_id: Option<i32>,
    pub mode: Option<Mode>,
    #[serde(default, rename = "plan", skip_serializing_if = "Option::is_none")]
    pub plan_override: Option<PlanOverride>,
    #[serde(default)]
    pub source: RunSource,
}

impl RunRequest {
    pub fn api(query: Query) -> Self {
        Self {
            query,
            writer_id: None,
            mode: None,
            plan_override: None,
            source: RunSource::Api,
        }
    }

    pub(crate) fn mode(&self, config: &Config) -> Mode {
        if let Some(mode) = self.mode {
            return mode;
        }
        if self.source == RunSource::Web {
            return config.plan.mode;
        }
        match self.query.effort {
            Effort::Light => Mode::Classic,
            Effort::Middle => Mode::Decompose,
            Effort::High | Effort::Xhigh => Mode::Reevaluate,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanOverride {
    max_levels: Option<usize>,
    max_needs_per_item: Option<usize>,
    max_items: Option<usize>,
    max_provided_chars: Option<usize>,
    gap_check: Option<GapCheck>,
    reevaluate: Option<ReevaluateOverride>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReevaluateOverride {
    max_rounds: Option<usize>,
    pass_score: Option<u32>,
    max_missing: Option<usize>,
    max_new_items: Option<usize>,
}

impl PlanOverride {
    pub(crate) fn apply(&self, config: &mut PlanConfig) -> Result<(), AppError> {
        config.max_levels = self.max_levels.unwrap_or(config.max_levels);
        config.max_needs_per_item = self.max_needs_per_item.unwrap_or(config.max_needs_per_item);
        config.max_items = self.max_items.unwrap_or(config.max_items);
        config.max_provided_chars = self.max_provided_chars.unwrap_or(config.max_provided_chars);
        config.gap_check = self.gap_check.unwrap_or(config.gap_check);
        if let Some(override_) = &self.reevaluate {
            config.reevaluate.max_rounds =
                override_.max_rounds.unwrap_or(config.reevaluate.max_rounds);
            config.reevaluate.pass_score =
                override_.pass_score.unwrap_or(config.reevaluate.pass_score);
            config.reevaluate.max_missing = override_
                .max_missing
                .unwrap_or(config.reevaluate.max_missing);
            config.reevaluate.max_new_items = override_
                .max_new_items
                .unwrap_or(config.reevaluate.max_new_items);
        }
        config.validate_limits()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunSource {
    #[default]
    Api,
    Web,
    Mcp,
    Integration,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Job {
    pub request: RunRequest,
    pub settings: Settings,
    #[serde(
        default,
        rename = "originalQuery",
        skip_serializing_if = "Option::is_none"
    )]
    pub original_query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<ContextPath>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextPath {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    pub writer: PathWriter,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writer_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decompose: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub procedure: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refined: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap_check: Option<GapCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluate_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    None,
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PathWriter {
    Verified,
    Active,
    Request,
    Citations,
}

impl Job {
    pub(crate) fn decompose(&self) -> bool {
        self.path
            .as_ref()
            .and_then(|p| p.decompose)
            .unwrap_or_else(|| match self.request.mode(&self.settings.config) {
                Mode::Classic => false,
                Mode::Decompose => true,
                Mode::Reevaluate => self.verified_prompt().is_none(),
            })
    }

    pub(crate) fn procedure_policy(&self) -> Option<bool> {
        self.path.as_ref().and_then(|p| p.procedure)
    }

    pub(crate) fn verified_prompt(&self) -> Option<&str> {
        self.path
            .as_ref()
            .filter(|p| p.writer == PathWriter::Verified)
            .and_then(|p| p.writer_prompt.as_deref())
    }

    pub(crate) fn selected_writer(&self) -> Option<i32> {
        let active = || {
            self.settings
                .config
                .writers
                .iter()
                .find(|w| w.active)
                .map(|w| w.id)
        };
        match self.path.as_ref().map(|p| p.writer) {
            Some(PathWriter::Citations | PathWriter::Verified) => None,
            Some(PathWriter::Request) | None => self.request.writer_id,
            Some(PathWriter::Active) => active(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Material {
    pub title: String,
    pub text: String,
    pub origin: Option<String>,
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation: Option<Citation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub researcher_id: i32,
    pub researcher: String,
    pub kind: ResearcherKind,
    pub procedure: Option<String>,
    pub procedure_id: Option<i32>,
    pub materials: Vec<Material>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WriterTrace {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verification: Vec<serde_json::Value>,
    pub name: String,
    pub mode: WriterMode,
    pub calls: usize,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    #[serde(flatten)]
    pub answer: Answer,
    pub pairs: Vec<Pair>,
    pub routing: Vec<Value>,
    pub writer: WriterTrace,
    pub plan: Option<Value>,
    pub answers: Option<Value>,
    pub trimmed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<Value>,
}

impl RunResult {
    pub fn legacy(answer: Answer) -> Self {
        Self {
            answer,
            pairs: vec![],
            routing: vec![],
            writer: WriterTrace::default(),
            plan: None,
            answers: None,
            trimmed: false,
            warnings: vec![],
            usage: None,
            budget: None,
        }
    }
}

#[async_trait]
pub trait Store: Send + Sync {
    fn model_budget(
        &self,
        _project: &str,
    ) -> Option<std::sync::Arc<dyn crate::domain::ModelBudget>> {
        None
    }
    async fn settings(&self, project: &str) -> Result<Settings, AppError>;
    async fn keys(&self, project: &str, ai: &Ai) -> Result<(String, String), AppError>;
    fn run_artifacts(
        &self,
        _project: &str,
        _run: &str,
    ) -> Result<Option<std::sync::Arc<dyn artifacts::RunArtifacts>>, AppError> {
        Ok(None)
    }
    async fn cited_job(&self, _project: &str, _run: &str) -> Result<Option<Job>, AppError> {
        Ok(None)
    }
    fn has_pinned_cited_job(&self) -> bool {
        false
    }
    async fn pin_cited_sources(&self, _project: &str, _job: &mut Job) -> Result<(), AppError> {
        Ok(())
    }
    async fn record_run_activity(
        &self,
        _project: &str,
        _run: &str,
        _phase: &str,
        _activity: &Value,
    ) -> Result<(), AppError> {
        Ok(())
    }
    async fn read_run_activity(&self, _project: &str, _run: &str) -> Result<Value, AppError> {
        Ok(Value::Null)
    }
    async fn unready(
        &self,
        _project: &str,
        _researchers: &[Researcher],
    ) -> Result<BTreeSet<i32>, AppError> {
        Ok(BTreeSet::new())
    }
    async fn unready_cited(
        &self,
        project: &str,
        researchers: &[Researcher],
    ) -> Result<BTreeSet<i32>, AppError> {
        self.unready(project, researchers).await
    }
    async fn collect(
        &self,
        project: &str,
        researcher: &Researcher,
        query: &str,
        models: &Models,
    ) -> Result<Vec<Material>, AppError>;
    async fn collect_cited(
        &self,
        project: &str,
        researcher: &Researcher,
        query: &str,
        models: &Models,
    ) -> Result<Vec<Material>, AppError> {
        self.collect(project, researcher, query, models).await
    }
    async fn collect_cited_vector(
        &self,
        _project: &str,
        _researcher: &Researcher,
        _embedding: &EmbeddingRef,
        _query: Option<&str>,
        _models: &Models,
    ) -> Result<Vec<Material>, AppError> {
        Err(AppError::Internal(
            "This store cannot use a vector-only search".into(),
        ))
    }
    async fn collect_in_graph(
        &self,
        project: &str,
        researcher: &Researcher,
        query: &str,
        models: &Models,
    ) -> Result<Collected, AppError> {
        self.collect_cited(project, researcher, query, models)
            .await
            .map(Collected::Materials)
    }
    async fn search_embedding(
        &self,
        _project: &str,
        _researcher: &Researcher,
    ) -> Result<Option<SearchEmbedding>, AppError> {
        Ok(None)
    }
}

pub async fn models(store: &dyn Store, project: &str, ai: &Ai) -> Result<Models, AppError> {
    let (embedding, chat) = store.keys(project, ai).await?;
    Ok(Models::new(ai.clone(), embedding, chat)?.with_budget(store.model_budget(project)))
}

#[derive(Serialize, Deserialize)]
pub(super) struct Routed {
    job: Job,
    selections: Vec<routing::Selection>,
    trace: Vec<Value>,
}

pub(super) async fn route(
    store: &dyn Store,
    project: &str,
    run: &str,
    job: Job,
) -> Result<Routed, AppError> {
    let mut selections = vec![];
    let mut trace = vec![];
    if job.request.mode(&job.settings.config) == Mode::Classic {
        let models = run_models(store, project, run, &job.settings.config.ai).await?;
        let unready = store
            .unready(project, &job.settings.config.researchers)
            .await?;
        (selections, trace) = routing::researchers(
            &job.settings.config,
            &models,
            &job.request.query.query,
            &unready,
        )
        .await;
        telemetry::Activity {
            store,
            project,
            run,
        }
        .save("route", &json!({"calls":models.take_calls()}))
        .await;
    }
    Ok(Routed {
        job,
        selections,
        trace,
    })
}

#[derive(Serialize, Deserialize)]
pub(super) struct Researched {
    job: Job,
    pairs: Vec<Pair>,
    trace: Vec<Value>,
    planned: Option<planner::Planned>,
}

pub(super) async fn research(
    store: &dyn Store,
    project: &str,
    run: &str,
    input: Routed,
) -> Result<Researched, AppError> {
    let Routed {
        job,
        selections,
        mut trace,
    } = input;
    let config = &job.settings.config;
    let models = run_models(store, project, run, &config.ai).await?;
    let activity = telemetry::Activity {
        store,
        project,
        run,
    };
    let mode = job.request.mode(config);
    let (pairs, planned) = if mode == Mode::Classic {
        (
            collect(
                store,
                project,
                config,
                &models,
                &job.request.query.query,
                selections,
                &mut trace,
            )
            .await,
            None,
        )
    } else {
        let planned = planner::run(&activity, &job.request, config, &models, mode).await;
        if planned.is_err() {
            activity
                .save("research", &json!({"calls":models.take_calls()}))
                .await;
        }
        let planned = planned?;
        (vec![], Some(planned))
    };
    activity
        .save(
            "research",
            &json!({"calls":models.take_calls(),"nodes":planned.as_ref().map(|plan|&plan.nodes)}),
        )
        .await;
    Ok(Researched {
        job,
        pairs,
        trace,
        planned,
    })
}

async fn run_models(
    store: &dyn Store,
    project: &str,
    run: &str,
    ai: &Ai,
) -> Result<Models, AppError> {
    let models = models(store, project, ai).await?;
    Ok(if run.is_empty() {
        models
    } else {
        models.tracked()
    })
}

async fn collect(
    store: &dyn Store,
    project: &str,
    config: &Config,
    models: &Models,
    query: &str,
    selections: Vec<routing::Selection>,
    trace: &mut Vec<Value>,
) -> Vec<Pair> {
    collect_with(
        store, project, config, models, query, selections, trace, false,
    )
    .await
}

async fn collect_with(
    store: &dyn Store,
    project: &str,
    config: &Config,
    models: &Models,
    query: &str,
    selections: Vec<routing::Selection>,
    trace: &mut Vec<Value>,
    cited: bool,
) -> Vec<Pair> {
    let selected = selections.into_iter().filter_map(|item| {
        config
            .researchers
            .iter()
            .find(|r| r.id == item.id)
            .map(|r| (r.clone(), item))
    });
    let work = stream::iter(selected)
        .map(|(researcher, selected)| async move {
            let (materials, error) =
                collect_materials(store, project, models, query, &researcher, &selected, cited)
                    .await;
            let mut routing = Vec::new();
            let procedures = if materials.is_empty() {
                vec![]
            } else {
                let procedure = models
                    .stage("procedure-routing")
                    .researcher(&researcher.name);
                routing::procedures(config, &procedure, &researcher, query, &mut routing).await
            };
            let pairs = research_pairs(&researcher, &procedures, materials, error);
            (pairs, routing)
        })
        .buffered(6);
    futures_util::pin_mut!(work);
    let mut pairs = Vec::new();
    while let Some((received, routing)) = work.next().await {
        pairs.extend(received);
        trace.extend(routing);
    }
    pairs
}

async fn collect_materials(
    store: &dyn Store,
    project: &str,
    models: &Models,
    query: &str,
    researcher: &Researcher,
    selected: &routing::Selection,
    cited: bool,
) -> (Vec<Material>, Option<String>) {
    let collection = models.stage("collect").researcher(&researcher.name);
    let mut materials = Vec::new();
    let mut errors = Vec::new();
    let terms = selected
        .queries
        .iter()
        .find(|term| term.as_str() == query)
        .map_or(selected.queries.as_slice(), std::slice::from_ref);
    for term in terms {
        let found = if cited {
            store
                .collect_cited(project, &researcher, term, &collection)
                .await
        } else {
            store.collect(project, &researcher, term, &collection).await
        };
        match found {
            Ok(found) => {
                for material in found {
                    if !materials
                        .iter()
                        .any(|old: &Material| same_material(old, &material))
                    {
                        materials.push(material);
                    }
                }
            }
            Err(error) => errors.push(error.to_string()),
        }
    }
    materials.truncate(30);
    let error = (materials.is_empty() && !errors.is_empty()).then(|| errors.join(" / "));
    (materials, error)
}

fn same_material(left: &Material, right: &Material) -> bool {
    match (&left.citation, &right.citation) {
        (Some(left), Some(right)) => {
            left.document_id == right.document_id
                && left.revision == right.revision
                && left.start_byte == right.start_byte
                && left.end_byte == right.end_byte
        }
        (None, None) => {
            left.title == right.title && left.text == right.text && left.origin == right.origin
        }
        _ => false,
    }
}

pub(super) fn research_pairs(
    researcher: &Researcher,
    procedures: &[&Procedure],
    materials: Vec<Material>,
    error: Option<String>,
) -> Vec<Pair> {
    let linked: Vec<_> = if procedures.is_empty() {
        vec![None]
    } else {
        procedures.into_iter().map(Some).collect()
    };
    linked
        .into_iter()
        .map(|procedure| Pair {
            researcher_id: researcher.id,
            researcher: researcher.name.clone(),
            kind: researcher.kind,
            procedure: procedure.map(|p| p.name.clone()),
            procedure_id: procedure.map(|p| p.id),
            materials: materials.clone(),
            error: error.clone(),
            item: None,
        })
        .collect()
}

pub(super) async fn finish(
    store: &dyn Store,
    project: &str,
    input: Researched,
) -> Result<RunResult, AppError> {
    let written = write(store, project, "", input).await?;
    compare(store, project, "", written).await
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Written {
    request: RunRequest,
    ai: Ai,
    pub(super) result: RunResult,
    last_answer: Option<String>,
}

pub(super) async fn write(
    store: &dyn Store,
    project: &str,
    run: &str,
    input: Researched,
) -> Result<Written, AppError> {
    let Researched {
        job,
        mut pairs,
        mut trace,
        planned,
    } = input;
    let activity = telemetry::Activity {
        store,
        project,
        run,
    };
    let models = run_models(store, project, run, &job.settings.config.ai).await?;
    let q = &job.request.query.query;
    let mut budget = budget::Budget::new(
        (!run.is_empty())
            .then(|| budget::Limits::new(job.settings.config.ai.chat.context_tokens))
            .flatten(),
        job.request.query.size,
    );
    let (mut context, writer, plan, mut missing, mut coverage, last_answer) =
        if let Some(planned) = planned {
            if let Some(planned_budget) = planned.budget {
                budget = planned_budget;
            }
            pairs = planned.pairs;
            trace = planned.routing;
            (
                planned.context,
                planned.writer,
                Some(planned.trace),
                planned.missing,
                planned.coverage,
                planned.answer,
            )
        } else {
            let prepared = budget.prepare_pairs("classic", &pairs, 0);
            let mut written = writer::write(
                &job.settings.config,
                &models.stage("writer"),
                job.request.writer_id,
                q,
                &prepared,
                &[],
                &mut writer::Labels::default(),
                budget.limits.map(|limits| limits.node),
            )
            .await;
            if let Some(limits) = budget.limits {
                budget.caps.insert("classic".into(), limits.node);
                written.0 = budget
                    .fit(&models, "classic", "output", written.0, limits.node, q)
                    .await;
            }
            let missing = pairs
                .iter()
                .filter(|p| p.materials.is_empty())
                .map(|p| p.researcher.clone())
                .collect();
            let coverage = if pairs.iter().any(|p| !p.materials.is_empty()) {
                Coverage::Ok
            } else {
                Coverage::None
            };
            (written.0, written.1, None, missing, coverage, None)
        };
    missing.sort();
    missing.dedup();
    let mut trimmed = false;
    if let Some(size) = job
        .request
        .query
        .size
        .filter(|_| !context.trim().is_empty())
    {
        if run.is_empty() {
            (context, trimmed) = writer::fit(context, size.max_bytes());
        } else {
            let original = context.clone();
            let target = budget.limits.map_or(size.token_limit(), |limits| {
                size.token_limit().min(limits.root)
            });
            budget.caps.insert("fit".into(), target);
            context = budget
                .fit(&models, "fit", "final", context, target, q)
                .await;
            trimmed = original != context;
            if trimmed {
                budget.original = Some(original);
            }
        }
    }
    if context.trim().is_empty() {
        coverage = Coverage::None;
    }
    let mut citations = vec![];
    for m in pairs.iter().flat_map(|p| &p.materials) {
        if let Some(citation) = &m.citation {
            if !citations.contains(citation) && context.contains(&citation.text) {
                citations.push(citation.clone());
            }
        }
    }
    let warnings = trace
        .iter()
        .filter_map(|entry| entry["steps"].as_array())
        .flatten()
        .filter_map(|step| step["note"].as_str())
        .map(str::to_owned)
        .chain(pairs.iter().filter_map(|pair| {
            pair.error
                .as_deref()
                .map(|error| format!("{}: {error}", pair.researcher))
        }))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let budget =
        serde_json::to_value(budget).map_err(|error| AppError::Internal(error.to_string()))?;
    activity
        .save(
            "write",
            &json!({"calls":models.take_calls(),"budget":budget}),
        )
        .await;
    Ok(Written {
        request: job.request,
        ai: job.settings.config.ai,
        last_answer,
        result: RunResult {
            answer: Answer {
                context,
                coverage,
                citations,
                missing,
            },
            pairs,
            routing: trace,
            writer,
            plan,
            answers: None,
            trimmed,
            warnings,
            usage: None,
            budget: (!run.is_empty()).then_some(budget),
        },
    })
}

pub(super) async fn compare(
    store: &dyn Store,
    project: &str,
    run: &str,
    input: Written,
) -> Result<RunResult, AppError> {
    let Written {
        request,
        ai,
        mut result,
        last_answer,
    } = input;
    let activity = telemetry::Activity {
        store,
        project,
        run,
    };
    if request.source == RunSource::Web && !ai.chat.model.is_empty() {
        let models = run_models(store, project, run, &ai).await?;
        let before = models.at_node("answer:before").stage("answer");
        let after = if run.is_empty() {
            models
        } else {
            models.tracked()
        }
        .at_node("answer:after")
        .stage("answer");
        let q = &request.query.query;
        let (before, after) = tokio::join!(
            async {
                let started = std::time::Instant::now();
                let entry = answer_record(before.answer(q, "").await, started);
                activity
                    .save(
                        "before",
                        &json!({"answer":entry,"calls":before.take_calls()}),
                    )
                    .await;
                entry
            },
            async {
                let started = std::time::Instant::now();
                let entry = answer_record(
                    match last_answer.filter(|_| !result.trimmed) {
                        Some(answer) => Ok(answer),
                        None => after.answer(q, &result.answer.context).await,
                    },
                    started,
                );
                activity
                    .save("after", &json!({"answer":entry,"calls":after.take_calls()}))
                    .await;
                entry
            }
        );
        result.answers = Some(json!({"before":before,"after":after}));
    }
    if !run.is_empty() {
        let activity = activity.current().await;
        let pairs = serde_json::to_value(&result.pairs).unwrap_or_default();
        result.usage = Some(telemetry::usage(
            &activity,
            Some(&result.answer.context),
            pairs.as_array().map_or(&[], Vec::as_slice),
            &result.routing,
            result.plan.as_ref().unwrap_or(&Value::Null),
        ));
    }
    Ok(result)
}

fn answer_record(result: Result<String, AppError>, started: std::time::Instant) -> Value {
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => json!({"text":text, "error":null,"ms":ms}),
        Err(error) => json!({"text":null, "error":error.to_string(),"ms":ms}),
    }
}
