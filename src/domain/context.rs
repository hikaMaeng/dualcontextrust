use super::{workspace::RunSource, Answer, Citation, Coverage, Document, Query};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::OnceLock};

const MAX_CC_PER_SPAN: usize = 1024;
const MAX_EVIDENCE: usize = 64;
const MAX_SCOPE: usize = 32;

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Need {
    query: Query,
    terms: BTreeSet<String>,
    explicit_versions: BTreeSet<String>,
    active: bool,
}

impl Need {
    pub(super) fn new(query: Query) -> Self {
        let explicit_versions = versions(&query.query);
        let lowered = query.query.to_lowercase();
        let active = explicit_versions.is_empty() && deployment_words(&lowered);
        let terms = concepts(&lowered)
            .into_iter()
            .filter(|item| {
                !is_version(item)
                    && ![
                        "version",
                        "release",
                        "active",
                        "production",
                        "deployed",
                        "current",
                        "운영",
                        "버전",
                        "현재",
                        "배포",
                        "what",
                        "how",
                        "much",
                        "the",
                        "is",
                        "does",
                        "are",
                        "which",
                        "and",
                        "for",
                        "of",
                        "in",
                        "a",
                        "its",
                    ]
                    .contains(&item.as_str())
            })
            .collect();
        Self {
            query,
            terms,
            explicit_versions,
            active,
        }
    }

