use super::{is_release_scope, CitedItem, Draft, Job, Requirement, MAX_REQUIREMENTS};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const SCHEMA: &str = r#"{"requirements":[{"anchor":"complete original question clause","prerequisites":[]}],"lookups":[{"id":"lookup-id","query":"required value for a later search","prerequisites":[]}],"explorations":[{"anchor":"exact phrase in the original question","query":"optional search containing that phrase"}]}"#;

pub(super) fn enabled(job: &Job) -> bool {
    // The experimental planner regressed on the paired 120-question corpus.
    cfg!(feature = "experiment-decomposition")
        && job.decompose()
        && job.path.as_ref().is_some_and(|p| {
            p.refined == Some(true) && p.writer != super::super::PathWriter::Verified
        })
}

fn clause(text: &str) -> &str {
    text.trim()
        .trim_end_matches(['?', '？', '.', ';'])
        .trim_end()
}

// A planner may identify a subject, date or qualifier as a separate answer.
// Keep the containing clause intact. Missing clauses still count as requirements.
pub(super) fn mandatory<'a>(
    query: &'a str,
    drafts: Vec<Draft>,
    proposals: &mut BTreeMap<&'a str, Vec<String>>,
    max_needs: usize,
) -> bool {
    for text in query
        .split(['?', '？', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if proposals.len() == MAX_REQUIREMENTS && !proposals.contains_key(text) {
            return true;
        }
        proposals.entry(text).or_default();
    }
    for draft in drafts {
        let anchor = clause(&draft.anchor);
        if anchor.is_empty() {
            continue;
        }
        if let Some((_, deps)) = proposals
            .iter_mut()
            .find(|(text, _)| clause(text) == anchor)
        {
            // Only named lookups can bind a later search. A prose suggestion
            // cannot silently turn into a hard dependency on a single value.
            for id in draft.prerequisites {
                let id = id.trim();
                if !id.is_empty()
                    && !id.contains(char::is_whitespace)
                    && !deps.iter().any(|d| d == id)
                {
                    deps.push(id.to_owned());
                    if deps.len() > max_needs {
                        break;
                    }
                }
            }
        }
    }
    false
}

// Explorations consume only leftover capacity. They have no outgoing dependency
// on the original requirements and are admitted only after their evidence.
pub(super) fn append_explorations(
    query: &str,
    proposals: Value,
    items: &mut Vec<CitedItem>,
    requirements: &mut Vec<Requirement>,
    max_items: usize,
    max_needs: usize,
) {
    let Some(proposals) = proposals.as_array() else {
        return;
    };
    let mut known: BTreeSet<_> = items
        .iter()
        .map(|item| clause(&item.query).to_lowercase())
        .collect();
    let mut added = 0;
    for proposal in proposals.iter().take(MAX_REQUIREMENTS) {
        if items.len() >= max_items || added == max_needs {
            break;
        }
        let (Some(anchor), Some(search)) =
            (proposal["anchor"].as_str(), proposal["query"].as_str())
        else {
            continue;
        };
        let anchor = anchor.trim();
        let search = search.trim();
        if anchor.chars().filter(|c| c.is_alphanumeric()).count() < 2
            || !query.contains(anchor)
            || !search.contains(anchor)
            || !(4..=500).contains(&search.chars().count())
            || search.contains(['\n', '\r'])
            || !known.insert(clause(search).to_lowercase())
        {
            continue;
        }
        added += 1;
        let id = format!("q-d{added}");
        items.push(CitedItem {
            id: id.clone(),
            needs: Vec::new(),
            scope: is_release_scope(search),
            query: search.into(),
        });
        requirements.push(Requirement {
            id: id.clone(),
            query: search.into(),
            item: Some(id),
            unavailable: None,
        });
    }
}

#[cfg(all(test, not(feature = "experiment-decomposition")))]
#[test]
fn refined_switch_cannot_replace_the_standard_planner() {
    let job: Job = serde_json::from_value(serde_json::json!({
        "request":{"query":"one and two","mode":"decompose"},
        "settings":{"revision":1,"config":{}},
        "path":{"name":"legacy trial","writer":"active","refined":true,"decompose":true}
    }))
    .unwrap();
    assert!(job.decompose());
    assert!(!enabled(&job));
}

#[cfg(all(test, feature = "experiment-decomposition"))]
mod tests {
    use super::super::{
        complete_now, file_span, plan_from_analysis, Analysis, CitedItemResult, Finding, Job,
    };
    use crate::domain::{
        workspace::{Config, RunRequest, Settings},
        Coverage, Effort, Query,
    };
    use serde_json::{json, Value};

    fn job(query: &str, refined: bool, effort: Effort) -> Job {
        Job {
            request: RunRequest::api(Query {
                query: query.into(),
                effort,
                size: None,
            }),
            settings: Settings {
                revision: 1,
                config: Config::default(),
            },
            original_query: None,
            path: Some(
                serde_json::from_value(json!({
                    "name":"decomposition-test", "refined":refined, "writer":"citations"
                }))
                .unwrap(),
            ),
        }
    }

    fn proposal(data: Value) -> Analysis {
        serde_json::from_value(data).unwrap()
    }

    #[test]
    fn isolated_fragments_cannot_invent_requirements_or_hide_unplanned_clauses() {
        let query = "열람실 오후 이용료는?; 교환 조건은？\n취소 기간은?";
        let input = json!({
            "requirements":[{"anchor":"열람실 오후","prerequisites":["new"]},{"anchor":"교환 조건은"}],
            "lookups":[{"id":"new","query":"열람실의 역사와 유래는?"}],
        });
        let plan = plan_from_analysis(job(query, true, Effort::Middle), proposal(input.clone()));
        assert_eq!(
            plan.items
                .iter()
                .map(|i| i.query.as_str())
                .collect::<Vec<_>>(),
            ["열람실 오후 이용료는", "교환 조건은", "취소 기간은"]
        );
        assert!(plan.items.iter().all(|i| i.needs.is_empty()));
        let legacy = plan_from_analysis(job(query, false, Effort::Middle), proposal(input));
        assert!(legacy.items.iter().any(|i| i.id.starts_with('p')));
    }

    #[test]
    fn complete_requirement_preserves_its_named_lookup_across_effort_levels() {
        let query = "Which threshold applies to the assigned region?";
        for effort in [Effort::Middle, Effort::High] {
            let plan = plan_from_analysis(
                job(query, true, effort),
                proposal(json!({
                    "requirements":[{"anchor":query,"prerequisites":["region"]}],
                    "lookups":[{"id":"region","query":"Which region was assigned?"}]
                })),
            );
            assert_eq!(plan.items.len(), 2);
            assert_eq!(plan.items[1].needs, ["p1"]);
            assert_eq!(plan.requirements.len(), 1);
            let blocked = plan_from_analysis(
                job(query, true, effort),
                proposal(json!({
                    "requirements":[{"anchor":query,"prerequisites":["undefined"]}]
                })),
            );
            assert_eq!(
                blocked.requirements[0].unavailable.as_deref(),
                Some("dependency-unplanned")
            );
        }
    }

    #[test]
    fn exploration_is_optional_deduplicated_and_subordinate_to_item_limits() {
        let query = "Which dates are open for group visits?";
        let input = json!({"requirements":[],"explorations":[
            null,
            {"anchor":"not requested","query":"not requested data"},
            {"anchor":"visits","query":"unanchored proposal"},
            {"anchor":"group visits","query":query},
            {"anchor":"group visits","query":"Which dates exclude group visits?"},
            {"anchor":"group visits","query":"Which dates exclude group visits"}
        ]});
        let mut request = job(query, true, Effort::Middle);
        let plan = plan_from_analysis(request.clone(), proposal(input.clone()));
        assert_eq!(plan.items.len(), 2);
        assert_eq!(plan.items[1].id, "q-d1");
        let mut item = CitedItemResult::empty("q1");
        item.findings.push(Finding {
            citation: file_span("test", "id", "title", "url", "r1", 0, "Open on Monday."),
            value: None,
        });
        let result = complete_now(plan, vec![item]).unwrap().result;
        assert_eq!(result.answer.coverage, Coverage::Ok);
        let trace = result.plan.unwrap();
        assert_eq!(trace["evidence"]["requiredIds"], json!(["q1"]));
        assert_eq!(
            trace["evidence"]["supplementary"]["omitted"][0]["id"],
            "q-d1"
        );
        request.settings.config.plan.max_items = 1;
        let limited = plan_from_analysis(request, proposal(input.clone()));
        assert_eq!(limited.items.len(), 1);
        assert_eq!(limited.items[0].id, "q1");
        let disabled = plan_from_analysis(job(query, true, Effort::Light), proposal(input));
        assert_eq!(disabled.items.len(), 1);
    }
}
