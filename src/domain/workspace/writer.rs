use super::{
    evidence::digest, model::fill, Config, Material, Models, Pair, Procedure, ResearcherKind,
    Writer, WriterEngine, WriterMode, WriterTrace,
};
use std::collections::{BTreeMap, BTreeSet};

mod arithmetic;
mod verification;

/// 라벨 하나가 가리키는 자료의 식별 키.
///
/// 두 변형 모두 실린 본문(`Material::text`)의 SHA-256을 포함한다. 같은 키로 묶인 자료는
/// 본문까지 같으므로, 라벨 하나로 합쳐도 내용이 사라지지 않는다.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    /// 원문 Citation이 있는 자료. 문서 · 판본 · 바이트 범위로 식별한다. `document_id`는
    /// 원본 경로의 해시이므로 조사원이 달라도 같은 원문 범위면 같은 라벨을 받는다.
    Cited {
        document: String,
        revision: String,
        start: usize,
        end: usize,
        text: String,
    },
    /// Citation이 없는 자료(웹 검색 결과 등). 공통 식별자가 없으므로 조사원 안에서
    /// 출처 주소 · 제목 · 본문으로 식별한다. 제목과 본문이 같아도 주소가 다르면 다른 자료다.
    Loose {
        researcher_id: i32,
        origin: Option<String>,
        title: String,
        text: String,
    },
}

impl Source {
    fn of(researcher_id: i32, material: &Material) -> Self {
        let text = digest(material.text.as_bytes());
        match &material.citation {
            Some(citation) => Self::Cited {
                document: citation.document_id.clone(),
                revision: citation.revision.clone(),
                start: citation.start_byte,
                end: citation.end_byte,
                text,
            },
            None => Self::Loose {
                researcher_id,
                origin: material.origin.clone(),
                title: material.title.clone(),
                text,
            },
        }
    }
}

/// `[S{n}]` 출처 번호 표.
///
/// * 키: [`Source`]. 값: 처음 본 순서로 매긴 1부터의 번호. 한 번 매긴 번호는 바꾸거나 재사용하지 않는다.
/// * 범위와 수명: 이 값을 가진 호출자. planner는 실행 하나에서 모든 항목과 재시도에 같은 표를 쓰므로,
///   항목과 재시도가 달라도 같은 자료는 같은 번호를 유지한다. 다른 호출자는 `write` 호출마다 새로 만든다.
/// * 상한: 그 수명 동안 `write`에 넘긴 서로 다른 자료의 수. 본문은 64자 해시로만 보관한다.
/// * 정리: 소유자가 값을 버릴 때 함께 사라진다. 따로 비우는 경로는 없다.
#[derive(Default)]
pub(super) struct Labels(BTreeMap<Source, usize>);

impl Labels {
    fn for_material(&mut self, researcher_id: i32, material: &Material) -> usize {
        let next = self.0.len() + 1;
        *self
            .0
            .entry(Source::of(researcher_id, material))
            .or_insert(next)
    }
}

pub(super) async fn write(
    config: &Config,
    models: &Models,
    writer_id: Option<i32>,
    query: &str,
    pairs: &[Pair],
    provided: &[(String, String)],
    labels: &mut Labels,
    output: Option<u64>,
) -> (String, WriterTrace) {
    let writer = match writer_id {
        Some(id) => config.writers.iter().find(|w| w.id == id),
        None => config.writers.iter().find(|w| w.active),
    };
    write_with_policy(
        config, models, writer, query, pairs, provided, labels, output, false,
    )
    .await
}

