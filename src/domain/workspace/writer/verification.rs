use super::{arithmetic::calculate, WriterTrace};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Proposal {
    Calculation {
        sources: Vec<usize>,
        expression: String,
    },
    Interpretation {
        sources: Vec<usize>,
        text: String,
    },
    Skip,
}

// Keep signs and full decimal/grouped tokens. Never turn "23" in "123", "23.5" or "1,023" into a source operand.
fn numbers(text: &str) -> BTreeSet<&str> {
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    NUMBER
        .get_or_init(|| {
            Regex::new(r"[+−-]?(?:[0-9]+(?:[.,][0-9]+)*|\.[0-9]+)(?:[Ee][+-]?[0-9]+)?").unwrap()
        })
        .find_iter(text)
        .filter(|m| {
            let before = &text[..m.start()];
            !before.ends_with("[S") && !before.ends_with("[s")
        })
        .map(|m| m.as_str())
        .collect()
}

fn verify(
    raw: &str,
    evidence: &BTreeMap<usize, &str>,
) -> Result<(String, serde_json::Value), &'static str> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix("```json")
        .or_else(|| raw.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(raw);
    let proposal: Proposal = serde_json::from_str(raw).map_err(|_| "writer-json")?;
    let sources = match &proposal {
        Proposal::Skip => return Ok((String::new(), json!({"status":"skipped"}))),
        Proposal::Calculation { sources, .. } | Proposal::Interpretation { sources, .. } => sources,
    };
    let unique: BTreeSet<_> = sources.iter().copied().collect();
    if unique.is_empty()
        || unique.len() != sources.len()
        || !unique.iter().all(|s| evidence.contains_key(s))
    {
        return Err("writer-sources");
    }
    let labels = unique
        .iter()
        .map(|id| format!("[S{id}]"))
        .collect::<Vec<_>>()
        .join(" ");
    let tokens: BTreeMap<_, _> = unique
        .iter()
        .map(|id| (*id, numbers(evidence[id])))
        .collect();
    let origins = |v: &str| {
        tokens
            .iter()
            .filter_map(|(&id, set)| set.contains(v).then_some(id))
            .collect::<Vec<_>>()
    };
    match proposal {
        Proposal::Calculation {
            expression,
            sources,
        } => {
            let (result, operands) = calculate(&expression)?;
            let matches: BTreeMap<_, _> = operands.iter().map(|&v| (v, origins(v))).collect();
            if matches.values().any(Vec::is_empty) {
                return Err("unsourced-operand");
            }
            if tokens.values().any(|values| values.is_disjoint(&operands)) {
                return Err("unused-source");
            }
            Ok((
                format!("계산식과 검산 결과 {labels}\n{expression} = {result}"),
                json!({"status":"verified", "expression":expression, "result":result, "sources":sources,
                    "operandSources":matches}),
            ))
        }
        Proposal::Interpretation { sources, text } => {
            let text = text.trim();
            if text.is_empty()
                || text.chars().count() > 600
                || text.contains(['[', ']', '=', '+', '*', '/', '×', '÷', '−'])
            {
                return Err("interpretation-format");
            }
            if numbers(text).iter().any(|n| origins(n).is_empty()) {
                return Err("unsourced-number");
            }
            Ok((
                format!("{text} {labels}"),
                json!({"status":"interpretation","sources":sources}),
            ))
        }
        Proposal::Skip => unreachable!(),
    }
}

pub(super) fn check(
    raw: &str,
    evidence: &BTreeMap<usize, &str>,
    trace: &mut WriterTrace,
) -> String {
    match verify(raw, evidence) {
        Ok((note, audit)) => {
            trace.verification.push(audit);
            note
        }
        Err(reason) => {
            trace
                .verification
                .push(json!({"status":"rejected", "reason":reason}));
            trace
                .errors
                .push(format!("Writer verification failed: {reason}"));
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_only_exact_source_operands_and_emit_computed_result_with_labels() {
        let evidence = BTreeMap::from([
            (1, "첫 묶음 3개에 단가 9원"),
            (3, "다음 묶음 1개에 단가 5원"),
        ]);
        let mut trace = WriterTrace::default();
        let note = check(
            r#"{"kind":"calculation","expression":"(3*9+1*5)/(3+1)","sources":[1,3]}"#,
            &evidence,
            &mut trace,
        );
        assert!(note.contains("[S1] [S3]"));
        assert!(note.ends_with("= 8"));
        assert_eq!(trace.verification[0]["operandSources"]["5"], json!([3]));
        assert!(trace.errors.is_empty());
    }

    #[test]
    fn reject_unsupported_operands_false_answers_and_unapproved_sources() {
        let evidence = BTreeMap::from([(2, "123개 23.5시간 -23도 1,023일 [S23] 2개"), (4, "8개")]);
        for claim in [
            r#"{"kind":"calculation","expression":"23+2","sources":[2]}"#,
            r#"{"kind":"calculation","expression":"2+8","sources":[2]}"#,
            r#"{"kind":"calculation","expression":"2+2","sources":[2,4]}"#,
            r#"{"kind":"calculation","expression":"2+2","result":5,"sources":[2]}"#,
            r#"{"kind":"calculation","expression":"2+2","sources":[1]}"#,
            r#"{"kind":"interpretation","text":"정답 77개","sources":[2]}"#,
            r#"{"kind":"interpretation","text":"모순 [S5]","sources":[2]}"#,
            "2+2=5 [S2]",
        ] {
            let mut trace = WriterTrace::default();
            assert_eq!(check(claim, &evidence, &mut trace), "", "{claim}");
            assert_eq!(trace.verification[0]["status"], "rejected");
            assert!(!trace.errors.is_empty());
        }
    }

    #[test]
    fn text_and_abstention_have_distinct_audits() {
        let evidence = BTreeMap::from([(3, "총 5개")]);
        let mut trace = WriterTrace::default();
        assert_eq!(
            check(
                r#"{"kind":"interpretation","sources":[3],"text":"5개입니다."}"#,
                &evidence,
                &mut trace
            ),
            "5개입니다. [S3]"
        );
        assert_eq!(check(r#"{"kind":"skip"}"#, &evidence, &mut trace), "");
        assert_eq!(trace.verification[1]["status"], "skipped");
        assert!(trace.errors.is_empty());
    }
}
