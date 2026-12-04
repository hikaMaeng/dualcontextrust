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

pub(super) async fn ready_context(
    store: &dyn Store,
    activation: &Activation,
    name: &str,
    output: WriteJob,
) -> Result<Value> {
    let job = &output.round.plan.job;
    let writer = output.writer_context.is_none()
        && job.request.writer_id.is_some()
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
    if let Some(writer) = job.request.writer_id {
        let model = models(store, activation, job, "context")
            .await?
            .stage("writer");
        let cap = output
            .written
            .result
            .budget
            .as_ref()
            .and_then(|value| value["finalCap"].as_u64());
        let (mut text, trace) = workspace::writer::write(
            &job.settings.config,
            &model,
            Some(writer),
            &job.request.query.query,
            &output.written.result.pairs,
            &[],
            &mut workspace::writer::Labels::default(),
            cap,
        )
        .await;
        if let Some(cap) = cap {
            text = crate::tokenizer::fit(&text, cap).0;
        }
        if !text.trim().is_empty() {
            output.writer_context = Some(text);
            output.written.result.writer = trace;
        }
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
            let context = loaded
                .writer_context
                .as_deref()
                .unwrap_or(&loaded.written.result.answer.context);
            let started = std::time::Instant::now();
            let answer = model.answer(&job.request.query.query, context).await;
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
            let context = output
                .writer_context
                .as_deref()
                .unwrap_or(&output.written.result.answer.context);
            let prompt = workspace::model::fill(
                &cfg.prompts.evaluate,
                &[
                    ("query", &job.request.query.query),
                    ("context", context),
                    ("answer", &draft),
                    ("max", &max_text),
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
                let round_limit = if job.request.source == workspace::RunSource::Web {
                    cfg.reevaluate.max_rounds.min(5)
                } else if matches!(job.request.query.effort, Effort::Xhigh) {
                    3
                } else {
                    1
                };
                let current = output.round.round;
                let mut added = Vec::new();
                if !pass && current < round_limit {
                    added = output.round.plan.reinforce(
                        current + 1,
                        evaluation
                            .missing
                            .iter()
                            .take(max_new)
                            .map(|item| (item.name.as_str(), item.description.as_str())),
                    );
                }
                output.round.history.push(json!({"round": current, "evaluation": evaluation, "pass": pass, "addedItemIds": added}));
                if !added.is_empty() {
                    output.round.round += 1;
                    output.round.pending = added;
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
            trace["rounds"] = json!(output.round.history);
            trace["stop"] = json!(status);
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
    let answer =
        workspace::answer_record(models.answer(&job.request.query.query, "").await, started);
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