async fn write_with_policy(
    config: &Config,
    models: &Models,
    writer: Option<&Writer>,
    query: &str,
    pairs: &[Pair],
    provided: &[(String, String)],
    labels: &mut Labels,
    output: Option<u64>,
    refined: bool,
) -> (String, WriterTrace) {
    let mut trace = WriterTrace {
        name: writer.map_or("기본 조립", |w| w.name.as_str()).into(),
        mode: writer.map_or(WriterMode::Batch, |w| w.mode),
        ..WriterTrace::default()
    };
    if provided.is_empty()
        && !pairs
            .iter()
            .any(|p| !p.materials.is_empty() || p.error.is_some())
    {
        return (String::new(), trace);
    }
    let mut ordered = pairs.to_vec();
    ordered.sort_by_key(|pair| pair.kind == ResearcherKind::Duckduckgo);
    let batches: Vec<_> = if trace.mode == WriterMode::PerPair && !ordered.is_empty() {
        ordered.chunks(1).collect()
    } else {
        vec![ordered.as_slice()]
    };
    let mut texts = Vec::new();
    for batch in batches {
        let material = describe(config, batch, labels);
        let before = if provided.is_empty() {
            String::new()
        } else {
            format!(
                "## 사전 제공된 컨텍스트\n\n{}",
                provided
                    .iter()
                    .map(|(name, text)| format!("### {name}\n{text}"))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            )
        };
        let formatted = [before.as_str(), material.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        trace.calls += 1;
        if let Some(writer) = writer.filter(|w| w.engine == WriterEngine::Llm) {
            let prompt = if writer.prompt.is_empty() {
                "질문에 필요한 참고 컨텍스트를 작성하세요. 수치, 이름과 [S1] 같은 출처 표기를 유지하세요. 자료에 없는 결론을 만들지 마세요.\n{{query}}\n{{provided}}\n{{pairs}}"
            } else {
                &writer.prompt
            };
            let mut input = fill(
                prompt,
                &[
                    ("query", query),
                    ("pairs", &material),
                    ("pair", &material),
                    ("provided", &before),
                ],
            );
            if !prompt.contains("{{provided}}") && !before.is_empty() {
                input.push_str(&format!("\n\n{before}"));
            }
            if let Some(output) = output {
                input.push_str(&format!(
                    "\n\n최종 컨텍스트는 {output} 토큰 이하로 작성한다."
                ));
            }
            let scoped = batch.first().filter(|_| batch.len() == 1).map_or_else(
                || models.clone(),
                |pair| models.researcher(&pair.researcher),
            );
            match scoped.chat(&input, 2048).await {
                Ok(text) if refined => {
                    let mut evidence = BTreeMap::new();
                    for pair in batch {
                        for material in &pair.materials {
                            let label = labels.for_material(pair.researcher_id, material);
                            evidence.insert(label, material.text.as_str());
                        }
                    }
                    let note = verification::check(&text, &evidence, &mut trace);
                    if !note.is_empty() {
                        texts.push(note);
                    }
                }
                Ok(text) => texts.push(text),
                Err(error) => {
                    trace.errors.push(error.to_string());
                    if refined {
                        trace
                            .verification
                            .push(serde_json::json!({"status":"rejected","reason":"model-error"}));
                        continue;
                    }
                    texts.push(format!(
                        "> LLM 라이터 호출 실패. 아래는 수집 자료입니다.\n\n{formatted}"
                    ));
                }
            }
        } else {
            texts.push(formatted);
        }
    }
    (
        format!(
            "# 참고 자료\n\n질의: {query}\n\n{}",
            texts.join("\n\n---\n\n")
        )
        .trim_end()
        .into(),
        trace,
    )
}

/// 쌍 목록을 작성기 입력 문서로 바꾼다.
///
/// 쌍은 `(researcher_id, item)`으로 묶는다. 같은 조사원이라도 항목이 다르면 다른 절이 되고,
/// 같은 항목에서 재시도나 프로시저별로 쌍이 여러 개 생기면 그 쌍들의 자료 · 오류 · 프로시저를
/// 한 절에 모두 싣는다. 자료 본문은 이 호출에서 처음 나올 때만 싣고, 이후에는 번호로만 가리킨다.
/// `per_pair` 모드는 호출마다 쌍 하나를 넘기므로 각 호출의 입력은 그 자체로 완결된다.
fn describe(config: &Config, pairs: &[Pair], labels: &mut Labels) -> String {
    let mut groups: Vec<Vec<&Pair>> = Vec::new();
    for pair in pairs {
        let found = groups.iter().position(|group| {
            group[0].researcher_id == pair.researcher_id && group[0].item == pair.item
        });
        match found {
            Some(index) => groups[index].push(pair),
            None => groups.push(vec![pair]),
        }
    }
    // 이 호출에서 본문을 이미 실은 번호.
    let mut printed = BTreeSet::new();
    let mut sections = Vec::new();
    let mut web = false;
    for group in groups {
        let first = group[0];
        let is_web = first.kind == ResearcherKind::Duckduckgo;
        if is_web && !web {
            sections.push("## 웹 검색 결과\n\n공개 웹 검색에서 찾은 자료입니다. 전문 자료와 일치하는지 확인하세요.".into());
            web = true;
        }
        let heading = if is_web { "###" } else { "##" };
        let mut title = format!("{heading} 조사원: {}", first.researcher);
        if let Some(item) = &first.item {
            title.push_str(&format!(" · 항목 {item}"));
        }
        let mut lines = vec![title];
        let mut errors = BTreeSet::new();
        for error in group.iter().filter_map(|pair| pair.error.as_deref()) {
            if errors.insert(error) {
                lines.push(format!("수집 오류: {error}"));
            }
        }
        // 이 절에 이미 적은 번호. 프로시저별로 복제된 같은 자료를 절 안에서 되풀이하지 않는다.
        let mut listed = BTreeSet::new();
        for material in group.iter().flat_map(|pair| &pair.materials) {
            let label = labels.for_material(first.researcher_id, material);
            if !listed.insert(label) {
                continue;
            }
            if printed.insert(label) {
                lines.push(format!(
                    "[S{label}] {}{}\n{}",
                    material.title,
                    locate(material),
                    material.text
                ));
            } else {
                lines.push(format!("참고 자료 [S{label}] (앞에 실린 자료와 같음)"));
            }
        }
        if listed.is_empty() {
            lines.push("자료를 찾지 못했습니다.".into());
        }
        let mut linked = BTreeSet::new();
        for pair in &group {
            let key = match (pair.procedure_id, pair.procedure.as_deref()) {
                (Some(id), _) => Ok(id),
                (None, Some(name)) => Err(name),
                (None, None) => continue,
            };
            if !linked.insert(key) {
                continue;
            }
            let known = pair
                .procedure_id
                .and_then(|id| config.procedures.iter().find(|p| p.id == id));
            match (known, pair.procedure.as_deref()) {
                (Some(procedure), _) => lines.push(describe_procedure(procedure)),
                // 설정에서 사라진 프로시저도 연결 사실은 남긴다.
                (None, Some(name)) => lines.push(format!("프로시저: {name}")),
                (None, None) => {}
            }
        }
        sections.push(lines.join("\n\n"));
    }
    sections.join("\n\n")
}

/// 자료 제목 뒤에 붙일 출처 표기. 주소와, Citation이 있으면 판본과 바이트 범위를 적어
/// 제목과 본문이 같은 자료도 서로 구별되게 한다.
fn locate(material: &Material) -> String {
    let mut text = String::new();
    let origin = material.origin.as_deref().or_else(|| {
        material
            .citation
            .as_ref()
            .and_then(|citation| citation.origin.as_deref())
    });
    if let Some(origin) = origin {
        text.push_str(&format!(" ({origin})"));
    }
    if let Some(citation) = &material.citation {
        let revision: String = citation.revision.chars().take(12).collect();
        text.push_str(&format!(
            " [판본 {revision} · 바이트 {}-{}]",
            citation.start_byte, citation.end_byte
        ));
    }
    text
}

fn describe_procedure(procedure: &Procedure) -> String {
    let mut lines = vec![format!("프로시저: {}", procedure.name)];
    if !procedure.steps.is_empty() {
        lines.push(format!("볼 순서: {}", procedure.steps.join(" → ")));
    }
    if !procedure.impacts.is_empty() {
        lines.push(format!("뽑아 볼 것: {}", procedure.impacts.join(" / ")));
    }
    if !procedure.output_format.is_empty() {
        lines.push(format!("정리 형식: {}", procedure.output_format));
    }
    lines.join("\n")
}

/// Interpret only citations admitted by the evidence budget. Labels follow the
/// final excerpt order even when the router sends the pairs in a different order.
pub(super) async fn interpret(
    config: &Config,
    model: &Models,
    writer: Option<&Writer>,
    query: &str,
    pairs: &[Pair],
    citations: &[crate::domain::Citation],
    cap: Option<u64>,
    refined: bool,
) -> (String, WriterTrace) {
    let mut labels = Labels::default();
    for (index, c) in citations.iter().enumerate() {
        labels.0.insert(
            Source::Cited {
                document: c.document_id.clone(),
                revision: c.revision.clone(),
                start: c.start_byte,
                end: c.end_byte,
                text: digest(c.text.as_bytes()),
            },
            index + 1,
        );
    }
    let mut approved = Vec::new();
    for pair in pairs {
        let mut pair = pair.clone();
        pair.error = None;
        pair.materials.retain(|m| {
            m.citation
                .as_ref()
                .is_some_and(|c| c.text == m.text && citations.contains(c))
        });
        if !pair.materials.is_empty() {
            approved.push(pair);
        }
    }
    if writer.is_some_and(|w| w.engine == WriterEngine::Llm) {
        let (text, mut trace) = write_with_policy(
            config,
            model,
            writer,
            query,
            &approved,
            &[],
            &mut labels,
            cap,
            refined,
        )
        .await;
        let prefix = format!("# 참고 자료\n\n질의: {query}\n\n");
        let note = text.strip_prefix(&prefix).unwrap_or("").trim();
        if !note.is_empty() && !valid_references(note, citations.len()) {
            trace
                .errors
                .push("Missing or invalid citation in writer output".into());
        }
        return (note.to_owned(), trace);
    }
    let mut sections = BTreeMap::<(Option<String>, i32), BTreeSet<usize>>::new();
    for pair in &approved {
        if let Some(proc_id) = pair.procedure_id {
            let refs = sections.entry((pair.item.clone(), proc_id)).or_default();
            refs.extend(
                pair.materials
                    .iter()
                    .map(|m| labels.for_material(pair.researcher_id, m)),
            );
        }
    }
    let notes = sections
        .into_iter()
        .filter_map(|((item, pid), refs)| {
            let procedure = config
                .procedures
                .iter()
                .find(|p| p.id == pid && p.enabled)?;
            let sources = refs
                .iter()
                .map(|n| format!("[S{n}]"))
                .collect::<Vec<_>>()
                .join(" ");
            Some(format!(
                "{} {sources}\n{}",
                item.unwrap_or_default(),
                describe_procedure(procedure)
            ))
        })
        .collect::<Vec<_>>();
    let trace = WriterTrace {
        name: writer.map_or_else(|| "프로시저".into(), |w| w.name.clone()),
        mode: writer.map_or(WriterMode::Batch, |w| w.mode),
        errors: vec![],
        verification: vec![],
        calls: if writer.is_none() {
            0
        } else if writer.is_some_and(|w| w.mode == WriterMode::PerPair) {
            approved.len()
        } else {
            usize::from(!approved.is_empty())
        },
    };
    (notes.join("\n\n"), trace)
}

fn valid_references(note: &str, count: usize) -> bool {
    let number = |s: &str| {
        let digits = s.trim().strip_prefix('S')?;
        digits.chars().all(|c| c.is_ascii_digit()).then_some(())?;
        digits
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=count).contains(n))
    };
    note.contains("[S")
        && note.split("[S").skip(1).all(|tail| {
            let Some((ids, _)) = tail.split_once(']') else {
                return false;
            };
            format!("S{ids}").split(',').all(|entry| {
                if let Some((a, b)) = entry.split_once(['-', '–']) {
                    matches!((number(a), number(b)), (Some(i), Some(j)) if i <= j)
                } else {
                    number(entry).is_some()
                }
            })
        })
}

