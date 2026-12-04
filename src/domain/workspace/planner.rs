use super::{
    budget::{Budget, Limits},
    collect,
    model::fill,
    routing,
    telemetry::{self, Activity},
    writer, Config, Coverage, Dedupe, Effort, GapCheck, Mode, Models, Pair, RunRequest, RunSource,
    WriterTrace,
};
use crate::domain::AppError;
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Deserialize)]
pub(super) struct Planned {
    pub context: String,
    pub pairs: Vec<Pair>,
    pub routing: Vec<Value>,
    pub writer: WriterTrace,
    pub trace: Value,
    pub missing: Vec<String>,
    pub coverage: Coverage,
    pub answer: Option<String>,
    #[serde(default)]
    pub budget: Option<Budget>,
    #[serde(skip)]
    pub nodes: BTreeMap<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Draft {
    name: String,
    #[serde(default)]
    description: String,
}

impl Draft {
    fn query(&self) -> String {
        format!("{}: {}", self.name, self.description)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    #[serde(flatten)]
    draft: Draft,
    level: usize,
    top: bool,
    round: usize,
    needs: Vec<String>,
    status: &'static str,
    context: String,
    assessment: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cap: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reinforce: Option<String>,
    #[serde(skip)]
    quotable: String,
}

#[derive(Deserialize)]
struct Analysis {
    items: Vec<Draft>,
}
#[derive(Deserialize)]
struct Prerequisites {
    needs: Vec<Draft>,
}
#[derive(Deserialize)]
struct Assessment {
    facts: Vec<Fact>,
}
#[derive(Serialize, Deserialize)]
struct Fact {
    fact: String,
    source: Option<usize>,
    quote: Option<String>,
    #[serde(default)]
    volatile: bool,
}
#[derive(Serialize, Deserialize)]
struct Evaluation {
    score: u32,
    reason: String,
    missing: Vec<Draft>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct DedupeReply {
    groups: Vec<Vec<usize>>,
    existing: BTreeMap<usize, String>,
}

struct CandidateGroup {
    members: Vec<usize>,
    existing: Option<usize>,
}

struct Seed {
    created: Vec<usize>,
    changed: bool,
}

struct Planner<'a> {
    activity: &'a Activity<'a>,
    request: &'a RunRequest,
    config: &'a Config,
    models: &'a Models,
    items: Vec<Item>,
    steps: Vec<Value>,
    waves: Vec<Vec<String>>,
    pairs: Vec<Pair>,
    routing: Vec<Value>,
    writer: WriterTrace,
    labels: writer::Labels,
    unready: BTreeSet<i32>,
    nodes: BTreeMap<String, Value>,
    budget: Budget,
    pending_tops: usize,
    started: Instant,
    mode: Mode,
    levels: Vec<Value>,
    rounds: Vec<Value>,
}

pub(super) async fn run(
    activity: &Activity<'_>,
    request: &RunRequest,
    config: &Config,
    models: &Models,
    mode: Mode,
) -> Result<Planned, AppError> {
    let unready = activity
        .store
        .unready(activity.project, &config.researchers)
        .await?;
    let re = &config.plan.reevaluate;
    let rounds_cap = if request.source == RunSource::Web {
        re.max_rounds.min(5)
    } else if matches!(request.query.effort, Effort::Xhigh) {
        3
    } else {
        1
    };
    let pending_tops = if mode == Mode::Reevaluate {
        rounds_cap * re.max_new_items
    } else {
        0
    };
    let budget = Budget::new(
        (!activity.run.is_empty())
            .then(|| Limits::new(config.ai.chat.context_tokens))
            .flatten(),
        request.query.size,
    );
    let mut work = Planner {
        activity,
        request,
        config,
        models,
        items: vec![],
        steps: vec![],
        waves: vec![],
        pairs: vec![],
        routing: vec![],
        writer: WriterTrace::default(),
        labels: writer::Labels::default(),
        unready,
        nodes: BTreeMap::new(),
        budget,
        pending_tops,
        started: Instant::now(),
        mode,
        levels: Vec::new(),
        rounds: Vec::new(),
    };
    let query = request.query.query.as_str();
    let limits = &config.plan;
    let cap = limits.max_items.clamp(1, 40);
    let prompt = fill(
        &limits.prompts.analyze,
        &[("query", query), ("max", &cap.to_string())],
    );
    work.progress("analyze", None).await;
    let started = std::time::Instant::now();
    let analysis: Analysis = models
        .at_node("analyze")
        .stage("analyze")
        .structured(&prompt, 2048)
        .await?;
    let initial = drafts(analysis.items, cap);
    work.step(json!({"kind":"analyze","drafts":initial}), 0, started);
    let seeded = work.seed(initial, 0, cap).await;
    work.expand(0, cap, seeded.created).await;
    work.build().await;
    let mut context = work.context(0);
    let mut missing = vec![];
    let mut answer = None;
    let mut stop = if work.items.is_empty() {
        "no-items"
    } else {
        "mode-decompose"
    };
    if mode == Mode::Reevaluate && !work.items.is_empty() {
        for round in 0..=rounds_cap {
            work.progress("answer", Some(format!("{}차 답변", round + 1)))
                .await;
            let started = std::time::Instant::now();
            let context_chars = context.encode_utf16().count();
            let text = match models
                .at_node(format!("answer:{round}"))
                .stage("answer")
                .answer(query, &context)
                .await
            {
                Ok(text) => text,
                Err(err) => {
                    let record = super::answer_record(Err(err), started);
                    work.step(
                        json!({"kind":"answer","chars":0,"error":record["error"]}),
                        round,
                        started,
                    );
                    work.rounds.push(json!({"round":round,"contextChars":context_chars,"answer":record,"evaluation":null,"addedItemIds":[]}));
                    stop = "answer-failed";
                    break;
                }
            };
            let answered = super::answer_record(Ok(text.clone()), started);
            work.step(
                json!({"kind":"answer","chars":text.encode_utf16().count()}),
                round,
                started,
            );
            answer = Some(text.clone());
            let max_new = re.max_new_items.clamp(1, 8);
            let prompt = fill(
                &limits.prompts.evaluate,
                &[
                    ("query", query),
                    ("context", &context),
                    ("answer", &text),
                    ("max", &max_new.to_string()),
                ],
            );
            work.progress("evaluate", Some(format!("{}차 평가", round + 1)))
                .await;
            let started = Instant::now();
            let evaluation = models
                .at_node(format!("evaluate:{round}"))
                .stage("evaluate")
                .structured::<Evaluation>(&prompt, 1536)
                .await;
            let assessment = match evaluation {
                Ok(evaluation) if evaluation.score <= 100 => evaluation,
                other => {
                    let error = other
                        .err()
                        .map_or("Invalid evaluation score".into(), |error| error.to_string());
                    work.step(
                        json!({"kind":"evaluate","score":0,"pass":false,"missing":0,"error":error}),
                        round,
                        started,
                    );
                    work.rounds.push(json!({"round":round,"contextChars":context_chars,"answer":answered,"evaluation":null,"evaluationError":error,"addedItemIds":[]}));
                    stop = "evaluation-failed";
                    break;
                }
            };
            let pass =
                assessment.score >= re.pass_score && assessment.missing.len() <= re.max_missing;
            missing = assessment.missing.iter().map(Draft::query).collect();
            work.step(json!({"kind":"evaluate","score":assessment.score,"pass":pass,"missing":missing.len()}),round,started);
            work.rounds.push(json!({"round":round,"contextChars":context_chars,"answer":answered,"evaluation":assessment,"pass":pass,"addedItemIds":[]}));
            stop = if pass {
                "passed"
            } else if round == rounds_cap {
                "max-rounds"
            } else if missing.is_empty() {
                "no-missing"
            } else {
                "no-new-items"
            };
            if pass || round == rounds_cap || missing.is_empty() {
                break;
            }
            let reinforcement_cap =
                work.items.len() + max_new * (1 + limits.max_needs_per_item.clamp(1, 8));
            work.progress("reinforce", Some(format!("{}차 보강", round + 1)))
                .await;
            let added = work
                .seed(
                    drafts(assessment.missing, max_new),
                    round + 1,
                    reinforcement_cap,
                )
                .await;
            if !added.changed {
                break;
            }
            if let Some(record) = work.rounds.last_mut() {
                record["addedItemIds"] = json!(added
                    .created
                    .iter()
                    .map(|&index| &work.items[index].id)
                    .collect::<Vec<_>>());
            }
            work.pending_tops = rounds_cap.saturating_sub(round + 1) * re.max_new_items;
            work.expand(round + 1, reinforcement_cap, added.created)
                .await;
            work.build().await;
            let combined = work.context(round + 1);
            if combined != context {
                answer = None;
            }
            context = combined;
        }
    }
    let coverage = if context.is_empty() {
        Coverage::None
    } else if mode == Mode::Reevaluate && stop != "passed" {
        Coverage::Partial
    } else {
        Coverage::Ok
    };
    let trace = work.trace(Some(stop));
    Ok(Planned {
        context,
        pairs: work.pairs,
        routing: work.routing,
        writer: work.writer,
        missing,
        coverage,
        answer,
        budget: (!activity.run.is_empty()).then_some(work.budget),
        nodes: work.nodes,
        trace,
    })
}

impl Planner<'_> {
    fn trace(&self, stop: Option<&str>) -> Value {
        json!({"mode":self.mode,"items":self.items,"steps":self.steps,"waves":self.waves,
            "levels":self.levels,"rounds":self.rounds,"stop":stop,"ms":self.started.elapsed().as_millis() as u64})
    }