    pub(super) fn query(&self) -> &str {
        &self.query.query
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Passage {
    quotation: Citation,
    heading: Option<Citation>,
    versions: BTreeSet<String>,
    score: usize,
}

impl Passage {
    pub(super) fn model_quote(&self) -> &str {
        &self.quotation.text
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Retrieved {
    pub(super) need: Need,
    pub(super) scopes: Vec<Passage>,
    pub(super) evidence: Vec<Passage>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Scope {
    pub(super) need: Need,
    active_versions: BTreeSet<String>,
    proofs: Vec<Citation>,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '.')
        .map(|token| token.trim_matches('.'))
        .filter(|token| !token.is_empty())
}

fn matches_korean_particle(term: &str, text: &str) -> bool {
    const PARTICLES: &[&str] = &[
        "은", "는", "이", "가", "을", "를", "의", "에", "도", "과", "와", "로", "으로", "에서",
        "에게", "만", "까지", "부터",
    ];
    term.chars().count() >= 2
        && term.chars().all(|ch| ('가'..='힣').contains(&ch))
        && words(text).any(|word| {
            word.strip_prefix(term)
                .is_some_and(|suffix| PARTICLES.contains(&suffix))
        })
}

fn versions(text: &str) -> BTreeSet<String> {
    words(text)
        .filter_map(|token| {
            // Keep the version before a Korean particle such as v3이.
            let version = token
                .find(|c: char| !c.is_ascii())
                .map_or(token, |at| &token[..at]);
            let normalized = version.to_ascii_lowercase();
            is_version(&normalized).then_some(normalized)
        })
        .collect()
}

fn is_version(word: &str) -> bool {
    word.strip_prefix('v').is_some_and(|digits| {
        !digits.is_empty()
            && digits
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn contains_any(text: &str, values: &[&str]) -> bool {
    values.iter().any(|value| text.contains(value))
}

fn deployment_words(text: &str) -> bool {
    words(text).any(|word| {
        matches!(
            word,
            "active" | "current" | "production" | "deployed" | "live"
        )
    }) || contains_any(text, &["운영", "현재", "배포"])
}

fn concepts(text: &str) -> BTreeSet<String> {
    let mut terms = BTreeSet::new();
    for word in words(text) {
        let concept = match word {
            "upload" | "uploads" | "uploading" | "uploaded" => "upload",
            "files" | "file" => "file",
            "max" | "maximum" | "limit" | "limits" | "size" | "sizes" | "capacity" => "limit",
            "retains" | "retained" | "retention" | "retain" => "retention",
            _ if contains_any(word, &["업로드"]) => "upload",
            _ if contains_any(word, &["파일"]) => "file",
            _ if contains_any(word, &["크기", "최대", "한도", "용량", "제한"]) => "limit",
            _ if contains_any(word, &["보존", "유지", "보관"]) => "retention",
            _ if contains_any(word, &["운영", "배포", "현재", "버전"]) => "",
            _ => word,
        };
        if concept.chars().count() > 1 {
            terms.insert(concept.to_owned());
        }
    }
    terms
}

fn source_span(document: &Document, start: usize, raw: &str) -> Option<Citation> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CC_PER_SPAN {
        return None;
    }
    let start_byte = start + raw.len() - raw.trim_start().len();
    Some(Citation {
        document_id: document.id.clone(),
        revision: document.revision.clone(),
        title: document.title.clone(),
        origin: document.origin.clone(),
        start_byte,
        end_byte: start_byte + trimmed.len(),
        text: trimmed.to_owned(),
    })
}

fn segments(line: &str) -> impl Iterator<Item = (usize, &str)> {
    let punctuation = !line.trim_start().starts_with('|');
    let boundaries = line
        .char_indices()
        .filter_map(move |(at, character)| {
            if punctuation && matches!(character, '.' | '!' | '?') {
                let end = at + character.len_utf8();
                if line[end..].starts_with(char::is_whitespace) {
                    return Some(end);
                }
            }
            None
        })
        .chain(std::iter::once(line.len()));
    boundaries.scan(0, move |start, end| {
        let span = (*start, &line[*start..end]);
        *start = end;
        Some(span)
    })
}

fn table_separator(line: &str) -> bool {
    line.starts_with('|')
        && line.contains('-')
        && line
            .bytes()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

fn scope_assertion(text: &str, versions: &BTreeSet<String>) -> bool {
    versions.len() == 1
        && !text.trim_start().starts_with('|')
        && deployment_words(text)
        && !contains_any(
            text,
            &[
                " not ",
                "previous",
                "retired",
                " will ",
                " planned ",
                "예전",
                "아니",
                "예정",
                "과거",
            ],
        )
        && (contains_any(
            text,
            &[
                "version is ",
                "version: ",
                "release is ",
                "release: ",
                " is deployed",
                " runs ",
                "버전은",
                "버전이",
                "운영판은",
                "배포판은",
            ],
        ) || versions.iter().any(|version| {
            text.trim_end_matches(['.', ' ', '\r', '\n'])
                .ends_with(&format!(": {version}"))
        }))
}

fn rank_passages(passages: &mut [Passage]) {
    passages.sort_by(|a, b| {
        b.score.cmp(&a.score).then_with(|| {
            let key = |p: &Passage| p.quotation.start_byte;
            a.quotation
                .document_id
                .cmp(&b.quotation.document_id)
                .then_with(|| a.quotation.revision.cmp(&b.quotation.revision))
                .then_with(|| key(a).cmp(&key(b)))
        })
    });
}

pub(super) fn source_candidates(query: &str, documents: &[Document]) -> Vec<(Citation, usize)> {
    let query = query.to_lowercase();
    let need = Need::new(Query {
        query: query.clone(),
        effort: super::Effort::Light,
        size: None,
    });
    let wanted_versions = versions(&query);
    let mut found = Vec::new();
    for document in documents {
        let mut offset = 0;
        for line in document.text.split_inclusive('\n') {
            for (start, fragment) in segments(line) {
                let lower = fragment.to_lowercase();
                let indexed = concepts(&lower);
                let scope = versions(&lower);
                let version = !wanted_versions.is_disjoint(&scope);
                if !wanted_versions.is_empty() && !scope.is_empty() && !version {
                    continue;
                }
                let deployment = need.active
                    && need.terms.is_empty()
                    && scope.len() == 1
                    && deployment_words(&lower)
                    && contains_any(&lower, &["version", "release", "버전", "운영판", "배포판"]);
                let overlap = need
                    .terms
                    .iter()
                    .filter(|term| indexed.contains(*term) || matches_korean_particle(term, &lower))
                    .count();
                if overlap > 0 || version || deployment {
                    if let Some(citation) = source_span(document, offset + start, fragment) {
                        let environment = ["production", "sandbox"]
                            .iter()
                            .any(|scope| query.contains(scope) && lower.contains(scope));
                        found.push((
                            citation,
                            overlap
                                + usize::from(version || deployment) * 8
                                + usize::from(environment) * 3,
                        ));
                    }
                }
            }
            offset += line.len();
        }
    }
    found.sort_by(|(a, score_a), (b, score_b)| {
        score_b
            .cmp(score_a)
            .then_with(|| a.document_id.cmp(&b.document_id))
            .then_with(|| a.start_byte.cmp(&b.start_byte))
    });
    found.truncate(MAX_EVIDENCE);
    found
}

fn find_scopes(documents: &[Document]) -> Vec<Passage> {
    let mut scopes = Vec::new();
    let mut observed_versions = BTreeSet::new();
    for document in documents {
        let mut offset = 0;
        for line in document.text.split_inclusive('\n') {
            for (local_start, segment) in segments(line) {
                if segment.len() > MAX_CC_PER_SPAN + 16 {
                    continue;
                }
                let lowered = segment.to_lowercase();
                if !deployment_words(&lowered) {
                    continue;
                }
                let version_keys = versions(&lowered);
                if scope_assertion(&lowered, &version_keys) {
                    if let Some(quotation) = source_span(document, offset + local_start, segment) {
                        if version_keys
                            .iter()
                            .any(|version| observed_versions.insert(version.clone()))
                        {
                            scopes.push(Passage {
                                quotation,
                                heading: None,
                                versions: version_keys,
                                score: 1,
                            });
                            if scopes.len() == MAX_SCOPE {
                                return scopes;
                            }
                        }
                    }
                }
            }
            offset += line.len();
        }
    }
    scopes
}

pub(super) fn retrieve(need: Need, documents: &[Document]) -> Retrieved {
    retrieve_for_source(need, documents, RunSource::Api)
}

pub(super) fn retrieve_for_source(
    need: Need,
    documents: &[Document],
    source: RunSource,
) -> Retrieved {
    let mut evidence = Vec::new();
    let mut scopes = if need.active {
        find_scopes(documents)
    } else {
        Vec::new()
    };
    rank_passages(&mut scopes);
    if need.active && (scopes.len() != 1 || need.terms.is_empty()) {
        return Retrieved {
            need,
            scopes,
            evidence,
        };
    }
    let required_versions = scopes
        .first()
        .map_or(&need.explicit_versions, |scope| &scope.versions);
    for document in documents {
        // An exact title can locate an integration document, but only its original
        // text can satisfy the coverage check or supply a citation.
        let title_match = source == RunSource::Integration
            && document
                .title
                .trim()
                .eq_ignore_ascii_case(need.query().trim());
        let match_particles =
            source == RunSource::Integration || document.id.starts_with("legacy.");
        let mut offset = 0;
        let mut previous_line = None;
        let mut heading = None;
        for line in document.text.split_inclusive('\n') {
            let trimmed = line.trim();
            if table_separator(trimmed) {
                heading = previous_line.take();
                offset += line.len();
                continue;
            }
            if !trimmed.starts_with('|') {
                heading = None;
            }
            previous_line = trimmed
                .starts_with('|')
                .then(|| source_span(document, offset, line))
                .flatten();
            for (local_start, segment) in segments(line) {
                let trimmed = segment.trim();
                if trimmed.is_empty() || trimmed.len() > MAX_CC_PER_SPAN {
                    continue;
                }
                let lowered = trimmed.to_lowercase();
                let version_keys = versions(&lowered);
                if !required_versions.is_empty() && required_versions.is_disjoint(&version_keys) {
                    continue;
                }
                let mut indexed = concepts(&lowered);
                if let Some(heading) = &heading {
                    indexed.extend(concepts(&heading.text.to_lowercase()));
                }
                let body_score = need
                    .terms
                    .iter()
                    .filter(|term| {
                        indexed.contains(*term)
                            || match_particles && matches_korean_particle(term, &lowered)
                    })
                    .count();
                let score = body_score + usize::from(title_match) * (need.terms.len() + 1);
                let domain_matches = ["upload", "retention"]
                    .iter()
                    .all(|subject| !need.terms.contains(*subject) || indexed.contains(*subject));
                let file_matches = !need.terms.contains("file")
                    || indexed.contains("file")
                    || need.terms.contains("upload") && indexed.contains("upload");
                let quantity_matches = !need.terms.contains("limit") || indexed.contains("limit");
                if domain_matches
                    && file_matches
                    && quantity_matches
                    && (score > 0 || !need.explicit_versions.is_empty() && need.terms.is_empty())
                {
                    if let Some(quotation) = source_span(document, offset + local_start, segment) {
                        evidence.push(Passage {
                            quotation,
                            heading: heading.clone(),
                            versions: version_keys,
                            score,
                        });
                    }
                    if evidence.len() == MAX_EVIDENCE * 2 {
                        rank_passages(&mut evidence);
                        evidence.truncate(MAX_EVIDENCE);
                    }
                }
            }
            offset += line.len();
        }
    }
    rank_passages(&mut evidence);
    evidence.truncate(MAX_EVIDENCE);
    Retrieved {
        need,
        scopes,
        evidence,
    }
}

pub(super) fn scope(need: Need, scopes: Vec<Passage>) -> Scope {
    // Keep all distinct observed versions in the candidate set so conflicting
    // scope assertions cannot silently win through lexicographic ordering.
    let active_versions = scopes
        .iter()
        .flat_map(|p| p.versions.iter().cloned())
        .collect();
    let mut seen = BTreeSet::new();
    let proofs = scopes
        .into_iter()
        .filter(|passage| passage.versions.iter().any(|v| seen.insert(v.clone())))
        .map(|passage| passage.quotation)
        .collect();
    Scope {
        need,
        active_versions,
        proofs,
    }
}

fn render(citations: &[Citation]) -> String {
    citations
        .iter()
        .enumerate()
        .map(|(index, quote)| {
            let title = quote.title.replace(['\r', '\n'], " ");
            format!(
                "[{}] {} ({}@{}, UTF-8 {}–{})\n{}",
                index + 1,
                title,
                quote.document_id,
                quote.revision,
                quote.start_byte,
                quote.end_byte,
                quote.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn add_all(citations: &mut Vec<Citation>, additions: Vec<Citation>, max_bytes: usize) -> bool {
    let saved = citations.len();
    for quote in additions {
        if !citations.contains(&quote) {
            citations.push(quote);
        }
    }
    if render(citations).len() > max_bytes {
        citations.truncate(saved);
        return false;
    }
    true
}

pub(super) fn pack(scope: Scope, evidence: Vec<Passage>) -> Answer {
    let need = &scope.need;
    let max_bytes = need.query.size.map_or(24_000, super::Size::max_bytes);
    let mut citations = Vec::new();
    let mut missing = Vec::new();
    let mut targets = need.explicit_versions.clone();
    if need.active {
        if scope.active_versions.len() != 1 {
            missing.push(if scope.active_versions.is_empty() {
                "Current deployment version was not found.".into()
            } else {
                "Sources disagree about the current deployment version.".into()
            });
            add_all(&mut citations, scope.proofs, max_bytes);
            return finish(citations, missing);
        }
        targets = scope.active_versions;
        if !add_all(&mut citations, scope.proofs, max_bytes) {
            missing.push("The requested size could not contain the deployment evidence.".into());
            return finish(citations, missing);
        }
        if need.terms.is_empty() {
            return finish(citations, missing);
        }
    }

    let mut represented = BTreeSet::new();
    let mut selected = 0;
    let mut represented_passages = Vec::new();
    // Cover each applicable version before adding secondary evidence.
    let ordered = targets
        .iter()
        .filter_map(|target| evidence.iter().position(|p| p.versions.contains(target)))
        .chain(0..evidence.len());
    let mut seen_positions = BTreeSet::new();
    for position in ordered {
        let passage = &evidence[position];
        if selected == need.query.effort.citation_limit() {
            break;
        }
        if !seen_positions.insert(position)
            || !targets.is_empty() && targets.is_disjoint(&passage.versions)
        {
            continue;
        }
        let mut group = Vec::new();
        group.extend(passage.heading.clone());
        group.push(passage.quotation.clone());
        let before = citations.len();
        if add_all(&mut citations, group, max_bytes) && citations.len() > before {
            represented.extend(passage.versions.iter().cloned());
            selected += 1;
            represented_passages.push(passage);
        }
    }
    if selected == 0 && targets.is_empty() {
        missing.push(
            "No original passage matched the information need within the context budget.".into(),
        );
    }
    for target in targets.difference(&represented) {
        missing.push(format!(
            "No matching passage for {target} fit in the context."
        ));
    }
    if selected > 0 {
        let clauses = need
            .query
            .query
            .split(['?', '？', ';', '\n'])
            .map(str::trim)
            .filter(|clause| !clause.is_empty());
        missing.extend(
            clauses
                .filter(|clause| {
                    let query = Query {
                        query: (*clause).into(),
                        ..need.query.clone()
                    };
                    let requirement = Need::new(query);
                    !requirement.terms.is_empty()
                        && !represented_passages
                            .iter()
                            .any(|passage| supports_requirement(&requirement, passage))
                })
                .map(|clause| format!("No verified passage answers: {clause}.")),
        );
    }
    finish(citations, missing)
}

fn supports_requirement(need: &Need, passage: &Passage) -> bool {
    if !need.explicit_versions.is_empty() && need.explicit_versions.is_disjoint(&passage.versions) {
        return false;
    }
    let heading = passage
        .heading
        .as_ref()
        .map_or("", |quote| quote.text.as_str());
    let text = format!("{heading}\n{}", passage.quotation.text).to_lowercase();
    let evidence = concepts(&text);
    let matched = need.terms.iter().all(|term| {
        evidence.contains(term)
            || term == "file" && evidence.contains("upload")
            || matches_korean_particle(term, &text)
    });
    if !matched {
        return false;
    }
    let measure = need.terms.contains("retention")
        || need.terms.contains("limit") && need.terms.contains("upload");
    if !measure {
        return true;
    }
    static MEASURE: OnceLock<Regex> = OnceLock::new();
    let measure = MEASURE.get_or_init(|| Regex::new(r"(?i)(?:^|[^0-9a-z])\d+(?:[.,]\d+)?\s*(?:days?|hours?|months?|years?|weeks?|[kmgt]i?b|bytes?|일|시간|개월|주|년|바이트)").unwrap());
    measure.is_match(&text)
}

fn finish(citations: Vec<Citation>, missing: Vec<String>) -> Answer {
    let coverage = if citations.is_empty() {
        Coverage::None
    } else if !missing.is_empty() {
        Coverage::Partial
    } else {
        Coverage::Ok
    };
    Answer {
        context: render(&citations),
        coverage,
        citations,
        missing,
    }
}

#[cfg(test)]
mod korean_particle_tests {
    use super::*;

    fn lookup(query: &str, source: RunSource) -> Answer {
        let document = Document {
            id: "guide-001".into(),
            revision: "1".into(),
            title: "주문 취소 규칙".into(),
            text: "결제 후 24시간 안에는 주문을 취소할 수 있습니다.".into(),
            origin: Some("docs/guide.md".into()),
        };
        let need = Need::new(Query {
            query: query.into(),
            effort: crate::domain::Effort::Light,
            size: Some(crate::domain::Size::Small),
        });
        let found = retrieve_for_source(need, &[document], source);
        pack(scope(found.need, found.scopes), found.evidence)
    }

    #[test]
    fn integration_locates_titles_without_treating_metadata_as_a_verified_answer() {
        let title = "주문 취소 규칙";
        let answer = lookup(title, RunSource::Integration);
        assert_eq!(answer.coverage, Coverage::Partial);
        assert_eq!(answer.citations.len(), 1);
        let citation = &answer.citations[0];
        assert_eq!(citation.document_id, "guide-001");
        assert_eq!(citation.revision, "1");
        assert_eq!(
            citation.text,
            "결제 후 24시간 안에는 주문을 취소할 수 있습니다."
        );
        assert_eq!(citation.start_byte, 0);
        assert_eq!(citation.end_byte, citation.text.len());
        assert_eq!(lookup(title, RunSource::Mcp).coverage, Coverage::None);
    }

    #[test]
    fn integration_matches_terms_with_particles_and_preserves_body_and_negative_matches() {
        for query in ["주문", "결제 후 24시간"] {
            assert_eq!(lookup(query, RunSource::Integration).coverage, Coverage::Ok);
        }
        assert_eq!(
            lookup("결제 후 24시간", RunSource::Mcp).coverage,
            Coverage::Ok
        );
        assert_eq!(lookup("주문", RunSource::Mcp).coverage, Coverage::None);
        assert_eq!(
            lookup("온도 측정", RunSource::Integration).coverage,
            Coverage::None
        );
    }

    #[test]
    fn accepts_an_attached_particle_but_not_an_unrelated_suffix() {
        assert!(matches_korean_particle(
            "배임죄",
            "배임죄가 적용되는지 판단한다."
        ));
        assert!(!matches_korean_particle(
            "배임죄",
            "배임죄형은 다른 토큰이다."
        ));
        assert!(!matches_korean_particle("file", "file가"));
    }
}