pub(super) fn fit(text: String, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut parts = Vec::new();
    let mut used = 0;
    for part in text.split("\n\n") {
        if used + part.len() <= max_bytes {
            parts.push(part);
            used += part.len() + 2;
        }
    }
    if parts.is_empty() {
        let mut end = max_bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        return (text[..end].to_owned(), true);
    }
    (parts.join("\n\n"), true)
}

#[cfg(test)]
mod tests {
    use super::super::{Ai, Writer};
    use super::*;
    use crate::domain::Citation;

    #[test]
    fn writer_reference_lists_and_ranges_must_be_in_bounds() {
        assert!(valid_references("[S1, S3] [S1–S2] [S3]", 3));
        for bad in [
            "none", "[S1, S4]", "[S0]", "[S1-S5]", "[S3-S2]", "[S1", "[Sx]",
        ] {
            assert!(!valid_references(bad, 3));
        }
    }

    fn loose(title: &str, text: &str, origin: Option<&str>) -> Material {
        Material {
            title: title.into(),
            text: text.into(),
            origin: origin.map(Into::into),
            score: None,
            citation: None,
        }
    }

    fn cited(title: &str, text: &str, document: &str, revision: &str, start: usize) -> Material {
        Material {
            title: title.into(),
            text: text.into(),
            origin: None,
            score: None,
            citation: Some(Citation {
                document_id: document.into(),
                revision: revision.into(),
                title: title.into(),
                origin: None,
                start_byte: start,
                end_byte: start + text.len(),
                text: text.into(),
            }),
        }
    }

