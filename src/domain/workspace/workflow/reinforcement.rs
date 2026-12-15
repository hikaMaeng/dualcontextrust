//! A refined proposal changes retrieval only. The source selector sees the
//! original requirement and a verbatim focus, never a proposed answer.
use super::*;
use crate::domain::Citation;

#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Prior {
    pub written: Written,
    pub after: Option<Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Review {
    pub before: Artifact<Prior>,
    pub targets: Vec<Target>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Target {
    item_id: String,
    target_id: String,
    anchor: String,
}

pub(super) fn enabled(job: &Job) -> bool {
    job.path.as_ref().and_then(|p| p.refined) == Some(true)
}

pub(super) fn targetable(id: &str) -> bool {
    id.strip_prefix('q')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

fn bind(
    plan: &evidence::CitedPlan,
    missing: &Missing,
) -> std::result::Result<(Target, Vec<String>), &'static str> {
    let id = missing.target_id.as_deref().unwrap_or_default().trim();
    let original = plan
        .items
        .iter()
        .find(|i| i.id == id && targetable(id))
        .ok_or("unknown-target")?;
    let anchor = missing.anchor.as_deref().unwrap_or_default().trim();
    if !anchor.chars().any(char::is_alphanumeric) || !original.query.contains(anchor) {
        return Err("invalid-anchor");
    }
    if missing.description.trim().is_empty()
        || missing
            .reason
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
    {
        return Err("incomplete-proposal");
    }
    let mut needs = original.needs.clone();
    needs.extend(missing.needs.iter().cloned());
    Ok((
        Target {
            item_id: String::new(),
            target_id: id.to_owned(),
            anchor: anchor.to_owned(),
        },
        needs,
    ))
}

pub(super) fn propose(
    plan: &mut evidence::CitedPlan,
    round: usize,
    missing: &[Missing],
    prior: &[CitedItemResult],
) -> (evidence::Reinforcement, Vec<Target>) {
    let proposals = missing
        .iter()
        .map(|item| bind(plan, item))
        .collect::<Vec<_>>();
    // Keep the evaluator's indices through all ordinary duplicate, dependency
    // and global item limits. Invalid bindings are passed as empty proposals.
    let mut batch = plan.reinforce(
        round,
        proposals
            .iter()
            .zip(missing)
            .map(|(proposal, item)| match proposal {
                Ok((_, needs)) => (
                    item.name.as_str(),
                    item.description.as_str(),
                    needs.as_slice(),
                ),
                Err(_) => ("", "", &[][..]),
            }),
        prior,
    );
    let mut omitted = BTreeSet::new();
    for skip in &mut batch.skipped {
        let index = skip["index"].as_u64().unwrap_or_default() as usize;
        omitted.insert(index);
        if let Some(Err(reason)) = proposals.get(index) {
            skip["reason"] = json!(reason);
        }
    }
    let targets = proposals
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !omitted.contains(i))
        .filter_map(|(_, t)| t.ok())
        .zip(&batch.added)
        .map(|((mut target, _), id)| {
            target.item_id = id.clone();
            target
        })
        .collect::<Vec<_>>();
    // A rewritten search phrase must not switch the source verifier (e.g.
    // from a quantity check to a release lookup). Inherit the original role.
    for target in &targets {
        let original = plan
            .items
            .iter()
            .find(|i| i.id == target.target_id)
            .cloned();
        let proposal = plan.items.iter_mut().find(|i| i.id == target.item_id);
        if let (Some(mut original), Some(proposal)) = (original, proposal) {
            original.id.clone_from(&proposal.id);
            original.needs.clone_from(&proposal.needs);
            original.query.clone_from(&proposal.query);
            *proposal = original;
        }
    }
    (batch, targets)
}

pub(super) fn verification(round: &RoundPlan, id: &str) -> Option<String> {
    let target = round
        .review
        .as_ref()?
        .targets
        .iter()
        .find(|t| t.item_id == id)?;
    let original = round.plan.items.iter().find(|i| i.id == target.target_id)?;
    Some(format!(
        "{}\nUnresolved focus (verbatim): {}",
        original.query, target.anchor
    ))
}

fn novel(citation: &Citation, prior: &[Citation]) -> bool {
    let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let quote = normalize(&citation.text);
    !quote.is_empty()
        && !prior.iter().any(|old| {
            (old.document_id == citation.document_id
                && old.revision == citation.revision
                && old.start_byte <= citation.start_byte
                && old.end_byte >= citation.end_byte)
                || normalize(&old.text).contains(&quote)
        })
}

