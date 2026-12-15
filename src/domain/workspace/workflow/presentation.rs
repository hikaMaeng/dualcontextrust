use super::*;
use crate::domain::workspace;

pub(super) async fn load_output(
    store: &dyn Store,
    activation: &Activation,
    output: Artifact<WriteJob>,
) -> Result<WriteJob> {
    let artifacts = store
        .run_artifacts(&activation.project, &activation.run)
        .map_err(app_error)?;
    output.load(artifacts.as_ref()).await.map_err(app_error)
}

async fn save_output(
    store: &dyn Store,
    activation: &Activation,
    name: &str,
    output: WriteJob,
) -> Result<Artifact<WriteJob>> {
    let artifacts = store
        .run_artifacts(&activation.project, &activation.run)
        .map_err(app_error)?;
    Artifact::save(artifacts.as_ref(), name, output)
        .await
        .map_err(app_error)
}

pub(super) fn path_trace(job: &Job, revision: &str) -> Value {
    json!({
        "name": job.path.as_ref().map_or("default", |p| &p.name),
        "revision": revision, "settingsRevision":job.settings.revision,
        "mode":job.request.mode(&job.settings.config), "gapCheck":job.settings.config.plan.gap_check,
        "writer": job.path.as_ref().map(|p| json!(p.writer)).unwrap_or_else(||json!("project")),
        "writerId":job.selected_writer(),"reasoningEffort":job.settings.config.ai.chat.reasoning_effort,
        "decompose":job.decompose(),"procedure":job.procedure_policy(),"refined":job.path.as_ref().and_then(|p|p.refined),
    })
}

pub(super) async fn ready_context(
    store: &dyn Store,
    activation: &Activation,
    name: &str,
    mut output: WriteJob,
) -> Result<Value> {
    let job = &output.round.plan.job;
    if let Some(plan) = &mut output.written.result.plan {
        plan["path"] = path_trace(job, &activation.revision);
        if name == "context-assembled" {
            plan["presentation"] = json!({"status":"citations","round":output.round.round});
        }
    }
    let writer = (job.verified_prompt().is_some()
        || job.selected_writer().is_some()
        || job.procedure_policy() == Some(true))
        && name == "context-assembled";
    let answer = has_web_answer(job) || job.request.mode(&job.settings.config) == Mode::Reevaluate;
    encode(ContextReady {
        writer,
        answer,
        output: save_output(store, activation, name, output).await?,
    })
}

pub(super) async fn write_context(
    store: &dyn Store,
    activation: &Activation,
    output: Artifact<WriteJob>,
) -> Result<Value> {
    let mut output = load_output(store, activation, output).await?;
    let job = &output.round.plan.job;
    // A graph-local prompt never edits the active project writer or borrows its ID.
    let local = job.verified_prompt().map(|prompt| workspace::Writer {
        id: 0,
        name: "출처 대조와 계산 검산".into(),
        engine: workspace::WriterEngine::Llm,
        mode: workspace::WriterMode::Batch,
        prompt: prompt.to_owned(),
        active: false,
    });
    let writer = local.as_ref().or_else(|| {
        job.selected_writer().and_then(|id| {
            job.settings
                .config
                .writers
                .iter()
                .find(|entry| entry.id == id)
        })
    });
    if local.is_some()
        && (job.settings.config.ai.chat.model.is_empty()
            || job.settings.config.ai.chat.base_url.is_empty())
    {
        return ready_context(store, activation, "context-written", output).await;
    }
    if writer.is_some() || job.procedure_policy() == Some(true) {
        let model = models(store, activation, job, "context")
            .await?
            .stage("writer");
        let cap = output
            .written
            .result
            .budget
            .as_ref()
            .and_then(|value| value["finalCap"].as_u64());
        let result = &mut output.written.result;
        let (note, trace) = workspace::writer::interpret(
            &job.settings.config,
            &model,
            writer,
            &job.request.query.query,
            &result.pairs,
            &result.answer.citations,
            cap,
            job.path.as_ref().and_then(|p| p.refined).unwrap_or(false),
        )
        .await;
        result.writer = trace;
        let separate_procedure = job.procedure_policy() == Some(true)
            && writer.is_some_and(|w| w.engine == workspace::WriterEngine::Llm);
        let directive = if separate_procedure {
            workspace::writer::interpret(
                &job.settings.config,
                &model,
                None,
                &job.request.query.query,
                &result.pairs,
                &result.answer.citations,
                cap,
                job.path.as_ref().and_then(|p| p.refined).unwrap_or(false),
            )
            .await
            .0
        } else {
            String::new()
        };
        let failed = !result.writer.errors.is_empty();
        let note = match (directive.is_empty(), failed || note.is_empty()) {
            (false, false) => format!("{directive}\n\n{note}"),
            (false, true) => directive,
            (true, true) if failed => String::new(),
            _ => note,
        };
        append_interpretation(result, note, cap);
        telemetry::Activity {
            store,
            project: &activation.project,
            run: &activation.run,
        }
        .save(
            &format!("cite-item:writer:{}", output.round.round),
            &json!({"calls": model.take_calls()}),
        )
        .await;
    }
    ready_context(store, activation, "context-written", output).await
}

