use fancy_regex::{Regex, RegexBuilder};
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    io::Read,
    sync::{OnceLock, RwLock},
};
use unicode_normalization::UnicodeNormalization;

const MERGES: &[u8] = include_bytes!("assets/qwen35.merges.gz");
const CACHE_LIMIT: usize = 100_000;

static COUNTER: OnceLock<Counter> = OnceLock::new();

pub(crate) fn count(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    COUNTER.get_or_init(Counter::load).count(text)
}

pub(crate) fn fit(text: &str, limit: u64) -> (String, bool) {
    if count(text) <= limit {
        return (text.to_owned(), false);
    }
    let mut selected = Vec::new();
    let mut used = 0u64;
    for paragraph in text.split("\n\n").filter(|part| !part.trim().is_empty()) {
        let estimated = count(paragraph) + u64::from(!selected.is_empty());
        if used.saturating_add(estimated) <= limit {
            selected.push(paragraph);
            used += estimated;
        }
    }
    if !selected.is_empty() {
        let mut fitted = selected.join("\n\n");
        while count(&fitted) > limit {
            selected.pop();
            fitted = selected.join("\n\n");
        }
        return (fitted, true);
    }
    let points: Vec<_> = text
        .char_indices()
        .map(|(index, _)| index)
        .chain([text.len()])
        .collect();
    let end = points
        .partition_point(|index| count(&text[..*index]) <= limit)
        .saturating_sub(1);
    (text[..points[end]].trim_end().to_owned(), true)
}

#[derive(Deserialize)]
struct Header {
    pattern: String,
    specials: Vec<String>,
}

struct Counter {
    byte_ids: [u32; 256],
    ranks: HashMap<(u32, u32), (usize, u32)>,
    pieces: Regex,
    specials: regex::Regex,
    cache: RwLock<HashMap<String, u64>>,
}

impl Counter {
    fn load() -> Self {
        let mut raw = String::new();
        GzDecoder::new(MERGES)
            .read_to_string(&mut raw)
            .expect("vendored Qwen merge data");
        let mut lines = raw.lines();
        let mut header: Header = serde_json::from_str(lines.next().expect("tokenizer header"))
            .expect("valid tokenizer header");
        let mut ids = HashMap::new();
        let id = |ids: &mut HashMap<String, u32>, token: &str| {
            let next = ids.len() as u32;
            *ids.entry(token.into()).or_insert(next)
        };
        let mut hidden = 256;
        let byte_ids = std::array::from_fn(|byte| {
            let mapped = if matches!(byte,33..=126|161..=172|174..=255) {
                byte
            } else {
                let next = hidden;
                hidden += 1;
                next
            };
            let mut utf8 = [0; 4];
            id(
                &mut ids,
                char::from_u32(mapped as u32)
                    .unwrap()
                    .encode_utf8(&mut utf8),
            )
        });
        let mut ranks = HashMap::new();
        for (rank, line) in lines.filter(|line| !line.is_empty()).enumerate() {
            let (left, right) = line.split_once(' ').expect("valid tokenizer merge");
            let left_id = id(&mut ids, left);
            let right_id = id(&mut ids, right);
            let merged = id(&mut ids, &format!("{left}{right}"));
            ranks.insert((left_id, right_id), (rank, merged));
        }
        let pieces = RegexBuilder::new(&header.pattern)
            .backtrack_limit(16_000_000)
            .build()
            .expect("valid tokenizer pattern");
        header.specials.sort_by_key(|token| Reverse(token.len()));
        let special_pattern = header
            .specials
            .iter()
            .map(|token| regex::escape(token))
            .collect::<Vec<_>>()
            .join("|");
        Self {
            byte_ids,
            ranks,
            pieces,
            specials: regex::Regex::new(&special_pattern).expect("valid special tokens"),
            cache: RwLock::default(),
        }
    }

    fn count(&self, text: &str) -> u64 {
        let mut total = 0;
        let mut from = 0;
        for token in self.specials.find_iter(text) {
            total += self.plain(&text[from..token.start()]) + 1;
            from = token.end();
        }
        total + self.plain(&text[from..])
    }