    fn step(&mut self, mut step: Value, round: usize, started: Instant) {
        step["seq"] = json!(self.steps.len() + 1);
        step["round"] = json!(round);
        step["at"] = json!(self.started.elapsed().as_millis() as u64);
        step["ms"] = json!(started.elapsed().as_millis() as u64);
        self.steps.push(step);
    }

    async fn progress(&self, stage: &str, detail: Option<String>) {
        if self.activity.run.is_empty() {
            return;
        }
        self.activity
            .save(
                "progress",
                &json!({"stage":stage,"detail":detail,"plan":self.trace(None)}),
            )
            .await;
    }

    async fn expand(&mut self, round: usize, cap: usize, mut current: Vec<usize>) {
        let limits = &self.config.plan;
        for level in 2..=limits.max_levels.clamp(1, 6) {
            if current.is_empty() {
                break;
            }
            self.progress("dependencies", Some(format!("{level}단계")))
                .await;
            let known = self
                .items
                .iter()
                .map(|item| format!("{}: {}", item.id, item.draft.query()))
                .collect::<Vec<_>>()
                .join("\n");
            let max = limits.max_needs_per_item.clamp(1, 8);
            let query = self.request.query.query.as_str();
            let asks = current
                .iter()
                .map(|&parent| {
                    let item = &self.items[parent];
                    let prompt = fill(
                        &limits.prompts.prerequisites,
                        &[
                            ("query", query),
                            ("item", &item.draft.query()),
                            ("known", &known),
                            ("max", &max.to_string()),
                        ],
                    );
                    (parent, item.id.clone(), prompt)
                })
                .collect::<Vec<_>>();
            let model = self.models;
            let analyses = stream::iter(asks)
                .map(|(parent, id, prompt)| async move {
                    let started = Instant::now();
                    let result = model
                        .at_node(format!("item:{id}"))
                        .stage("prerequisites")
                        .structured::<Prerequisites>(&prompt, 1024)
                        .await;
                    (parent, id, started, result)
                })
                .buffered(6)
                .collect::<Vec<_>>()
                .await;
            let mut candidates = Vec::new();
            let mut owners = Vec::new();
            let mut failed = Vec::new();
            for (parent, id, started, result) in analyses {
                let (needs, error) = match result {
                    Ok(reply) => (drafts(reply.needs, max), None),
                    Err(error) => (Vec::new(), Some(error.to_string())),
                };
                if let Some(error) = &error {
                    failed.push(json!({"item":id,"error":error}));
                }
                self.step(json!({"kind":"prerequisites","level":level,"item":id,"drafts":needs,"error":error}),round,started);
                owners.extend(std::iter::repeat_n(parent, needs.len()));
                candidates.extend(needs);
            }
            let started = Instant::now();
            let (groups, method) = self.dedupe(&candidates, round, Some(level)).await;
            let mut linked = 0;
            let mut group_log = Vec::new();
            let mut next = Vec::new();
            for group in groups {
                let target = group.existing.or_else(|| {
                    if self.items.len() >= cap {
                        return None;
                    }
                    let target =
                        self.insert(candidates[group.members[0]].clone(), level, false, round);
                    next.push(target);
                    Some(target)
                });
                if let Some(target) = target {
                    let id = self.items[target].id.clone();
                    for &candidate in &group.members {
                        let parent = owners[candidate];
                        if !self.reaches(target, &self.items[parent].id)
                            && !self.items[parent].needs.contains(&id)
                        {
                            self.items[parent].needs.push(id.clone());
                            linked += usize::from(group.existing.is_some());
                        }
                    }
                }
                group_log.push(json!({"members":group.members,"target":target.map(|index|&self.items[index].id),"existing":group.existing.is_some()}));
            }
            if !candidates.is_empty() {
                let summary = candidates
                    .iter()
                    .enumerate()
                    .map(|(i, draft)| json!({"name":draft.name,"owner":self.items[owners[i]].id}))
                    .collect::<Vec<_>>();
                self.step(json!({"kind":"dedupe","level":level,"method":method,"candidates":summary,"groups":group_log}),round,started);
            }
            self.levels.push(json!({"level":level,"analyzed":current.len(),"candidates":candidates.len(),"created":next.len(),"linked":linked,"failed":failed}));
            current = next;
        }
    }

