use super::{
    model::fill, Config, Material, Models, Pair, ResearcherKind, WriterEngine, WriterMode,
    WriterTrace,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Labels(BTreeMap<(i32, String, String), usize>);

impl Labels {
    fn for_material(&mut self, id: i32, material: &Material) -> usize {
        let next = self.0.len() + 1;
        *self
            .0
            .entry((id, material.title.clone(), material.text.clone()))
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
                Ok(text) => texts.push(text),
                Err(error) => {
                    trace.errors.push(error.to_string());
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

fn describe(config: &Config, pairs: &[Pair], labels: &mut Labels) -> String {
    let mut seen = BTreeSet::new();
    let mut sections = Vec::new();
    let mut done = BTreeSet::new();
    let mut web = false;
    for pair in pairs {
        if !done.insert(pair.researcher_id) {
            continue;
        }
        let is_web = pair.kind == ResearcherKind::Duckduckgo;
        if is_web && !web {
            sections.push("## 웹 검색 결과\n\n공개 웹 검색에서 찾은 자료입니다. 전문 자료와 일치하는지 확인하세요.".into());
            web = true;
        }
        let heading = if is_web { "###" } else { "##" };
        let mut lines = vec![format!("{heading} 조사원: {}", pair.researcher)];
        if let Some(error) = &pair.error {
            lines.push(format!("수집 오류: {error}"));
        }
        if pair.materials.is_empty() {
            lines.push("자료를 찾지 못했습니다.".into());
        }
        for material in &pair.materials {
            let label = labels.for_material(pair.researcher_id, material);
            if seen.insert((pair.researcher_id, label)) {
                let location = material
                    .origin
                    .as_ref()
                    .map_or(String::new(), |url| format!(" ({url})"));
                lines.push(format!(
                    "[S{label}] {}{location}\n{}",
                    material.title, material.text
                ));
            } else {
                lines.push(format!("참고 자료 [S{label}]"));
            }
        }
        for p in pairs
            .iter()
            .filter(|p| p.researcher_id == pair.researcher_id)
        {
            if let Some(proc) = config
                .procedures
                .iter()
                .find(|procedure| Some(procedure.id) == p.procedure_id)
            {
                let mut lines_for_procedure = vec![format!("프로시저: {}", proc.name)];
                if !proc.steps.is_empty() {
                    lines_for_procedure.push(format!("볼 순서: {}", proc.steps.join(" → ")));
                }
                if !proc.impacts.is_empty() {
                    lines_for_procedure.push(format!("뽑아 볼 것: {}", proc.impacts.join(" / ")));
                }
                if !proc.output_format.is_empty() {
                    lines_for_procedure.push(format!("정리 형식: {}", proc.output_format));
                }
                lines.push(lines_for_procedure.join("\n"));
            }
        }
        sections.push(lines.join("\n\n"));
    }
    sections.join("\n\n")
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
