use super::{
    model::fill, Config, Models, OnError, Procedure, Researcher, ResearcherKind, Split,
    SplitMethod, Stage, Step,
};
use crate::domain::AppError;
use futures_util::{stream::FuturesOrdered, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
pub(super) struct Selection {
    pub id: i32,
    pub queries: Vec<String>,
}

struct Candidate<'a> {
    id: i32,
    name: &'a str,
    description: &'a str,
    keywords: &'a [String],
    researcher: Option<&'a Researcher>,
}

pub(super) async fn researchers(
    config: &Config,
    models: &Models,
    query: &str,
    unready: &BTreeSet<i32>,
) -> (Vec<Selection>, Vec<Value>) {
    let (_, selections, trace) = researchers_with_parts(config, models, query, unready).await;
    (selections, trace)
}

pub(super) async fn researchers_with_parts(
    config: &Config,
    models: &Models,
    query: &str,
    unready: &BTreeSet<i32>,
) -> (Vec<String>, Vec<Selection>, Vec<Value>) {
    let mut selected: Vec<Selection> = Vec::new();
    let mut trace = Vec::new();
    let pieces = split(&config.routing.split, &models.stage("split"), query).await;
    let queries = std::iter::once((query, false)).chain(pieces.iter().map(|s| (s.as_str(), true)));
    let all: Vec<_> = config
        .researchers
        .iter()
        .filter(|r| r.enabled && !unready.contains(&r.id))
        .collect();
    for (term, part) in queries {
        let cap = part.then(|| config.routing.split.part_top_k.clamp(1, 20));
        let mut lanes = Vec::new();
        for group in &config.groups {
            let Some(router) = config.routers.iter().find(|r| r.id == group.router_id) else {
                continue;
            };
            let candidates: Vec<_> = all
                .iter()
                .filter(|r| r.group_id == group.id && r.router.is_none())
                .map(|r| researcher(r))
                .collect();
            if candidates.is_empty()
                && group.id != config.groups.first().map_or(1, |group| group.id)
            {
                continue;
            }
            lanes.push((
                &router.stage,
                candidates,
                json!({"kind":"group","groupId":group.id,"group":group.name,"router":router.name}),
            ));
        }
        for candidate in &all {
            let Some(router) = &candidate.router else {
                continue;
            };
            lanes.push((
                router,
                vec![researcher(candidate)],
                json!({"kind":"individual","researcher":candidate.name}),
            ));
        }
        for batch in lanes.chunks(6) {
            let mut routing = FuturesOrdered::new();
            for (stage, candidates, entry) in batch {
                let mut entry = entry.clone();
                let lane = entry["group"]
                    .as_str()
                    .or_else(|| entry["researcher"].as_str())
                    .unwrap_or_default();
                let models = models.stage("researcher-routing").router(lane);
                routing.push_back(async move {
                    let (ids, steps) = pipeline(stage, candidates, term, &models, cap, false).await;
                    entry["query"] = json!(term);
                    entry["selected"] = json!(names(candidates, &ids));
                    entry["steps"] = json!(steps);
                    (ids, entry)
                });
            }
            while let Some((ids, entry)) = routing.next().await {
                trace.push(entry);
                add(&mut selected, ids, term);
            }
        }
    }
    (pieces, selected, trace)
}

fn researcher(r: &Researcher) -> Candidate<'_> {
    Candidate {
        id: r.id,
        name: &r.name,
        description: &r.description,
        keywords: &r.keywords,
        researcher: Some(r),
    }
}

fn names<'a>(candidates: &[Candidate<'a>], ids: &[i32]) -> Vec<&'a str> {
    candidates
        .iter()
        .filter(|c| ids.contains(&c.id))
        .map(|c| c.name)
        .collect()
}

fn add(out: &mut Vec<Selection>, ids: Vec<i32>, query: &str) {
    for id in ids {
        if let Some(existing) = out.iter_mut().find(|selection| selection.id == id) {
            if !existing.queries.iter().any(|term| term == query) {
                existing.queries.push(query.into());
            }
        } else {
            out.push(Selection {
                id,
                queries: vec![query.into()],
            });
        }
    }
}