    async fn seed(&mut self, candidates: Vec<Draft>, round: usize, cap: usize) -> Seed {
        let started = Instant::now();
        let (groups, method) = self.dedupe(&candidates, round, None).await;
        let mut created = Vec::new();
        let mut promoted = Vec::new();
        let mut rebuild = Vec::new();
        let mut dropped = 0;
        for group in groups {
            if let Some(index) = group.existing {
                let item = &mut self.items[index];
                let reinforced = round > 0
                    && item.status == "built"
                    && item
                        .assessment
                        .as_ref()
                        .is_some_and(|assessment| assessment["outcome"] == "synthesized");
                let lacking = reinforced || matches!(item.status, "error" | "empty");
                if !item.top {
                    item.top = true;
                    promoted.push(index);
                } else if !lacking {
                    dropped += 1;
                }
                if lacking {
                    item.status = "pending";
                    if reinforced {
                        item.reinforce = Some(candidates[group.members[0]].description.clone());
                    }
                    rebuild.push(index);
                }
            } else if self.items.len() < cap {
                created.push(self.insert(candidates[group.members[0]].clone(), 1, true, round));
            } else {
                dropped += 1;
            }
        }
        let names = |indices: &[usize]| {
            indices
                .iter()
                .map(|&i| self.items[i].id.clone())
                .collect::<Vec<_>>()
        };
        self.step(json!({"kind":"seed","source":if round==0 {"query"} else {"evaluation"},
            "method":method,"candidates":candidates,"created":names(&created),"promoted":names(&promoted),
            "rebuild":names(&rebuild),"dropped":dropped}),round,started);
        let changed = !(created.is_empty() && promoted.is_empty() && rebuild.is_empty());
        Seed { created, changed }
    }