// Never rewrite a verified span. Any interpretation follows the immutable excerpt block.
fn append_interpretation(result: &mut workspace::RunResult, note: String, cap: Option<u64>) {
    let original = &mut result.answer.context;
    let start = original.len();
    let status = if original.is_empty() {
        "no-evidence"
    } else if !result.writer.errors.is_empty() && note.trim().is_empty() {
        "writer-failed"
    } else if note.trim().is_empty() {
        "no-interpretation"
    } else {
        let combined = format!(
            "{original}\n\n## 해석 참고 (원문 인용과 구분)\n{}",
            note.trim()
        );
        if cap.is_some_and(|max| crate::tokenizer::count(&combined) > max) {
            "output-budget"
        } else {
            *original = combined;
            "included"
        }
    };
    let count = crate::tokenizer::count(original);
    if let Some(plan) = &mut result.plan {
        plan["presentation"]["status"] = json!(status);
        if !result.writer.verification.is_empty() {
            plan["presentation"]["verification"] = json!(&result.writer.verification);
        }
        plan["presentation"]["writerFailed"] = json!(!result.writer.errors.is_empty());
        plan["presentation"]["evidenceBytes"] = json!(start);
        plan["presentation"]["addedBytes"] = json!(original.len() - start);
        plan["evidence"]["contentDigest"] = json!(evidence::digest(original.as_bytes()));
        plan["evidence"]["tokenCount"] = json!(count);
    }
    if let Some(budget) = &mut result.budget {
        budget["tokenCount"] = json!(count);
    }
    if let Some(usage) = &mut result.usage {
        usage["context"]["tokens"] = json!(count);
    }
}

async fn answer_with_path(
    model: &Models,
    job: &Job,
    context: &str,
) -> std::result::Result<String, AppError> {
    let query = &job.request.query.query;
    if let Some(prompt) = job.path.as_ref().and_then(|p| p.answer_prompt.as_ref()) {
        let input = workspace::model::fill(prompt, &[("query", query), ("context", context)]);
        model.chat(&input, 1536).await
    } else {
        model.answer(query, context).await
    }
}