    fn pair(
        researcher_id: i32,
        item: Option<&str>,
        procedure_id: Option<i32>,
        materials: Vec<Material>,
    ) -> Pair {
        Pair {
            researcher_id,
            researcher: format!("조사원{researcher_id}"),
            kind: ResearcherKind::Documents,
            procedure: procedure_id.map(|id| format!("절차{id}")),
            procedure_id,
            materials,
            error: None,
            item: item.map(Into::into),
        }
    }

    fn procedure(id: i32, name: &str) -> Procedure {
        Procedure {
            id,
            name: name.into(),
            enabled: true,
            applies_when: vec![],
            steps: vec!["목차".into()],
            impacts: vec![],
            output_format: String::new(),
        }
    }

    fn config() -> Config {
        Config {
            procedures: vec![procedure(1, "규정 대조"), procedure(2, "수치 확인")],
            ..Config::default()
        }
    }

    #[test]
    fn next_item_of_the_same_researcher_keeps_its_own_material() {
        let pairs = [
            pair(1, Some("i1"), Some(1), vec![loose("A", "alpha", None)]),
            pair(1, Some("i2"), Some(1), vec![loose("B", "beta", None)]),
        ];
        let text = describe(&config(), &pairs, &mut Labels::default());
        assert!(text.contains("## 조사원: 조사원1 · 항목 i1"), "{text}");
        assert!(text.contains("## 조사원: 조사원1 · 항목 i2"), "{text}");
        assert!(text.contains("[S1] A\nalpha"), "{text}");
        assert!(text.contains("[S2] B\nbeta"), "{text}");
        assert_eq!(text.matches("프로시저: 규정 대조").count(), 2, "{text}");
    }

