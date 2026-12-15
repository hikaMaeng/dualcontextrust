use super::*;
use crate::domain::workspace;

pub(super) async fn start_item(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let body = required(inputs, parallel::TASK)?;
    let mut task: Task = decode(body)?;
    let job = load_job(store, activation, task.local_job.as_ref()).await?;
    let parents = inputs
        .iter()
        .filter(|message| message.kind == parallel::PARENT)
        .map(|message| decode(&message.value))
        .collect::<Result<Vec<_>>>()?;
    let step = match evidence::search_input(&job, &task.item, &parents) {
        Ok((query, carry)) => {
            if let Some(verification) = body["verificationQuery"].as_str() {
                task.item.query = verification.to_owned();
            }
            let work = Work {
                task,
                query,
                carry,
                attempt: 0,
                previous: None,
            };
            let config = &job.settings.config;
            if job.decompose() && config.plan.gap_check != GapCheck::Off && !parents.is_empty() {
                ItemStep::Assess { work, parents }
            } else {
                ItemStep::Research(work)
            }
        }
        Err(reason) => {
            let mut result = CitedItemResult::empty(&task.item.id);
            result.missing = Some(reason.into());
            ItemStep::Complete(completed(task, result))
        }
    };
    encode(step)
}

pub(super) async fn route_researchers(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let project = &activation.project;
    let work: Work = decode(required(inputs, WORK)?)?;
    let job = load_job(store, activation, work.task.local_job.as_ref()).await?;
    let config = &job.settings.config;
    let models = models(store, activation, &job, &work.task.item.id).await?;
    let unready = store
        .unready_cited(project, &config.researchers)
        .await
        .map_err(app_error)?;
    let (selections, routing) = routing::researchers(config, &models, &work.query, &unready).await;
    let selected = selections
        .into_iter()
        .map(|selection| selection.id)
        .collect::<Vec<_>>();
    let vector = models.ready_embedding(&work.query, None);
    let tasks: Vec<_> = selected
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let vector_capable = config
                .researchers
                .iter()
                .any(|researcher| researcher.id == *id && researcher.kind.uses_embeddings());
            let needs_procedure = job.procedure_policy() != Some(false)
                && config
                    .researchers
                    .iter()
                    .find(|researcher| researcher.id == *id)
                    .is_some_and(|researcher| {
                        config.procedures.iter().any(|procedure| {
                            procedure.enabled && researcher.procedure_ids.contains(&procedure.id)
                        })
                    });
            SearchJob {
                index,
                researcher: *id,
                input: SearchInput::Text(work.query.clone()),
                known_embedding: vector.clone(),
                vector_capable,
                needs_procedure,
                local_job: work.task.local_job.clone(),
                item: work.task.item.id.clone(),
            }
        })
        .collect();
    let calls = models.take_calls();
    encode((
        Routed {
            work,
            selected,
            routing,
            calls,
        },
        tasks,
    ))
}

pub(super) async fn read_source(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let run = &activation.run;
    let project = &activation.project;
    let search: SearchJob = decode(required(inputs, SEARCH_READY)?)?;
    let job = load_job(store, activation, search.local_job.as_ref()).await?;
    let models = models(store, activation, &job, &search.item).await?;
    let researcher = researcher(&job, search.researcher)?;
    let collection = models.stage("collect").researcher(&researcher.name);
    let (material, error) = match search.input {
        SearchInput::Text(query) => {
            match store
                .collect_in_graph(project, researcher, &query, &collection)
                .await
            {
                Ok(workspace::Collected::Materials(material)) => (material, None),
                Ok(workspace::Collected::Waiting(delay)) => {
                    return Err(Error::NotDue(delay.as_millis() as u64));
                }
                Err(error) => (vec![], Some(error.to_string())),
            }
        }
        SearchInput::Vector { embedding, lexical } => {
            match store
                .collect_cited_vector(
                    project,
                    researcher,
                    &embedding,
                    lexical.as_deref(),
                    &collection,
                )
                .await
            {
                Ok(material) => (material, None),
                Err(error) => (vec![], Some(error.to_string())),
            }
        }
        SearchInput::Failed(reason) => (vec![], Some(reason)),
    };
    let mut unique = Vec::new();
    for material in material {
        if !unique
            .iter()
            .any(|found| workspace::same_material(found, &material))
        {
            unique.push(material);
            if unique.len() == 30 {
                break;
            }
        }
    }
    let material = unique;
    let has_material = !material.is_empty();
    let artifacts = store.run_artifacts(project, run).map_err(app_error)?;
    let material = Artifact::save(artifacts.as_ref(), "materials", material)
        .await
        .map_err(app_error)?;
    encode((
        SearchReport {
            index: search.index,
            researcher: search.researcher,
            material,
            error,
            calls: models.take_calls(),
        },
        has_material,
        search.needs_procedure,
    ))
}