pub(super) async fn draft_answer(
    store: &dyn Store,
    activation: &Activation,
    output: Artifact<WriteJob>,
) -> Result<Value> {
    let loaded = load_output(store, activation, output.clone()).await?;
    let job = &loaded.round.plan.job;
    let mut draft = None;
    let mut after = None;
    let evaluate = job.request.mode(&job.settings.config) == Mode::Reevaluate;
    if evaluate || has_web_answer(job) {
        let model = models(store, activation, job, "answer")
            .await?
            .stage("answer");
        if model.chat_ready() {
            let context = &loaded.written.result.answer.context;
            let started = std::time::Instant::now();
            let answer = answer_with_path(&model, job, context).await;
            draft = answer.as_ref().ok().cloned();
            after = Some(workspace::answer_record(answer, started));
            telemetry::Activity {
                store,
                project: &activation.project,
                run: &activation.run,
            }
            .save(
                &format!("cite-item:draft:{}", loaded.round.round),
                &json!({"calls": model.take_calls()}),
            )
            .await;
        }
    }
    encode(Drafted {
        output,
        draft,
        after,
    })
}

pub(super) async fn retain_context(
    store: &dyn Store,
    activation: &Activation,
    output: WriteJob,
) -> Result<Value> {
    encode(ContextReady {
        writer: false,
        answer: false,
        output: save_output(store, activation, "context-retained", output).await?,
    })
}

pub(super) async fn evaluate_answer(
    store: &dyn Store,
    activation: &Activation,
    draft: Drafted,
) -> Result<Value> {
    let mut output = load_output(store, activation, draft.output).await?;
    output.after = draft.after;
    let job = &output.round.plan.job;
    let mode = job.request.mode(&job.settings.config);
    let cfg = &job.settings.config.plan;
    let mut status = "mode-decompose";
    if let Some(draft) = draft.draft {
        output.written.last_answer = Some(draft.clone());
        if mode == Mode::Reevaluate {
            let model = models(store, activation, job, "evaluation")
                .await?
                .stage("evaluate");
            let max_new = cfg.reevaluate.max_new_items.clamp(1, 8);
            let max_text = max_new.to_string();
            let context = &output.written.result.answer.context;
            let refined = reinforcement::enabled(job);
            let items = json!(output
                .round
                .plan
                .items
                .iter()
                .map(|item| {
                    let mut entry = json!({"id": item.id, "query": item.query});
                    if refined {
                        entry["targetable"] = json!(reinforcement::targetable(&item.id));
                        entry["needs"] = json!(item.needs);
                    }
                    entry
                })
                .collect::<Vec<_>>())
            .to_string();
            let prompt = workspace::model::fill(
                &cfg.prompts.evaluate,
                &[
                    ("query", &job.request.query.query),
                    ("context", context),
                    ("answer", &draft),
                    ("max", &max_text),
                    ("items", &items),
                ],
            );
            let evaluation = model.structured::<Evaluation>(&prompt, 1536).await;
            telemetry::Activity {
                store,
                project: &activation.project,
                run: &activation.run,
            }
            .save(
                &format!("cite-item:evaluate:{}", output.round.round),
                &json!({"calls": model.take_calls()}),
            )
            .await;
            if let Ok(evaluation) = evaluation {
                let pass = evaluation.score >= cfg.reevaluate.pass_score
                    && evaluation.missing.len() <= cfg.reevaluate.max_missing;
                let round_limit = if job.request.source == workspace::RunSource::Web
                    || job.verified_prompt().is_some()
                {
                    cfg.reevaluate.max_rounds.min(5)
                } else if matches!(job.request.query.effort, Effort::Xhigh) {
                    3
                } else {
                    1
                };
                let current = output.round.round;
                let mut supplement = evidence::Reinforcement::default();
                let mut targets = Vec::new();
                if !pass && current < round_limit {
                    let prior = if refined
                        || evaluation.missing.iter().any(|item| !item.needs.is_empty())
                    {
                        let artifacts = store
                            .run_artifacts(&activation.project, &activation.run)
                            .map_err(app_error)?;
                        output
                            .approved
                            .clone()
                            .load(artifacts.as_ref())
                            .await
                            .map_err(app_error)?
                    } else {
                        Vec::new()
                    };
                    if refined {
                        (supplement, targets) = reinforcement::propose(
                            &mut output.round.plan,
                            current + 1,
                            &evaluation.missing,
                            &prior,
                        );
                    } else {
                        supplement = output.round.plan.reinforce(
                            current + 1,
                            evaluation.missing.iter().map(|item| {
                                (
                                    item.name.as_str(),
                                    item.description.as_str(),
                                    item.needs.as_slice(),
                                )
                            }),
                            &prior,
                        );
                    }
                }
                let mut turn = json!({
                    "round": current, "evaluation": evaluation, "pass": pass,
                    "coverage": output.written.result.answer.coverage,
                    "addedItemIds": supplement.added, "skippedItems": supplement.skipped,
                });
                if refined && !targets.is_empty() {
                    let artifacts = store
                        .run_artifacts(&activation.project, &activation.run)
                        .map_err(app_error)?;
                    let before = Artifact::save(
                        artifacts.as_ref(),
                        "before-reinforcement",
                        reinforcement::Prior {
                            written: output.written.clone(),
                            after: output.after.clone(),
                        },
                    )
                    .await
                    .map_err(app_error)?;
                    turn["reinforcement"] = json!({"targets":targets, "status":"pending"});
                    output.round.review = Some(reinforcement::Review { before, targets });
                }
                output.round.history.push(turn);
                if !supplement.added.is_empty() {
                    output.round.round += 1;
                    output.round.pending = supplement.added;
                    output.round.prior_parents = supplement.parents;
                    output.round.previous = Some(output.approved);
                    return encode(EvaluationStep::Reinforce(output.round));
                }
                status = if pass {
                    "passed"
                } else if current >= round_limit {
                    "max-rounds"
                } else {
                    "no-new-items"
                };
            } else {
                status = "evaluation-failed";
            }
        }
    } else if mode == Mode::Reevaluate {
        status = "answer-failed";
    }
    if mode == Mode::Reevaluate {
        if let Some(trace) = output.written.result.plan.as_mut() {
            let coverage = output.written.result.answer.coverage;
            trace["rounds"] = json!(output.round.history);
            trace["evaluation"] = json!({"stop": status, "coverage": coverage});
            if status != "passed" || coverage == crate::domain::Coverage::Ok {
                trace["stop"] = json!(status);
            }
        }
    }
    encode(EvaluationStep::Release(
        save_output(store, activation, "context-evaluated", output).await?,
    ))
}