    #[test]
    fn retry_pairs_of_the_same_item_are_merged_without_repeating() {
        let mut retry = pair(
            1,
            Some("i1"),
            Some(1),
            vec![loose("A", "alpha", None), loose("C", "gamma", None)],
        );
        retry.error = Some("timeout".into());
        let pairs = [
            pair(1, Some("i1"), Some(1), vec![loose("A", "alpha", None)]),
            pair(1, Some("i1"), Some(2), vec![loose("A", "alpha", None)]),
            retry,
        ];
        let text = describe(&config(), &pairs, &mut Labels::default());
        assert_eq!(text.matches("## 조사원").count(), 1, "{text}");
        assert_eq!(text.matches("alpha").count(), 1, "{text}");
        assert!(text.contains("[S2] C\ngamma"), "{text}");
        assert!(text.contains("수집 오류: timeout"), "{text}");
        assert!(!text.contains("참고 자료"), "{text}");
        assert!(!text.contains("자료를 찾지 못했습니다"), "{text}");
        assert_eq!(text.matches("프로시저: 규정 대조").count(), 1, "{text}");
        assert_eq!(text.matches("프로시저: 수치 확인").count(), 1, "{text}");
    }

    #[test]
    fn material_repeated_across_items_is_referenced_by_label() {
        let pairs = [
            pair(1, Some("i1"), None, vec![loose("A", "alpha", None)]),
            pair(1, Some("i2"), None, vec![loose("A", "alpha", None)]),
        ];
        let text = describe(&config(), &pairs, &mut Labels::default());
        assert_eq!(text.matches("alpha").count(), 1, "{text}");
        let second = text.split("· 항목 i2").nth(1).unwrap();
        assert!(second.contains("참고 자료 [S1]"), "{text}");
        assert!(!second.contains("자료를 찾지 못했습니다"), "{text}");
    }

    #[test]
    fn same_title_and_text_from_different_origins_get_distinct_labels() {
        let pairs = [pair(
            1,
            None,
            None,
            vec![
                loose("Guide", "same", Some("https://a.example")),
                loose("Guide", "same", Some("https://b.example")),
            ],
        )];
        let text = describe(&config(), &pairs, &mut Labels::default());
        assert!(
            text.contains("[S1] Guide (https://a.example)\nsame"),
            "{text}"
        );
        assert!(
            text.contains("[S2] Guide (https://b.example)\nsame"),
            "{text}"
        );
    }