fn reject(result: &mut CitedItemResult, reason: &str) {
    result.missing = Some(reason.to_owned());
    result.findings.clear();
    for pair in &mut result.pairs {
        pair.materials.clear();
    }
}

pub(super) fn compare(
    round: &mut RoundPlan,
    results: &mut [CitedItemResult],
    prior: Prior,
    targets: &[Target],
) -> std::result::Result<(Written, Option<Value>), AppError> {
    let mut known = prior.written.result.answer.citations.clone();
    let mut accepted = vec![];
    let mut rejected = vec![];
    let mut restored = vec![];
    // Keep unreviewed siblings out of each tentative assembly. A replacement
    // must fit without displacing any citation already delivered.
    let mut pending = BTreeMap::new();
    for (index, result) in results.iter_mut().enumerate() {
        if round.pending.contains(&result.id) {
            let mut placeholder = CitedItemResult::empty(&result.id);
            placeholder.missing = Some("pending-review".to_owned());
            pending.insert(
                result.id.clone(),
                (index, std::mem::replace(result, placeholder)),
            );
        }
    }
    for target in targets {
        let (index, candidate) = pending
            .remove(&target.item_id)
            .ok_or_else(|| AppError::Internal("Missing reinforcement result".into()))?;
        let original = results
            .iter()
            .position(|r| r.id == target.target_id)
            .ok_or_else(|| AppError::Internal("Unknown reinforcement target".into()))?;
        results[index] = candidate;
        let old = results[original].for_dependency();
        let recover =
            old.missing.as_deref() == Some("source-unverified") && old.findings.is_empty();
        let reason = if let Some(reason) = &results[index].missing {
            Some(reason.clone())
        } else if old.missing.is_some() && !recover {
            Some("target-unresolved".into())
        } else if !results[index]
            .findings
            .iter()
            .any(|f| novel(&f.citation, &known))
        {
            Some("duplicate-evidence".into())
        } else {
            if recover {
                results[original].findings = results[index].findings.clone();
                results[original].missing = None;
            }
            let trial = evidence::complete_now(round.plan.clone(), results.to_vec())?;
            let next = &trial.result.answer.citations;
            if known.iter().all(|c| next.contains(c))
                && results[index]
                    .findings
                    .iter()
                    .any(|f| next.contains(&f.citation) && novel(&f.citation, &known))
            {
                known = next.clone();
                accepted.push(target.item_id.clone());
                if recover {
                    restored.push(target.target_id.clone());
                }
                None
            } else {
                results[original].findings = old.findings;
                results[original].missing = old.missing;
                Some("not-admitted".into())
            }
        };
        if let Some(reason) = reason {
            reject(&mut results[index], &reason);
            rejected.push(json!({"id":target.item_id,"reason":reason}));
        }
    }
    if !pending.is_empty() {
        return Err(AppError::Internal("Unbound reinforcement result".into()));
    }
    let turn = round
        .history
        .last_mut()
        .ok_or_else(|| AppError::Internal("Missing evaluation turn".into()))?;
    turn["reinforcement"] = json!({
        "status": if accepted.is_empty() { "retained" } else { "accepted" },
        "targets":targets, "acceptedItemIds":accepted, "rejectedItems":rejected,
        "restoredTargetIds":restored, "beforeCitations":prior.written.result.answer.citations.len(),
        "afterCitations":known.len()
    });
    let attempted = evidence::complete_now(round.plan.clone(), results.to_vec())?;
    if !accepted.is_empty() {
        return Ok((attempted, None));
    }
    let mut previous = prior.written;
    previous.result.routing = attempted.result.routing;
    previous.result.pairs = attempted.result.pairs;
    if let (Some(trace), Some(attempt)) = (&mut previous.result.plan, attempted.result.plan) {
        trace["items"] = attempt["items"].clone();
        trace["evidence"]["supplementary"] = attempt["evidence"]["supplementary"].clone();
        trace["rounds"] = json!(round.history);
        trace["evaluation"] =
            json!({"stop":"no-new-evidence","coverage":previous.result.answer.coverage});
        trace["stop"] = json!("no-new-evidence");
    }
    Ok((previous, prior.after))
}

pub(super) fn guard_deadline(round: &RoundPlan, approved: &mut Vec<Value>) {
    if enabled(&round.plan.job) {
        approved.retain(|row| {
            let Some(id) = row["id"].as_str().filter(|id| id.starts_with("q-r")) else {
                return true;
            };
            round.history.iter().any(|turn| {
                turn["reinforcement"]["acceptedItemIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|value| value == id))
            })
        });
    }
}