pub(super) async fn baseline_answer(
    store: &dyn Store,
    activation: &Activation,
    job: Job,
) -> Result<Value> {
    let models = workspace::run_models(
        store,
        &activation.project,
        &activation.run,
        &job.settings.config.ai,
    )
    .await
    .map_err(app_error)?
    .at_node("answer:before")
    .stage("answer");
    let started = std::time::Instant::now();
    let answer = workspace::answer_record(answer_with_path(&models, &job, "").await, started);
    telemetry::Activity {
        store,
        project: &activation.project,
        run: &activation.run,
    }
    .save(
        "before",
        &json!({"answer": answer, "calls": models.take_calls()}),
    )
    .await;
    Ok(answer)
}

pub(super) async fn finish_result(
    store: &dyn Store,
    activation: &Activation,
    output: WriteJob,
    before: &Value,
) -> Result<Value> {
    let mut result = output.written.result;
    if has_web_answer(&output.round.plan.job) {
        result.answers = Some(json!({"before": before, "after": output.after}));
    }
    let activity = telemetry::Activity {
        store,
        project: &activation.project,
        run: &activation.run,
    }
    .current()
    .await;
    if activity.is_object() {
        let pairs = encode(&result.pairs)?;
        result.usage = Some(telemetry::usage(
            &activity,
            Some(&result.answer.context),
            pairs.as_array().map_or(&[], Vec::as_slice),
            &result.routing,
            result.plan.as_ref().unwrap_or(&Value::Null),
        ));
    }
    encode(result)
}
