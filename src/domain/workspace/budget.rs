use super::{Models, Pair};
use crate::{
    domain::Size,
    tokenizer::{count, fit},
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Limits {
    window: u64,
    reserve: u64,
    pub root: u64,
    pub node: u64,
    reasoning: u64,
    frame: u64,
    input: u64,
}

impl Limits {
    pub fn new(window: usize) -> Option<Self> {
        if window == 0 {
            return None;
        }
        let window = window as u64;
        let reserve = window * 33 / 100;
        let reasoning = 8000.min(reserve / 4);
        let frame = 1000.min(reserve / 8);
        Some(Self {
            window,
            reserve,
            reasoning,
            frame,
            root: window - reserve - frame,
            input: window - reasoning,
            node: reserve - reasoning,
        })
    }

    pub fn share(self, needs: usize) -> u64 {
        300.max(self.root / (1 + needs as u64))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Budget {
    pub limits: Option<Limits>,
    pub size: Option<Size>,
    pub caps: BTreeMap<String, u64>,
    fits: Vec<Value>,
    dropped_fits: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
}

impl Budget {
    pub fn new(limits: Option<Limits>, size: Option<Size>) -> Self {
        Self {
            limits,
            size,
            caps: BTreeMap::new(),
            fits: Vec::new(),
            dropped_fits: 0,
            original: None,
        }
    }

    fn report(&mut self, entry: Value) {
        if self.fits.len() < 300 {
            self.fits.push(entry);
        } else {
            self.dropped_fits += 1;
        }
    }

    pub fn prepare_pairs(&mut self, node: &str, pairs: &[Pair], needs: usize) -> Vec<Pair> {
        let Some(limits) = self.limits else {
            return pairs.to_vec();
        };
        let unique = pairs
            .iter()
            .map(|pair| (pair.researcher_id, pair))
            .collect::<BTreeMap<_, _>>();
        let share = limits.share(needs) / unique.len().max(1) as u64;
        let mut trimmed = BTreeMap::new();
        for (id, pair) in unique {
            let measurements = pair
                .materials
                .iter()
                .map(|material| count(&format!("{}\n{}", material.title, material.text)))
                .collect::<Vec<_>>();
            let before = measurements.iter().sum::<u64>();
            if before <= share {
                continue;
            }
            let mut kept = Vec::new();
            let mut used = 0;
            for (material, tokens) in pair.materials.iter().zip(measurements) {
                if used + tokens <= share {
                    kept.push(material.clone());
                    used += tokens;
                    continue;
                }
                let room = share.saturating_sub(used + count(&material.title) + 3);
                let (cut, _) = fit(&material.text, room);
                if !cut.is_empty() {
                    let mut material = material.clone();
                    material.text = cut;
                    used += count(&format!("{}\n{}", material.title, material.text));
                    kept.push(material);
                }
                break;
            }
            self.report(json!({"node":node,"kind":"materials","researcher":pair.researcher,"cap":share,"before":before,"after":used,
                "method":"trimmed","attempts":0,"keys":{"total":0,"kept":0},"priority":{"total":0,"kept":0},"added":0}));
            trimmed.insert(id, kept);
        }
        pairs
            .iter()
            .cloned()
            .map(|mut pair| {
                if let Some(material) = trimmed.get(&pair.researcher_id) {
                    pair.materials = material.clone();
                }
                pair
            })
            .collect()
    }

    pub async fn fit(
        &mut self,
        models: &Models,
        node: &str,
        kind: &'static str,
        original: String,
        cap: u64,
        query: &str,
    ) -> String {
        let before = count(&original);
        if before <= cap && kind != "final" {
            return original;
        }
        let all = keys(&original);
        let terms = query
            .to_lowercase()
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|term| term.chars().count() >= 2)
            .flat_map(|term| {
                let mut terms = vec![term.to_owned()];
                if term.chars().count() >= 3
                    && term
                        .chars()
                        .any(|ch| ('\u{ac00}'..='\u{d7a3}').contains(&ch))
                {
                    terms.push(term.chars().take(term.chars().count() - 1).collect());
                }
                terms
            })
            .collect::<BTreeSet<_>>();
        let mut priority = keys(query)
            .intersection(&all)
            .cloned()
            .collect::<BTreeSet<_>>();
        for part in original.split("\n\n") {
            let lower = part.to_lowercase();
            if terms.iter().any(|term| lower.contains(term)) {
                priority.extend(keys(part));
            }
        }
        let mut known_numbers = numbers(&original);
        known_numbers.extend(numbers(query));
        let score = |text: &str| {
            (
                priority.intersection(&keys(text)).count(),
                numbers(text).difference(&known_numbers).count(),
            )
        };
        let mut attempts = 0;
        let mut failure = None;
        let (text, method) = if before <= cap {
            (original, "as-is")
        } else {
            let mut seen = BTreeSet::new();
            let cleaned = original
                .split("\n\n")
                .filter(|part| {
                    part.trim_start().starts_with('#')
                        || seen.insert(part.split_whitespace().collect::<Vec<_>>().join(" "))
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            if count(&cleaned) <= cap {
                (cleaned, "cleaned")
            } else {
                let (mut best, _) = fit(&cleaned, cap);
                let (mut kept, mut added) = score(&best);
                let required = ((4 * priority.len()) as f64 / 5.0).min(kept as f64);
                let mut method = "cut";
                if models.chat_ready() {
                    let ceiling = self.limits.map_or(u64::MAX, |limits| {
                        cap.max(
                            limits
                                .input
                                .saturating_sub(limits.frame + cap.min(limits.node)),
                        )
                    });
                    let (input, _) = fit(&cleaned, ceiling);
                    let chars = 100.max(
                        cap.saturating_mul(input.encode_utf16().count() as u64)
                            .saturating_mul(9)
                            / count(&input).max(1)
                            / 10,
                    );
                    let model = models.at_node(node).stage("fit");
                    let neutralize = |text: &str| text.replace("<<<", "‹‹‹").replace(">>>", "›››");
                    let mut note = String::new();
                    for _ in 0..2 {
                        attempts += 1;
                        let prompt=format!("아래 자료를 질의에 답하는 데 필요한 내용을 중심으로 {chars}자 이내로 줄여라. 수치, 단위, 코드 식별자, 파일 경로, 출처 번호, 조건과 부정 표현을 유지하고 자료에 없는 내용은 추가하지 마라. 줄인 글만 써라.\n{note}\n<<<질의\n{}\n질의>>>\n<<<자료\n{}\n자료>>>",neutralize(query),neutralize(&input));
                        let answer = match model.chat(&prompt, 2048).await {
                            Ok(answer) => answer,
                            Err(error) => {
                                failure = Some(error.to_string());
                                break;
                            }
                        };
                        let (n_kept, n_added) = score(&answer);
                        let fits = !answer.trim().is_empty() && count(&answer) <= cap;
                        if fits
                            && (best.is_empty()
                                || (n_added, std::cmp::Reverse(n_kept))
                                    <= (added, std::cmp::Reverse(kept)))
                        {
                            best = answer.clone();
                            kept = n_kept;
                            added = n_added;
                            method = "compressed";
                        }
                        if fits
                            && n_added == 0
                            && ((n_kept as f64) >= required || (n_kept as f64) < required * 0.5)
                        {
                            break;
                        }
                        let missing = priority
                            .difference(&keys(&answer))
                            .take(40)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        note = format!(
                            "앞 결과의 길이와 수치를 확인하고 필요한 다음 표기는 남겨라. {missing}"
                        );
                    }
                }
                (best, method)
            }
        };
        let (kept, added) = score(&text);
        let mut report = json!({"node":node,"kind":kind,"cap":cap,"before":before,"after":count(&text),"method":method,"attempts":attempts,
            "keys":{"total":all.len(),"kept":all.intersection(&keys(&text)).count()},"priority":{"total":priority.len(),"kept":kept},"added":added});
        if let Some(failure) = failure {
            report["error"] = json!(failure);
        }
        self.report(report);
        text
    }
}

fn refs() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[(?:R[0-9]+-[0-9]+|S[0-9]+)\]").unwrap())
}

fn numbers(text: &str) -> BTreeSet<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    static MASK: OnceLock<Regex> = OnceLock::new();
    let masked = MASK
        .get_or_init(|| {
            Regex::new(r"https?://\S+|…\([^)]*생략\)|\(질의와의 유사도 [\d.]+\)").unwrap()
        })
        .replace_all(text, " ");
    let bare = refs().replace_all(&masked, " ");
    RE.get_or_init(|| Regex::new(r"[0-9]+(?:[.,][0-9]+)+%?|[0-9]{2,}%?|[0-9]%").unwrap())
        .find_iter(&bare)
        .map(|value| {
            value
                .as_str()
                .replace(',', "")
                .trim_end_matches('%')
                .to_owned()
        })
        .collect()
}

fn keys(text: &str) -> BTreeSet<String> {
    static WORD: OnceLock<Regex> = OnceLock::new();
    static ID: OnceLock<Regex> = OnceLock::new();
    let mut keys = numbers(text);
    keys.extend(refs().find_iter(text).map(|value| value.as_str().into()));
    let identifier = ID
        .get_or_init(|| Regex::new(r"[a-z][A-Z]|[_./:]|[0-9]|^[A-Z]{2,}(?:-[A-Z0-9]+)*$").unwrap());
    let words =
        WORD.get_or_init(|| Regex::new(r"[A-Za-z_][A-Za-z0-9_]*(?:[./:-][A-Za-z0-9_]+)*").unwrap());
    keys.extend(
        words
            .find_iter(text)
            .filter(|word| word.len() >= 2 && identifier.is_match(word.as_str()))
            .map(|word| word.as_str().into()),
    );
    keys
}
