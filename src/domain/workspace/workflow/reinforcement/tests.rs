use super::*;
use crate::domain::{
    workspace::{RunRequest, Settings},
    Coverage, Query,
};

fn plan() -> evidence::CitedPlan {
    let query = "What is the opening time on weekdays";
    let mut request = RunRequest::api(Query {
        query: query.into(),
        effort: Effort::Light,
        size: None,
    });
    request.mode = Some(Mode::Reevaluate);
    let job = Job {
        request,
        settings: Settings {
            revision: 1,
            config: Default::default(),
        },
        path: Some(
            serde_json::from_value(json!({"name":"review","writer":"citations","refined":true}))
                .unwrap(),
        ),
        original_query: None,
    };
    serde_json::from_value(json!({
        "job":job,
        "items":[{"id":"q1","query":query,"needs":[],"scope":false}],
        "requirements":[{"id":"q1","query":query,"item":"q1"}]
    }))
    .unwrap()
}

fn proposal(id: &str, anchor: &str) -> Missing {
    serde_json::from_value(json!({
        "targetId":id,"anchor":anchor,"name":"hours","description":"Find weekday opening hours",
        "reason":"Only closing hours are stated","needs":null
    }))
    .unwrap()
}

fn item(id: &str, text: &str) -> CitedItemResult {
    let mut value = CitedItemResult::empty(id);
    if text.is_empty() {
        value.missing = Some("source-unverified".into());
    } else {
        let citation = evidence::file_span("file", id, "Office", id, "r1", 0, text);
        value
            .findings
            .push(serde_json::from_value(json!({"citation":citation,"value":null})).unwrap());
    }
    value
}

fn run(old: &str, added: &str) -> (Written, Option<Value>, RoundPlan) {
    let mut plan = plan();
    let mut results = vec![item("q1", old)];
    let prior = Prior {
        written: evidence::complete_now(plan.clone(), results.clone()).unwrap(),
        after: Some(json!({"text":"prior answer"})),
    };
    let (batch, targets) = propose(&mut plan, 1, &[proposal("q1", "opening time")], &results);
    assert_eq!(batch.added, ["q-r1-1"]);
    results.push(item("q-r1-1", added));
    let mut round = RoundPlan {
        plan,
        lookup_job: false,
        round: 1,
        pending: batch.added,
        previous: None,
        review: Some(Review {
            before: Artifact::Inline(prior.clone()),
            targets: targets.clone(),
        }),
        prior_parents: BTreeMap::new(),
        history: vec![json!({"round":0,"addedItemIds":["q-r1-1"]})],
    };
    let query = verification(&round, "q-r1-1").unwrap();
    assert!(query.starts_with(&round.plan.items[0].query));
    assert!(query.ends_with("opening time"));
    let mut in_flight = results.iter().map(|r| json!(r)).collect();
    guard_deadline(&round, &mut in_flight);
    assert_eq!(in_flight.len(), 1);
    let (written, retained) = compare(&mut round, &mut results, prior, &targets).unwrap();
    (written, retained, round)
}

#[test]
fn unsupported_targets_and_invented_conditions_keep_their_proposal_indices() {
    let mut plan = plan();
    let (out, links) = propose(
        &mut plan,
        1,
        &[
            proposal("q-r1-1", "opening time"),
            proposal("q1", "public holiday"),
            proposal("q1", "opening time"),
        ],
        &[],
    );
    assert_eq!(
        out.skipped,
        vec![
            json!({"index":0,"reason":"unknown-target"}),
            json!({"index":1,"reason":"invalid-anchor"})
        ]
    );
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].target_id, "q1");
    assert_eq!(links[0].item_id, "q-r1-1");
}

#[test]
fn repeated_or_unverified_evidence_preserves_the_draft_and_trace() {
    for retry in ["Weekdays: 9 AM.", "9 AM.", ""] {
        let (written, after, _) = run("Weekdays: 9 AM.", retry);
        assert_eq!(after.unwrap()["text"], "prior answer");
        assert_eq!(written.result.answer.citations.len(), 1);
        let trace = written.result.plan.unwrap();
        assert_eq!(trace["items"][1]["status"], "empty");
        assert_eq!(trace["evaluation"]["stop"], "no-new-evidence");
        assert_eq!(
            trace["rounds"][0]["reinforcement"]["acceptedItemIds"],
            json!([])
        );
    }
}

#[test]
fn reverified_target_can_recover_without_previous_citations() {
    let (written, after, round) = run("", "Weekdays: 9 AM.");
    assert!(after.is_none());
    assert_eq!(written.result.answer.coverage, Coverage::Ok);
    assert_eq!(written.result.answer.citations.len(), 1);
    assert_eq!(
        round.history[0]["reinforcement"]["restoredTargetIds"],
        json!(["q1"])
    );
}

#[test]
fn only_admitted_new_evidence_can_trigger_a_new_draft() {
    let (written, after, round) = run("Weekdays: 9 AM.", "Weekdays in summer: 8 AM.");
    assert!(after.is_none());
    assert_eq!(written.result.answer.citations.len(), 2);
    assert_eq!(
        round.history[0]["reinforcement"]["acceptedItemIds"],
        json!(["q-r1-1"])
    );
}
