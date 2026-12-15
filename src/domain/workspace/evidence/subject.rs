//! Reject explicit scope contradictions. Missing labels alone do not invalidate
//! a linked lookup, table row or heading.

fn stem<'a>(word: &'a str, labels: &[&str]) -> Option<&'a str> {
    labels.iter().find_map(|label| {
        let rest = word.strip_prefix(label)?;
        matches!(
            rest,
            "" | "은"
                | "는"
                | "이"
                | "가"
                | "을"
                | "를"
                | "에"
                | "의"
                | "에서"
                | "에는"
                | "에서는"
                | "도"
                | "만"
                | "과"
                | "와"
                | "으로"
                | "로"
                | "별"
        )
        .then_some(&word[..label.len()])
    })
}

fn tokens(text: &str) -> Vec<&str> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect()
}

fn names<'a>(words: &[&'a str], role: &str) -> Vec<&'a str> {
    words
        .windows(2)
        .filter_map(|pair| {
            let name = pair[0];
            (stem(pair[1], &[role]).is_some()
                && name.chars().count() >= 2
                && !name.ends_with('된')
                && !name.ends_with("하는"))
            .then_some(name)
        })
        .collect()
}

// A season can also be an entity name. Compare such modifiers only when
// attached to the same noun, never across two steps of a linked lookup.
fn modifiers<'a>(words: &[&'a str], noun: &str, labels: &[&str]) -> Vec<&'a str> {
    words
        .windows(2)
        .filter_map(|pair| {
            stem(pair[1], &[noun])?;
            stem(pair[0], labels)
        })
        .collect()
}

pub(super) fn compatible(query: &str, text: &str, source: Option<&str>) -> bool {
    if !query.chars().any(|c| ('가'..='힣').contains(&c))
        || ["아닌", "아니라", "제외", "말고", "빼고", "이외"]
            .iter()
            .any(|part| query.contains(part))
    {
        return true;
    }
    let requested = tokens(query);
    let seen = tokens(text);
    let original = source
        .filter(|s| *s != text)
        .map(tokens)
        .unwrap_or_default();
    // Match a label only against the same grammatical role. Do not turn an
    // arbitrary shared substring into an identity constraint.
    for role in [
        "반",
        "팀",
        "부서",
        "지사",
        "지점",
        "센터",
        "공방",
        "병원",
        "학교",
        "도서관",
        "기관",
        "사업소",
        "연구소",
        "지부",
        "공장",
    ] {
        let wanted = names(&requested, role);
        let [name] = wanted.as_slice() else { continue };
        let present = names(&seen, role);
        if present.contains(name) {
            continue;
        }
        let rival =
            |other: &&str| *other != *name && (other.contains(*name) || name.contains(*other));
        if present.iter().any(rival) || names(&original, role).iter().any(rival) {
            return false;
        }
    }
    // Only distinct positive alternatives conflict. A comparison or a missing
    // qualifier is left to the selector, including cross-document lookups.
    for labels in [
        &["야간", "주간"][..],
        &["오전", "오후"],
        &["주중", "주말"],
        &["평일", "휴일"],
        &["평일", "주말"],
    ] {
        let mut query_values = requested.iter().filter_map(|word| stem(word, labels));
        let Some(wanted) = query_values.next() else {
            continue;
        };
        if query_values.any(|other| other != wanted) {
            continue;
        }
        let values = seen
            .iter()
            .filter_map(|word| stem(word, labels))
            .collect::<Vec<_>>();
        if values.contains(&wanted) {
            continue;
        }
        if !values.is_empty()
            || original
                .iter()
                .filter_map(|word| stem(word, labels))
                .any(|value| value != wanted)
        {
            return false;
        }
    }
    for noun in ["과정", "수업", "운영", "요금", "영업", "일정", "프로그램"] {
        for labels in [&["봄", "여름", "가을", "겨울"][..], &["일반", "특별"]] {
            let wanted = modifiers(&requested, noun, labels);
            let [name] = wanted.as_slice() else { continue };
            let values = modifiers(&seen, noun, labels);
            if !values.contains(name)
                && (!values.is_empty()
                    || modifiers(&original, noun, labels).iter().any(|v| v != name))
            {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::compatible;

    #[test]
    fn labels_require_whole_names_and_unambiguous_conditions() {
        assert!(compatible(
            "봄 과정에 배정된 반의 정원",
            "겨울 반 정원",
            None
        ));
        assert!(!compatible("봄 과정의 배정", "여름 과정의 배정", None));
        assert!(!compatible(
            "특별 프로그램 정원",
            "일반 프로그램 정원",
            None
        ));
        let query = "새로 연 마루 센터에서 온빛 반의 야간 정원은?";
        for wrong in [
            "큰마루 센터 온빛 반의 야간 정원",
            "마루 센터 온빛솔 반의 야간 정원",
            "마루 센터 큰온빛 반의 야간 정원",
            "마루 센터 온빛 반은 주간에 운영",
        ] {
            assert!(!compatible(query, wrong, None), "{wrong}");
        }
        assert!(compatible(query, "마루 센터의 온빛 반은 야간에 운영", None));
        assert!(compatible("주간과 야간 요금 비교", "야간 요금", None));
        assert!(compatible(
            "겨울 과정에 배정된 반의 정원",
            "푸름 반 정원",
            None
        ));
        assert!(compatible("주중이 아닌 경우", "주말 요금", None));
        assert!(compatible("주중 시간", "주말까지의 누계", None));
    }

    #[test]
    fn mixed_source_must_not_validate_a_different_row_or_an_unmarked_fragment() {
        let source = "솔빛 반의 주간 상한은 10건. 솔빛숲 반의 야간 상한은 20건.";
        let query = "솔빛 반의 야간 상한은?";
        assert!(compatible(query, source, None));
        assert!(!compatible(
            query,
            "솔빛숲 반의 야간 상한은 20건.",
            Some(source)
        ));
        assert!(!compatible(query, "야간 상한은 20건.", Some(source)));
        assert!(!compatible(
            query,
            "솔빛 반의 주간 상한은 10건.",
            Some(source)
        ));
    }
}