pub(super) async fn select_procedures(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let request: ProcedureJob = decode(required(inputs, PROCEDURE_JOB)?)?;
    let mut report = ProcedureReport {
        index: request.index,
        researcher: request.researcher,
        procedures: vec![],
        routing: vec![],
        calls: vec![],
    };
    if required(inputs, PROCEDURE_READY)?.as_bool() == Some(true) {
        let job = load_job(store, activation, request.local_job.as_ref()).await?;
        let researcher = researcher(&job, request.researcher)?;
        let models = models(store, activation, &job, &request.item)
            .await?
            .stage("procedure-routing")
            .researcher(&researcher.name);
        report.procedures = routing::procedures(
            &job.settings.config,
            &models,
            researcher,
            &request.query,
            &mut report.routing,
        )
        .await
        .into_iter()
        .map(|procedure| procedure.id)
        .collect();
        report.calls = models.take_calls();
    }
    encode(report)
}

pub(super) async fn verify_evidence(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let run = &activation.run;
    let project = &activation.project;
    let routed: Routed = decode(required(inputs, ROUTED)?)?;
    let reports = ordered::<SearchReport>(inputs, SEARCHED, |report| report.index)?;
    let job = load_job(store, activation, routed.work.task.local_job.as_ref()).await?;
    let models = models(store, activation, &job, &routed.work.task.item.id).await?;
    let artifacts = store.run_artifacts(project, run).map_err(app_error)?;
    let mut pairs = Vec::new();
    for report in &reports {
        let researcher = researcher(&job, report.researcher)?;
        let material = report
            .material
            .clone()
            .load(artifacts.as_ref())
            .await
            .map_err(app_error)?;
        pairs.extend(workspace::research_pairs(researcher, &[], material, None));
    }
    let mut result = CitedItemResult::empty(&routed.work.task.item.id);
    match evidence::verify_search(
        job.path.as_ref(),
        &job.settings.config,
        &models,
        &routed.work.task.item,
        &routed.work.carry,
        &pairs,
    )
    .await
    {
        Ok(findings) => result.findings = findings,
        Err(reason) => result.missing = Some(reason.into()),
    }
    result.calls = models.take_calls();
    encode(Checked {
        routed,
        reports,
        evidence: result,
    })
}

pub(super) async fn settle_item(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let run = &activation.run;
    let project = &activation.project;
    let Checked {
        routed,
        reports,
        mut evidence,
    } = decode(required(inputs, CHECKED)?)?;
    let procedures = ordered::<ProcedureReport>(inputs, CHOSEN, |report| report.index)?;
    let mut work = routed.work;
    let job = load_job(store, activation, work.task.local_job.as_ref()).await?;
    let artifacts = store.run_artifacts(project, run).map_err(app_error)?;
    let mut calls = routed.calls;
    evidence.routing = routed.routing;
    for (report, procedure) in reports.into_iter().zip(procedures) {
        let researcher = researcher(&job, report.researcher)?;
        let picks = procedure
            .procedures
            .iter()
            .filter_map(|id| job.settings.config.procedures.iter().find(|p| p.id == *id))
            .collect::<Vec<_>>();
        let material = report
            .material
            .load(artifacts.as_ref())
            .await
            .map_err(app_error)?;
        if procedure.routing.is_empty() && !material.is_empty() {
            evidence
                .routing
                .push(json!({"kind":"procedure", "query":work.query,
                "researcher":researcher.name, "selected":[], "steps":[], "fallback":false}));
        }
        evidence.pairs.extend(workspace::research_pairs(
            researcher,
            &picks,
            material,
            report.error,
        ));
        evidence.routing.extend(procedure.routing);
        calls.extend(report.calls);
        calls.extend(procedure.calls);
    }
    calls.append(&mut evidence.calls);
    evidence.calls = telemetry::compact_calls(&calls);
    if let Some(previous) = work.previous.take() {
        let previous = previous.load(artifacts.as_ref()).await.map_err(app_error)?;
        let mut pairs = previous.pairs;
        pairs.append(&mut evidence.pairs);
        evidence.pairs = pairs;
        let mut routing = previous.routing;
        routing.append(&mut evidence.routing);
        evidence.routing = routing;
        let mut recorded = previous.calls;
        recorded.append(&mut evidence.calls);
        evidence.calls = recorded;
    }
    telemetry::Activity {
        store,
        project,
        run,
    }
    .save(
        &format!("cite-item:{}:{}", work.task.item.id, work.attempt),
        &json!({"calls": calls}),
    )
    .await;
    let retry = work.attempt == 0
        && evidence.missing.as_deref() == Some("source-unverified")
        && match job.request.query.effort {
            Effort::High => true,
            Effort::Xhigh => job.settings.config.plan.reevaluate.max_rounds > 0,
            _ => false,
        };
    if retry {
        if let Some(query) = evidence::refined_search(&work.task.item, &work.carry, &work.query) {
            work.query = query;
            work.attempt += 1;
            work.previous = Some(
                Artifact::save(artifacts.as_ref(), "research-attempt", evidence)
                    .await
                    .map_err(app_error)?,
            );
            return encode(ItemStep::Research(work));
        }
    }
    evidence.retain_verified();
    encode(ItemStep::Complete(completed(work.task, evidence)))
}