    fn plain(&self, text: &str) -> u64 {
        if text.is_empty() {
            return 0;
        }
        let normalized: String = text.nfc().collect();
        let mut count = 0;
        let mut from = 0;
        for piece in self.pieces.find_iter(&normalized) {
            let Ok(piece) = piece else {
                return count + self.merged(&normalized.as_bytes()[from..]);
            };
            if piece.start() > from {
                count += self.merged(&normalized.as_bytes()[from..piece.start()]);
            }
            let slice = piece.as_str();
            let known = self.cache.read().unwrap().get(slice).copied();
            let value = known.unwrap_or_else(|| {
                let value = self.merged(slice.as_bytes());
                if slice.len() <= 32 {
                    let mut cache = self.cache.write().unwrap();
                    if cache.len() >= CACHE_LIMIT {
                        cache.clear();
                    }
                    cache.insert(slice.to_owned(), value);
                }
                value
            });
            count += value;
            from = piece.end();
        }
        count + self.merged(&normalized.as_bytes()[from..])
    }

    fn merged(&self, bytes: &[u8]) -> u64 {
        let len = bytes.len();
        if len < 2 {
            return len as u64;
        }
        let mut symbols: Vec<_> = bytes.iter().map(|b| self.byte_ids[*b as usize]).collect();
        let mut next: Vec<_> = (1..=len).collect();
        let mut previous: Vec<_> = (0..len).map(|i| i.checked_sub(1)).collect();
        let mut heap = BinaryHeap::new();
        let rank = |left: usize, symbols: &[u32], next: &[usize]| {
            let right = *next.get(left)?;
            self.ranks
                .get(&(symbols[left], *symbols.get(right)?))
                .copied()
        };
        let offer = |at: usize,
                     symbols: &[u32],
                     next: &[usize],
                     heap: &mut BinaryHeap<Reverse<(usize, usize)>>| {
            if let Some((rank, _)) = rank(at, symbols, next) {
                heap.push(Reverse((rank, at)));
            }
        };
        for at in 0..len - 1 {
            offer(at, &symbols, &next, &mut heap);
        }
        let mut count = len;
        while let Some(Reverse((expected, left))) = heap.pop() {
            if symbols[left] == u32::MAX {
                continue;
            }
            let Some((actual, merged)) = rank(left, &symbols, &next) else {
                continue;
            };
            if expected != actual {
                continue;
            }
            let right = next[left];
            symbols[left] = merged;
            symbols[right] = u32::MAX;
            let successor = next[right];
            next[left] = successor;
            if successor < len {
                previous[successor] = Some(left);
            }
            if let Some(at) = previous[left] {
                offer(at, &symbols, &next, &mut heap);
            }
            offer(left, &symbols, &next, &mut heap);
            count -= 1;
        }
        count as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_legacy_counter_for_unicode_and_special_tokens() {
        for (text, expected) in [
            ("hello world", 2),
            ("<|im_end|>", 1),
            ("Hello, World! I’m here", 7),
            (
                "안녕하세요, 컨텍스트 시스템의 비용 관리 기능을 추가하려한다.",
                16,
            ),
            ("👩‍👩‍👧‍👦 emoji 🚀🚀", 25),
            ("<|im_start|>user\n질문<|im_end|><think></think>", 8),
            (" e\u{0301} ", 2),
        ] {
            assert_eq!(count(text), expected, "{text:?}");
        }
        assert_eq!(count(&"가나다라마바사".repeat(700)), 2801);
    }

    #[test]
    fn fitting_respects_the_token_cap_and_preserves_whole_paragraphs_when_possible() {
        let original = "첫 번째 문단\n\n두 번째 문단과 자세한 설명";
        let limit = count("첫 번째 문단");
        assert_eq!(fit(original, limit), ("첫 번째 문단".to_owned(), true));
        assert!(!fit(original, count(original)).1);
        let (prefix, cut) = fit("가나다라마바사".repeat(30).as_str(), 2);
        assert!(cut);
        assert!(count(&prefix) <= 2 && !prefix.is_empty());
    }
}