pub(super) async fn procedures<'a>(
    config: &'a Config,
    models: &Models,
    researcher: &Researcher,
    query: &str,
    trace: &mut Vec<Value>,
) -> Vec<&'a Procedure> {
    select_procedures(config, models, researcher, query, trace, true).await
}

pub(super) async fn select_procedures<'a>(
    config: &'a Config,
    models: &Models,
    researcher: &Researcher,
    query: &str,
    trace: &mut Vec<Value>,
    use_default: bool,
) -> Vec<&'a Procedure> {
    let linked: Vec<_> = researcher
        .procedure_ids
        .iter()
        .filter_map(|id| config.procedures.iter().find(|p| p.id == *id && p.enabled))
        .collect();
    let stage = config
        .groups
        .iter()
        .find(|g| g.id == researcher.group_id)
        .and_then(|group| {
            config
                .routers
                .iter()
                .find(|r| Some(r.id) == group.procedure_router_id)
        })
        .map_or(&config.routing.procedure, |r| &r.stage);
    let descriptions: Vec<_> = linked
        .iter()
        .map(|p| format!("{} {}", p.steps.join(" "), p.impacts.join(" ")))
        .collect();
    let candidates: Vec<_> = linked
        .iter()
        .zip(&descriptions)
        .filter(|(p, _)| Some(p.id) != researcher.default_procedure_id)
        .map(|(p, description)| Candidate {
            id: p.id,
            name: &p.name,
            description,
            keywords: &p.applies_when,
            researcher: None,
        })
        .collect();
    let (mut ids, steps) = pipeline(stage, &candidates, query, models, None, true).await;
    let fallback = use_default
        && ids.is_empty()
        && linked
            .iter()
            .any(|p| Some(p.id) == researcher.default_procedure_id);
    if fallback {
        ids.extend(researcher.default_procedure_id);
    }
    let selected: Vec<_> = ids
        .into_iter()
        .filter_map(|id| linked.iter().copied().find(|procedure| procedure.id == id))
        .collect();
    trace.push(json!({"kind":"procedure", "query":query, "researcher":researcher.name, "selected":selected.iter().map(|p| &p.name).collect::<Vec<_>>(), "steps":steps, "fallback":fallback}));
    selected
}