pub(super) async fn prepare_search(
    store: &dyn Store,
    activation: &Activation,
    mut search: SearchJob,
) -> Result<Value> {
    let group = activation.group.clone();
    let job = load_job(store, activation, search.local_job.as_ref()).await?;
    let researcher = researcher(&job, search.researcher)?;
    if store
        .run_artifacts(&activation.project, &activation.run)
        .map_err(app_error)?
        .is_none()
    {
        return encode(SearchStep::Ready { search, group });
    }
    let profile = match store
        .search_embedding(&activation.project, researcher)
        .await
    {
        Ok(Some(profile)) => profile,
        Ok(None) => return encode(SearchStep::Ready { search, group }),
        Err(error) => {
            search.input = SearchInput::Failed(error.to_string());
            return encode(SearchStep::Ready { search, group });
        }
    };
    let SearchInput::Text(text) = &search.input else {
        return Err(Error::Invalid("Search preparation has no query".into()));
    };
    let input = format!("{}{text}", profile.prefix);
    let lexical = profile.needs_text.then(|| text.clone());
    let model = models(store, activation, &job, &search.item).await?;
    let key = model.embedding_reference(&input, profile.model.as_deref());
    if search.known_embedding.as_ref() == Some(&key) {
        search.input = SearchInput::Vector {
            embedding: key,
            lexical,
        };
        search.known_embedding = None;
        return encode(SearchStep::Ready { search, group });
    }
    // Lexical searches need the original query alongside the shared embedding.
    search.input = SearchInput::Failed(String::new());
    search.known_embedding = None;
    encode(SearchStep::Need(Box::new(EmbeddingRequest {
        key,
        input,
        model: profile.model,
        search,
        group,
        lexical,
    })))
}

pub(super) async fn compute_embedding(
    store: &dyn Store,
    activation: &Activation,
    inputs: &[Message],
) -> Result<Value> {
    let request = inputs
        .iter()
        .find(|message| message.kind == EMBEDDING_NEEDED)
        .ok_or_else(|| Error::Invalid("Embedding activation has no requester".into()))?;
    let EmbeddingRequest {
        key,
        input,
        model,
        mut search,
        group,
        lexical,
    } = decode(&request.value)?;
    if let Some(result) = inputs
        .iter()
        .find(|message| message.kind == EMBEDDING_RESOLVED)
    {
        let outcome: EmbeddingOutcome = decode(&result.value)?;
        search.input = match outcome.error {
            Some(error) => SearchInput::Failed(error),
            None => SearchInput::Vector {
                embedding: key,
                lexical,
            },
        };
        return encode(SearchStep::Ready { search, group });
    }
    let job = load_job(store, activation, search.local_job.as_ref()).await?;
    let models = models(store, activation, &job, &search.item)
        .await?
        .stage("search-embedding");
    let error = if models.embedding_reference(&input, model.as_deref()) == key {
        models
            .embed_cached_for(&[input], model.as_deref())
            .await
            .err()
            .map(|error| error.to_string())
    } else {
        Some("Embedding profile changed while search waited".into())
    };
    telemetry::Activity {
        store,
        project: &activation.project,
        run: &activation.run,
    }
    .save(
        &format!("cite-item:embedding:{}", request.id),
        &json!({"calls": models.take_calls()}),
    )
    .await;
    encode(SearchStep::Resolved(EmbeddingOutcome {
        owner: request.id.clone(),
        error,
    }))
}