    #[test]
    fn same_title_and_text_from_other_revision_or_range_get_distinct_labels() {
        let pairs = [pair(
            1,
            None,
            None,
            vec![
                cited("Guide", "same text", "doc:1", "r1", 0),
                cited("Guide", "same text", "doc:1", "r2", 0),
                cited("Guide", "same text", "doc:1", "r1", 100),
                cited("Guide", "same text", "doc:2", "r1", 0),
            ],
        )];
        let text = describe(&config(), &pairs, &mut Labels::default());
        assert!(
            text.contains("[S1] Guide [판본 r1 · 바이트 0-9]\nsame text"),
            "{text}"
        );
        assert!(
            text.contains("[S2] Guide [판본 r2 · 바이트 0-9]\nsame text"),
            "{text}"
        );
        assert!(
            text.contains("[S3] Guide [판본 r1 · 바이트 100-109]\nsame text"),
            "{text}"
        );
        assert!(
            text.contains("[S4] Guide [판본 r1 · 바이트 0-9]\nsame text"),
            "{text}"
        );
        assert_eq!(text.matches("same text").count(), 4, "{text}");
    }

    #[test]
    fn same_citation_from_two_researchers_shares_one_label() {
        let pairs = [
            pair(
                1,
                None,
                None,
                vec![cited("Guide", "body", "doc:1", "r1", 0)],
            ),
            pair(
                2,
                None,
                None,
                vec![cited("Guide", "body", "doc:1", "r1", 0)],
            ),
        ];
        let text = describe(&config(), &pairs, &mut Labels::default());
        assert_eq!(text.matches("\nbody").count(), 1, "{text}");
        assert!(text.contains("참고 자료 [S1]"), "{text}");
        assert!(!text.contains("[S2]"), "{text}");
    }

    #[test]
    fn labels_persist_across_calls_and_each_call_is_self_contained() {
        let mut labels = Labels::default();
        let first = describe(
            &config(),
            &[pair(1, Some("i1"), None, vec![loose("A", "alpha", None)])],
            &mut labels,
        );
        let retried = describe(
            &config(),
            &[pair(
                1,
                Some("i1"),
                None,
                vec![loose("B", "beta", None), loose("A", "alpha", None)],
            )],
            &mut labels,
        );
        assert!(first.contains("[S1] A\nalpha"), "{first}");
        assert!(retried.contains("[S2] B\nbeta"), "{retried}");
        assert!(retried.contains("[S1] A\nalpha"), "{retried}");
    }

    #[test]
    fn procedure_missing_from_config_is_still_reported() {
        let mut gone = pair(1, None, Some(9), vec![loose("A", "alpha", None)]);
        gone.procedure = Some("옛 절차".into());
        let text = describe(&config(), &[gone], &mut Labels::default());
        assert!(text.contains("프로시저: 옛 절차"), "{text}");
    }

    fn template(mode: WriterMode) -> Config {
        Config {
            writers: vec![Writer {
                id: 1,
                name: "템플릿".into(),
                engine: WriterEngine::Template,
                mode,
                prompt: String::new(),
                active: true,
            }],
            ..config()
        }
    }

    fn items() -> [Pair; 3] {
        [
            pair(1, Some("i1"), Some(1), vec![loose("A", "alpha", None)]),
            pair(1, Some("i2"), Some(1), vec![loose("B", "beta", None)]),
            pair(1, Some("i2"), Some(2), vec![loose("A", "alpha", None)]),
        ]
    }

    #[tokio::test]
    async fn batch_mode_keeps_every_item_of_the_same_researcher() {
        let models = Models::new(Ai::default(), String::new(), String::new()).unwrap();
        let (context, trace) = write(
            &template(WriterMode::Batch),
            &models,
            None,
            "q",
            &items(),
            &[],
            &mut Labels::default(),
            None,
        )
        .await;
        assert_eq!(trace.calls, 1);
        assert!(context.contains("[S1] A\nalpha"), "{context}");
        assert!(context.contains("[S2] B\nbeta"), "{context}");
        assert!(context.contains("참고 자료 [S1]"), "{context}");
        assert_eq!(context.matches("alpha").count(), 1, "{context}");
    }

    #[tokio::test]
    async fn per_pair_mode_writes_each_pair_with_its_own_material() {
        let models = Models::new(Ai::default(), String::new(), String::new()).unwrap();
        let (context, trace) = write(
            &template(WriterMode::PerPair),
            &models,
            None,
            "q",
            &items(),
            &[],
            &mut Labels::default(),
            None,
        )
        .await;
        assert_eq!(trace.calls, 3);
        assert_eq!(context.matches("[S1] A\nalpha").count(), 2, "{context}");
        assert_eq!(context.matches("[S2] B\nbeta").count(), 1, "{context}");
        assert!(!context.contains("참고 자료 [S"), "{context}");
    }
}