    fn insert(&mut self, draft: Draft, level: usize, top: bool, round: usize) -> usize {
        let index = self.items.len();
        self.items.push(Item {
            id: format!("i{}", index + 1),
            draft,
            level,
            top,
            round,
            needs: Vec::new(),
            status: "pending",
            context: String::new(),
            assessment: None,
            cap: None,
            ms: None,
            reinforce: None,
            quotable: String::new(),
        });
        index
    }

    async fn dedupe(
        &self,
        candidates: &[Draft],
        round: usize,
        level: Option<usize>,
    ) -> (Vec<CandidateGroup>, &'static str) {
        let mut reply = DedupeReply::default();
        let mut method = "name";
        if self.config.plan.dedupe == Dedupe::Llm {
            method = "llm";
            if !candidates.is_empty() {
                let candidate_text = candidates
                    .iter()
                    .enumerate()
                    .map(|(i, draft)| format!("{i}: {}", draft.query()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let existing = self
                    .items
                    .iter()
                    .map(|item| format!("{}: {}", item.id, item.draft.query()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let prompt = fill(
                    &self.config.plan.prompts.dedupe,
                    &[
                        ("query", &self.request.query.query),
                        ("candidates", &candidate_text),
                        ("existing", &existing),
                    ],
                );
                let phase = level.map_or_else(|| "seed".into(), |level| level.to_string());
                match self
                    .models
                    .at_node(format!("dedupe:{round}:{phase}"))
                    .stage("dedupe")
                    .structured(&prompt, 1024)
                    .await
                {
                    Ok(answer) => reply = answer,
                    Err(_) => method = "llm-fallback-name",
                }
            }
        }
        let mut sets = (0..candidates.len()).collect::<Vec<_>>();
        for group in reply.groups {
            let mut group = group.into_iter().filter(|&i| i < candidates.len());
            if let Some(first) = group.next() {
                for next in group {
                    union(&mut sets, first, next);
                }
            }
        }
        let mut first_by_name = BTreeMap::new();
        let mut existing = BTreeMap::new();
        for (index, draft) in candidates.iter().enumerate() {
            let name = key(&draft.name);
            if let Some(&first) = first_by_name.get(&name) {
                union(&mut sets, first, index);
            } else {
                first_by_name.insert(name.clone(), index);
            }
            let matched = reply
                .existing
                .get(&index)
                .and_then(|id| self.items.iter().position(|item| &item.id == id))
                .or_else(|| {
                    self.items
                        .iter()
                        .position(|item| key(&item.draft.name) == name)
                });
            if let Some(index_of_item) = matched {
                existing.insert(index, index_of_item);
            }
        }
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for index in 0..candidates.len() {
            groups.entry(find(&sets, index)).or_default().push(index);
        }
        let groups = groups
            .into_values()
            .map(|members| CandidateGroup {
                existing: members
                    .iter()
                    .find_map(|member| existing.get(member).copied()),
                members,
            })
            .collect();
        (groups, method)
    }

    fn reaches(&self, start: usize, target: &str) -> bool {
        let mut stack = vec![self.items[start].id.as_str()];
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if id == target {
                return true;
            }
            if seen.insert(id) {
                if let Some(item) = self.items.iter().find(|i| i.id == id) {
                    stack.extend(item.needs.iter().map(String::as_str));
                }
            }
        }
        false
    }

    async fn build(&mut self) {
        if let Some(limits) = self.budget.limits {
            let tops = (self.items.iter().filter(|item| item.top).count() + self.pending_tops)
                .max(1) as u64;
            let top_cap = self.budget.size.map_or(limits.root / tops, |size| {
                (size.token_limit().min(limits.root) / tops).saturating_sub(50)
            });
            let mut caps = self
                .items
                .iter()
                .map(|item| {
                    let cap = if item.top {
                        limits.node.min(top_cap)
                    } else {
                        limits.node
                    };
                    (item.id.clone(), cap)
                })
                .collect::<BTreeMap<_, _>>();
            for parent in &self.items {
                let share = limits.share(parent.needs.len());
                for dependency in &parent.needs {
                    if let Some(cap) = caps.get_mut(dependency) {
                        *cap = (*cap).min(share);
                    }
                }
            }
            for item in &mut self.items {
                let cap = 300.max(caps[&item.id]);
                item.cap = Some(cap);
                self.budget.caps.insert(format!("item:{}", item.id), cap);
            }
        }
        loop {
            let ready: Vec<_> = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    item.status == "pending"
                        && !self
                            .items
                            .iter()
                            .any(|p| p.status == "pending" && item.needs.contains(&p.id))
                })
                .map(|(i, _)| i)
                .collect();
            if ready.is_empty() {
                break;
            }
            self.waves
                .push(ready.iter().map(|i| self.items[*i].id.clone()).collect());
            for index in ready {
                self.build_item(index, self.waves.len()).await;
            }
        }
    }

    async fn build_item(&mut self, index: usize, wave: usize) {
        let item = &self.items[index];
        self.progress("build", Some(item.draft.name.clone())).await;
        let started = std::time::Instant::now();
        let node = format!("item:{}", item.id);
        let models = self.models.at_node(node.clone());
        let ask = item.draft.query();
        let max = self.config.plan.max_provided_chars.clamp(100, 20000);
        let share = self
            .budget
            .limits
            .map(|limits| limits.share(item.needs.len()));
        let parents: Vec<_> = item
            .needs
            .iter()
            .filter_map(|id| {
                self.items
                    .iter()
                    .find(|i| &i.id == id && i.status == "built")
            })
            .collect();
        let provided: Vec<_> = parents
            .iter()
            .map(|i| {
                let given = i.context.chars().take(max).collect::<String>();
                (
                    i.draft.name.clone(),
                    share.map_or_else(|| given.clone(), |cap| crate::tokenizer::fit(&given, cap).0),
                )
            })
            .collect();
        let given = parents
            .iter()
            .map(|parent| json!({"item":parent.id,"chars":parent.context.encode_utf16().count()}))
            .collect::<Vec<_>>();
        self.nodes.insert(node.clone(),json!({"key":node,"at":telemetry::now(),"calls":[],"provided":parents.iter().zip(&provided).map(|(parent,(name,text))| json!({
            "item":parent.id,"name":name,"chars":parent.context.encode_utf16().count(),"sent":text.encode_utf16().count(),"text":text
        })).collect::<Vec<_>>() }));
        let mut research = ask.clone();
        let mut outcome = None;
        let gap_check = self.config.plan.gap_check;
        if gap_check != GapCheck::Off {
            let query = &self.request.query.query;
            let quotable = parents
                .iter()
                .zip(&provided)
                .map(|(parent, (_, given))| {
                    let raw = parent.quotable.chars().take(max).collect::<String>();
                    if given.is_empty() {
                        String::new()
                    } else if let Some(cap) = share {
                        crate::tokenizer::fit(&raw, cap).0
                    } else {
                        raw
                    }
                })
                .collect::<Vec<_>>();
            let evidence = parents
                .iter()
                .zip(&quotable)
                .enumerate()
                .map(|(i, (parent, context))| format!("[{i}] {}\n{context}", parent.draft.name))
                .collect::<Vec<_>>()
                .join("\n\n");
            let mut assessment = if let Some(text) = &item.reinforce {
                if !text.is_empty() {
                    research.push_str(&format!("\n더 찾을 것: {text}"));
                }
                assessment("reinforced", Vec::new())
            } else if item.needs.is_empty() {
                assessment("no-needs", Vec::new())
            } else if parents.len() != item.needs.len() || quotable.iter().any(String::is_empty) {
                assessment("need-unbuilt", Vec::new())
            } else {
                let prompt = fill(
                    &self.config.plan.prompts.assess,
                    &[("query", query), ("item", &ask), ("provided", &evidence)],
                );
                match models
                    .stage("assess")
                    .structured::<Assessment>(&prompt, 1024)
                    .await
                {
                    Ok(reply) => judged_facts(reply.facts, &parents, &quotable),
                    Err(_) => assessment("assess-failed", Vec::new()),
                }
            };
            if gap_check == GapCheck::On && assessment["decision"] == "skip" {
                let prompt = fill(
                    &self.config.plan.prompts.synthesize,
                    &[("query", query), ("item", &ask), ("provided", &evidence)],
                );
                if let Ok(mut context) = models.stage("synthesize").chat(&prompt, 2048).await {
                    if let Some(cap) = item.cap {
                        context = self
                            .budget
                            .fit(&models, &node, "output", context, cap, &ask)
                            .await;
                    }
                    if !context.trim().is_empty() {
                        assessment["outcome"] = json!("synthesized");
                        let item = &mut self.items[index];
                        item.context = context;
                        item.quotable = quotable.join("\n\n");
                        item.status = "built";
                        item.ms = Some(started.elapsed().as_millis() as u64);
                        item.assessment = Some(assessment);
                        let round = item.round;
                        let step = json!({"kind":"build","item":item.id,"wave":wave,"status":item.status,"provided":given,
                            "contextChars":item.context.encode_utf16().count(),"assessment":item.assessment});
                        self.step(step, round, started);
                        return;
                    }
                }
                assessment["decision"] = json!("research");
                assessment["reason"] = json!("synthesize-failed");
            }
            if gap_check == GapCheck::On {
                let mut used = 0;
                let facts = assessment["facts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|fact| fact["quoted"] == false)
                    .filter_map(|fact| fact["fact"].as_str())
                    .take_while(|fact| {
                        used += fact.encode_utf16().count();
                        used <= 600
                    })
                    .collect::<Vec<_>>();
                if !facts.is_empty() {
                    research.push_str(&format!("\n더 찾을 것: {}", facts.join(" / ")));
                }
            }
            assessment["outcome"] = json!("researched");
            outcome = Some(assessment);
        }
        let (select, mut trace) =
            routing::researchers(self.config, &models, &research, &self.unready).await;
        let mut pairs = collect(
            self.activity.store,
            self.activity.project,
            self.config,
            &models,
            &ask,
            select,
            &mut trace,
        )
        .await;
        let inputs = self.budget.prepare_pairs(&node, &pairs, provided.len());
        let (mut context, writer) = writer::write(
            self.config,
            &models.stage("writer"),
            self.request.writer_id,
            &ask,
            &inputs,
            &provided,
            &mut self.labels,
            item.cap,
        )
        .await;
        if let Some(cap) = item.cap {
            context = self
                .budget
                .fit(&models, &node, "output", context, cap, &ask)
                .await;
        }
        let item = &mut self.items[index];
        let material = pairs
            .iter()
            .flat_map(|p| &p.materials)
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        item.quotable = material;
        item.status = if item.quotable.is_empty() && provided.is_empty() {
            "empty"
        } else {
            "built"
        };
        item.context = context;
        item.ms = Some(started.elapsed().as_millis() as u64);
        item.assessment = outcome;
        for entry in &mut trace {
            entry["item"] = json!(item.id);
        }
        for pair in &mut pairs {
            pair.item = Some(item.id.clone());
        }
        self.routing.extend(trace);
        self.pairs.extend(pairs);
        self.writer.name = writer.name;
        self.writer.mode = writer.mode;
        self.writer.calls += writer.calls;
        self.writer.errors.extend(writer.errors);
        let round = item.round;
        let step = json!({"kind":"build","item":item.id,"wave":wave,"status":item.status,"provided":given,"contextChars":item.context.encode_utf16().count(),"assessment":item.assessment});
        self.step(step, round, started);
    }

    fn context(&mut self, round: usize) -> String {
        let started = Instant::now();
        let items: Vec<_> = self
            .items
            .iter()
            .filter(|i| i.top && i.status == "built")
            .collect();
        let text = items
            .iter()
            .map(|i| format!("# {}\n\n{}", i.draft.name, i.context))
            .collect::<Vec<_>>()
            .join("\n\n");
        let step = json!({"kind":"assemble","items":items.iter().map(|i| &i.id).collect::<Vec<_>>(),"chars":text.encode_utf16().count()});
        self.step(step, round, started);
        text
    }
}

fn drafts(items: Vec<Draft>, max: usize) -> Vec<Draft> {
    items
        .into_iter()
        .map(|item| Draft {
            name: item.name.trim().chars().take(160).collect(),
            description: item.description.trim().chars().take(1200).collect(),
        })
        .filter(|item| !item.name.is_empty())
        .take(max)
        .collect()
}

fn key(name: &str) -> String {
    name.nfkc()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn find(sets: &[usize], mut index: usize) -> usize {
    while sets[index] != index {
        index = sets[index];
    }
    index
}

fn union(sets: &mut [usize], a: usize, b: usize) {
    let a = find(sets, a);
    let b = find(sets, b);
    sets[a.max(b)] = a.min(b);
}

fn assessment(reason: &str, facts: Vec<Value>) -> Value {
    json!({"decision": if reason=="covered" {"skip"} else {"research"},"reason":reason,"outcome":"pending","facts":facts})
}

fn judged_facts(claims: Vec<Fact>, parents: &[&Item], evidence: &[String]) -> Value {
    if claims.is_empty() {
        return assessment("no-facts", Vec::new());
    }
    let normalize = |text: &str| {
        text.replace("<b>", "")
            .replace("</b>", "")
            .nfkc()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let quotable = evidence
        .iter()
        .map(|text| normalize(text))
        .collect::<Vec<_>>();
    let overflow = claims.len() > 12;
    let facts=claims.into_iter().take(12).map(|fact| {
        let source=fact.source.filter(|&id|id<parents.len());
        let quoted=source.zip(fact.quote.as_deref()).is_some_and(|(source,quote)| {
            let normal=normalize(quote);
            !fact.volatile && fact.fact.encode_utf16().count()<=200 && quote.encode_utf16().count()<=300 &&
                normal.encode_utf16().count()>=12 && quotable[source].contains(&normal)
        });
        json!({"fact":fact.fact.chars().take(200).collect::<String>(),
            "source":source.map(|i|&parents[i].id),"quote":fact.quote.map(|quote|quote.chars().take(300).collect::<String>()),"quoted":quoted})
    }).collect::<Vec<_>>();
    let reason = if overflow {
        "too-many-facts"
    } else if facts.iter().all(|fact| fact["quoted"] == true) {
        "covered"
    } else {
        "gaps"
    };
    assessment(reason, facts)
}