pub(super) async fn assess_gap(
    store: &dyn Store,
    activation: &Activation,
    mut work: Work,
    parents: Vec<CitedItemResult>,
) -> Result<Value> {
    let job = load_job(store, activation, work.task.local_job.as_ref()).await?;
    let config = &job.settings.config;
    let models = models(store, activation, &job, &work.task.item.id).await?;
    if !models.chat_ready() {
        return encode(ItemStep::Research(work));
    }
    let maximum = config.plan.max_provided_chars.clamp(100, 20_000);
    let provided = parents
        .iter()
        .map(|parent| {
            parent
                .findings
                .iter()
                .map(|finding| finding.citation.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n")
                .chars()
                .take(maximum)
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    let evidence = provided
        .iter()
        .enumerate()
        .map(|(index, text)| format!("[{index}] {text}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let prompt = workspace::model::fill(
        &config.plan.prompts.assess,
        &[
            ("query", &job.request.query.query),
            ("item", &work.task.item.query),
            ("provided", &evidence),
        ],
    );
    let outcome = models
        .stage("assess")
        .structured::<Assessment>(&prompt, 1024)
        .await;
    let mut gaps = Vec::new();
    let mut covered = false;
    let mut result = None;
    if let Ok(assessment) = outcome {
        covered = !assessment.facts.is_empty() && assessment.facts.len() <= 12;
        let mut characters = 0;
        for fact in assessment.facts.into_iter().take(12) {
            let quoted = !fact.volatile
                && fact
                    .source
                    .zip(fact.quote.as_deref())
                    .is_some_and(|(index, quote)| {
                        let len = quote.chars().count();
                        (12..=300).contains(&len)
                            && provided.get(index).is_some_and(|text| text.contains(quote))
                    });
            if !quoted {
                covered = false;
                let fact = fact.fact.trim().chars().take(200).collect::<String>();
                characters += fact.chars().count();
                if characters <= 600 && !fact.is_empty() {
                    gaps.push(fact);
                }
            }
        }
        if config.plan.gap_check == GapCheck::On {
            if covered {
                let pairs = parents
                    .iter()
                    .map(|parent| workspace::Pair {
                        researcher_id: 0,
                        researcher: parent.id.clone(),
                        kind: workspace::ResearcherKind::Documents,
                        procedure: None,
                        procedure_id: None,
                        materials: parent
                            .findings
                            .iter()
                            .map(|finding| Material {
                                title: finding.citation.title.clone(),
                                text: finding.citation.text.clone(),
                                origin: finding.citation.origin.clone(),
                                score: None,
                                citation: Some(finding.citation.clone()),
                            })
                            .collect(),
                        error: None,
                        item: Some(work.task.item.id.clone()),
                    })
                    .collect::<Vec<_>>();
                if let Ok(findings) = evidence::verify_search(
                    job.path.as_ref(),
                    config,
                    &models,
                    &work.task.item,
                    &work.carry,
                    &pairs,
                )
                .await
                {
                    let mut reused = CitedItemResult::empty(&work.task.item.id);
                    reused.findings = findings;
                    reused.pairs = pairs;
                    reused.retain_verified();
                    result = Some(reused);
                }
            } else if !gaps.is_empty() {
                work.query
                    .push_str(&format!("\n더 찾을 것: {}", gaps.join(" / ")));
            }
        }
    }
    let calls = models.take_calls();
    telemetry::Activity { store, project: &activation.project, run: &activation.run }
        .save(&format!("cite-item:gap:{}", work.task.item.id), &json!({
            "calls": calls, "assessment": {"covered": covered, "missing": gaps, "reused": result.is_some()},
        })).await;
    if let Some(mut result) = result {
        result.calls = telemetry::compact_calls(&calls);
        encode(ItemStep::Complete(completed(work.task, result)))
    } else {
        encode(ItemStep::Research(work))
    }
}