async fn pipeline(
    stage: &Stage,
    candidates: &[Candidate<'_>],
    query: &str,
    models: &Models,
    part_cap: Option<usize>,
    procedure: bool,
) -> (Vec<i32>, Vec<Value>) {
    let mut current: Vec<_> = candidates.iter().collect();
    let mut trace = vec![];
    let mut scores = BTreeMap::new();
    for step in &stage.steps {
        if current.is_empty() {
            break;
        }
        let parts = match step {
            Step::Keyword { parts, .. }
            | Step::Embedding { parts, .. }
            | Step::Llm { parts, .. } => *parts,
        };
        if part_cap.is_some() && !parts {
            continue;
        }
        let started = Instant::now();
        let input = current.len();
        let top = step.top_k().clamp(1, 100);
        let mut score_rows = Vec::new();
        let (kind, fallback, result) = match step {
            Step::Keyword { .. } => (
                "keyword",
                OnError::Keyword,
                Ok(keyword(&current, query, top, procedure)),
            ),
            Step::Embedding {
                on_error,
                min_score,
                margin,
                text,
                examples,
                ..
            } => {
                let settings = EmbeddingOptions {
                    profile: text == "embedding-text",
                    examples: *examples,
                };
                let result = embedding(&current, query, models, settings)
                    .await
                    .map(|ranked| {
                        let best = ranked.first().map_or(0.0, |(_, score)| *score);
                        let mut passed = 0;
                        for (rank, (candidate, score)) in ranked.iter().enumerate() {
                            scores.insert(candidate.id, *score);
                            let reason = if *score < *min_score {
                                Some("below-min-score")
                            } else if best - *score > *margin {
                                Some("margin")
                            } else if passed >= top {
                                Some("top-k")
                            } else {
                                passed += 1;
                                None
                            };
                            score_rows.push(json!({"id":candidate.id,"score":score,"rank":rank+1,"reason":reason}));
                        }
                        ranked
                            .into_iter()
                            .filter(|(_, score)| *score >= *min_score && best - *score <= *margin)
                            .take(top)
                            .map(|(c, _)| c)
                            .collect()
                    });
                ("embedding", *on_error, result)
            }
            Step::Llm {
                on_error,
                prompt,
                show_scores,
                allow_none,
                scope,
                ..
            } => {
                let mut lines = vec![];
                for c in &current {
                    let mut line = format!("{} | {} | {}", c.id, c.name, c.description);
                    if *scope {
                        if let Some(profile) = c.researcher.and_then(|r| r.routing.as_ref()) {
                            line.push_str(&format!(
                                " | 범위 {} | 제외 {}",
                                profile.scope, profile.exclude
                            ));
                        }
                    }
                    if *show_scores {
                        if let Some(score) = scores.get(&c.id) {
                            line.push_str(&format!(" | {score:.4}"));
                        }
                    }
                    lines.push(line);
                }
                let template = if prompt.is_empty() {
                    "Select at most {{topK}} relevant candidates. Return their numeric IDs as a JSON array.\n{{query}}\n{{candidates}}"
                } else {
                    prompt
                };
                let prompt = fill(
                    template,
                    &[
                        ("query", query),
                        ("candidates", &lines.join("\n")),
                        ("topK", &top.to_string()),
                    ],
                );
                let result = tokio::time::timeout(
                    Duration::from_secs(40),
                    models.structured::<Vec<i32>>(&prompt, 512),
                )
                .await
                .unwrap_or_else(|_| Err(AppError::Unavailable("LLM routing timed out".into())))
                .and_then(|ids| {
                    if ids.is_empty() && !allow_none {
                        return Ok(current.iter().copied().take(top).collect());
                    }
                    let mut picked = vec![];
                    for id in ids {
                        let item = current.iter().find(|c| c.id == id).ok_or_else(|| {
                            AppError::Unavailable("Router returned an unknown candidate".into())
                        })?;
                        if !picked.iter().any(|c: &&Candidate<'_>| c.id == id) {
                            picked.push(*item);
                        }
                    }
                    picked.truncate(top);
                    Ok(picked)
                });
                ("llm", *on_error, result)
            }
        };
        let mut note = None;
        current = match result {
            Ok(items) => items,
            Err(error) => {
                let policy = match fallback {
                    OnError::Skip => "skip",
                    OnError::Keyword => "keyword",
                    OnError::None => "none",
                };
                let detail: String = error
                    .to_string()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(80)
                    .collect();
                note = Some(format!("failed({detail})->{policy}"));
                match fallback {
                    OnError::Skip => current,
                    OnError::Keyword => keyword(&current, query, top, procedure),
                    OnError::None => vec![],
                }
            }
        };
        trace.push(json!({"type":kind, "input":input, "output":current.len(), "ms":started.elapsed().as_millis(), "note":note,
            "scores":score_rows}));
    }
    let limit = if trace.is_empty() {
        0
    } else {
        part_cap.unwrap_or(current.len())
    };
    (current.iter().take(limit).map(|c| c.id).collect(), trace)
}

fn keyword<'a>(
    candidates: &[&'a Candidate<'a>],
    query: &str,
    top: usize,
    procedure: bool,
) -> Vec<&'a Candidate<'a>> {
    let query = query.to_lowercase();
    let mut ranks = Vec::new();
    let mut unconditional = Vec::new();
    for c in candidates {
        let score = c
            .keywords
            .iter()
            .filter(|word| !word.trim().is_empty() && query.contains(&word.trim().to_lowercase()))
            .count();
        if c.keywords.is_empty()
            && (procedure
                || c.researcher
                    .is_some_and(|r| r.kind == ResearcherKind::Documents))
        {
            unconditional.push(*c);
        }
        if score > 0 {
            ranks.push((*c, score));
        }
    }
    if ranks.is_empty() {
        return unconditional.into_iter().take(top).collect();
    }
    ranks.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
    ranks.into_iter().take(top).map(|(c, _)| c).collect()
}

struct EmbeddingOptions {
    profile: bool,
    examples: bool,
}

async fn embedding<'a>(
    candidates: &[&'a Candidate<'a>],
    query: &str,
    models: &Models,
    options: EmbeddingOptions,
) -> Result<Vec<(&'a Candidate<'a>, f64)>, AppError> {
    let mut inputs = vec![query.to_owned()];
    let mut counts = vec![];
    for c in candidates {
        let profile = c.researcher.and_then(|r| r.routing.as_ref());
        let custom = profile.filter(|p| options.profile && !p.embedding_text.trim().is_empty());
        inputs.push(custom.map_or_else(
            || format!("{}\n{}\n{}", c.name, c.description, c.keywords.join(", ")),
            |p| p.embedding_text.clone(),
        ));
        let start = inputs.len() - 1;
        if let Some(profile) = profile.filter(|_| options.examples) {
            inputs.extend(
                profile
                    .examples
                    .iter()
                    .take(12)
                    .filter(|s| !s.trim().is_empty())
                    .cloned(),
            );
        }
        counts.push(start..inputs.len());
    }
    let vectors = models.embed_cached(&inputs).await?;
    let needle = &vectors[0];
    let mut ranks = Vec::new();
    for (candidate, positions) in candidates.iter().zip(counts) {
        let score = positions
            .filter_map(|i| cosine(needle, &vectors[i]))
            .max_by(f64::total_cmp);
        if let Some(score) = score {
            ranks.push((*candidate, score));
        }
    }
    ranks.sort_by(|left, right| right.1.total_cmp(&left.1));
    Ok(ranks)
}

pub fn cosine(left: &[f64], right: &[f64]) -> Option<f64> {
    if left.len() != right.len() || left.is_empty() {
        return None;
    }
    let (dot, a, b) = left
        .iter()
        .zip(right)
        .fold((0.0, 0.0, 0.0), |(dot, a, b), (x, y)| {
            (dot + x * y, a + x * x, b + y * y)
        });
    Some(if a == 0.0 || b == 0.0 {
        0.0
    } else {
        dot / (a * b).sqrt()
    })
}

async fn split(config: &Split, models: &Models, query: &str) -> Vec<String> {
    let max = config.max_parts.clamp(2, 12);
    if matches!(config.method, SplitMethod::None) {
        return vec![];
    }
    if matches!(config.method, SplitMethod::Llm) {
        let template = if config.prompt.is_empty() {
            "Split the question into at most {{maxParts}} self-contained questions. Return a JSON array of strings.\n{{query}}"
        } else {
            &config.prompt
        };
        let prompt = fill(
            template,
            &[("query", query), ("maxParts", &max.to_string())],
        );
        if let Ok(mut parts) = models.structured::<Vec<String>>(&prompt, 1024).await {
            parts.retain(|p| !p.trim().is_empty());
            return limit_parts(parts, max);
        }
    }
    let min = config.min_chars.clamp(2, 200);
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0;
    let endings = [
        "인지",
        "는지",
        "은지",
        "할지",
        "을지",
        "나요",
        "가요",
        "까요",
        "니까",
        "주고",
        "하고",
        "해줘",
        "알려줘",
        "주세요",
        "세요",
    ];
    for (index, ch) in query.char_indices() {
        let after = index + ch.len_utf8();
        let sentence = ".?!。？！".contains(ch)
            && query[after..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace);
        let clause = ",，".contains(ch)
            && endings
                .iter()
                .any(|word| query[start..index].trim_end().ends_with(word));
        if sentence || clause {
            parts.push(
                query[start..if sentence { after } else { index }]
                    .trim()
                    .into(),
            );
            start = after;
        }
    }
    parts.push(query[start..].trim().into());
    let mut merged: Vec<String> = vec![];
    for part in parts.into_iter().filter(|p| !p.is_empty()) {
        if let Some(last) = merged
            .last_mut()
            .filter(|last| last.chars().count() < min || part.chars().count() < min)
        {
            last.push(' ');
            last.push_str(&part);
        } else {
            merged.push(part);
        }
    }
    limit_parts(merged, max)
}

fn limit_parts(mut parts: Vec<String>, max: usize) -> Vec<String> {
    if parts.len() <= 1 {
        return vec![];
    }
    if parts.len() > max {
        let tail = parts.split_off(max - 1);
        parts.push(tail.join(" "));
    }
    parts
}
