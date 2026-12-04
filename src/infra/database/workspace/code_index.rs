mod languages;

use crate::domain::workspace::{
    evidence::{digest, file_span},
    Material,
};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub files: u64,
    pub bytes: u64,
    pub time: Duration,
}

#[derive(Default)]
struct Index {
    files: Vec<File>,
    symbols: Vec<Symbol>,
    postings: BTreeMap<String, Vec<(usize, f64)>>,
    lengths: Vec<f64>,
    average: f64,
}
struct File {
    path: String,
    source: String,
    revision: String,
    imports: Vec<usize>,
}
struct Symbol {
    file: usize,
    name: String,
    kind: &'static str,
    line: usize,
    end: usize,
    start_byte: usize,
    snippet: String,
    calls: Vec<usize>,
    callers: Vec<usize>,
}
struct Parsed {
    symbol: Symbol,
    called_names: Vec<String>,
}

struct Cached {
    path: PathBuf,
    files: u64,
    bytes: u64,
    built: Instant,
    index: Arc<Index>,
}
static CACHE: OnceLock<Mutex<Vec<Cached>>> = OnceLock::new();

pub(super) fn read(
    root: &Path,
    query: &str,
    limit: usize,
    limits: Limits,
    refresh: Duration,
    sampling: bool,
) -> Vec<Material> {
    let terms = tokenize(query, true).into_iter().collect::<BTreeSet<_>>();
    if !sampling && terms.is_empty() {
        return Vec::new();
    }
    let cache = CACHE.get_or_init(Mutex::default);
    let cached = cache
        .lock()
        .expect("code index cache")
        .iter()
        .find(|entry| {
            entry.path == root
                && entry.files == limits.files
                && entry.bytes == limits.bytes
                && (sampling || refresh.is_zero() || entry.built.elapsed() < refresh)
        })
        .map(|entry| Arc::clone(&entry.index));
    let index = cached.unwrap_or_else(|| {
        let index = Arc::new(build(root, limits));
        if !sampling {
            let mut entries = cache.lock().expect("code index cache");
            entries.retain(|entry| entry.path != root);
            if entries.len() >= 8 {
                entries.remove(0);
            }
            entries.push(Cached {
                path: root.to_path_buf(),
                files: limits.files,
                bytes: limits.bytes,
                built: Instant::now(),
                index: Arc::clone(&index),
            });
        }
        index
    });
    if sampling {
        samples(&index, limit)
    } else {
        rank(&index, &terms, limit)
    }
}

fn build(root: &Path, limits: Limits) -> Index {
    let time = Instant::now();
    let mut dirs = vec![root.to_path_buf()];
    let mut files = Vec::new();
    let mut size = 0;
    let mut entries = 0;
    'scan: while let Some(dir) = dirs.pop() {
        let Ok(iterator) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children = iterator.filter_map(Result::ok).collect::<Vec<_>>();
        children.sort_by_key(|entry| entry.file_name());
        for entry in children.into_iter().rev() {
            if files.len() as u64 >= limits.files
                || entries > 60_000
                || time.elapsed() > limits.time
            {
                break 'scan;
            }
            entries += 1;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if kind.is_dir() {
                if !SKIP_DIRS.contains(&name) {
                    dirs.push(path);
                }
                continue;
            }
            if !kind.is_file() || secret_file(name) {
                continue;
            }
            let Some(language) = languages::of(name) else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.len() == 0 || metadata.len() > 512 * 1024 {
                continue;
            }
            if size + metadata.len() > limits.bytes {
                break 'scan;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            if content.contains('\0') {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            files.push((slash(relative), language, content));
            size += metadata.len();
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let paths = files
        .iter()
        .enumerate()
        .map(|(id, (path, _, _))| (path.as_str(), id))
        .collect::<BTreeMap<_, _>>();
    let mut stems = BTreeMap::<&str, Vec<usize>>::new();
    for (id, (path, _, _)) in files.iter().enumerate() {
        let id_path = path.rsplit('/').next().unwrap_or_default();
        let stem = strip_ext(id_path);
        stems.entry(stem).or_default().push(id);
        if ["index", "__init__", "mod"].contains(&stem) {
            let dir = path
                .rsplit_once('/')
                .map_or("", |(dir, _)| dir)
                .rsplit('/')
                .next()
                .unwrap_or("");
            stems.entry(dir).or_default().push(id);
        }
    }
    let mut index = Index::default();
    let mut called = Vec::new();
    for (file, (path, language, body)) in files.iter().enumerate() {
        let mut imports = Vec::new();
        if time.elapsed() < limits.time {
            for spec in languages::imports(language, body).into_iter().take(300) {
                for target in resolve_import(path, &spec, &paths, &stems, &files) {
                    if target != file && !imports.contains(&target) {
                        imports.push(target);
                    }
                }
            }
            if index.symbols.len() < 60_000 {
                for parsed in extract(file, path, language, body)
                    .into_iter()
                    .take(60_000 - index.symbols.len())
                {
                    index.symbols.push(parsed.symbol);
                    called.push(parsed.called_names);
                }
            }
        }
        index.files.push(File {
            path: path.clone(),
            source: root.join(path).to_string_lossy().into_owned(),
            revision: digest(body.as_bytes()),
            imports,
        });
    }
    connect_calls(&mut index, &called);
    build_postings(&mut index);
    index
}

fn extract(file: usize, path: &str, language: &languages::Rules, body: &str) -> Vec<Parsed> {
    let lines = body.lines().collect::<Vec<_>>();
    if language.name == "doc" {
        let head = body.chars().take(1500).collect::<String>();
        let end = head.lines().count().max(1);
        return vec![Parsed {
            symbol: Symbol {
                file,
                name: path.rsplit('/').next().unwrap_or(path).into(),
                kind: "doc",
                line: 1,
                end,
                start_byte: 0,
                snippet: head,
                calls: Vec::new(),
                callers: Vec::new(),
            },
            called_names: Vec::new(),
        }];
    }
    let offsets = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(offset, _)| offset + 1))
        .collect::<Vec<_>>();
    static CALL: OnceLock<Regex> = OnceLock::new();
    let calls = CALL.get_or_init(|| Regex::new(r"\b([A-Za-z_]\w*)\s*\(").expect("call grammar"));
    let mut found = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        if line.chars().count() > 400 {
            continue;
        }
        for (kind, pattern) in &language.symbols {
            let Some(name) = pattern
                .captures(line)
                .and_then(|found| found.get(1))
                .map(|name| name.as_str())
            else {
                continue;
            };
            if NOT_NAMES.contains(&name) {
                continue;
            }
            let end = snippet_end(&lines, start);
            let line_start = offsets[start];
            let line_end = offsets[end] + lines[end].len();
            let code = body[line_start..line_end]
                .chars()
                .take(6000)
                .collect::<String>();
            let snippet = code.chars().take(1600).collect::<String>();
            let kind = if *kind == "function" && language.name == "python" && indent(line) > 0 {
                "method"
            } else {
                kind
            };
            let called_names = code
                .split_once('\n')
                .into_iter()
                .flat_map(|(_, tail)| calls.captures_iter(tail))
                .filter_map(|m| m.get(1))
                .map(|m| m.as_str().to_owned())
                .take(200)
                .collect();
            found.push(Parsed {
                symbol: Symbol {
                    file,
                    name: name.into(),
                    kind,
                    line: start + 1,
                    end: end + 1,
                    start_byte: line_start,
                    snippet,
                    calls: Vec::new(),
                    callers: Vec::new(),
                },
                called_names,
            });
            break;
        }
    }
    found
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}
fn snippet_end(lines: &[&str], start: usize) -> usize {
    let base = indent(lines[start]);
    let limit = (lines.len() - 1).min(start + 39);
    for (index, line) in lines.iter().enumerate().take(limit + 1).skip(start + 1) {
        if !line.trim().is_empty() && indent(line) <= base {
            return if line.trim_start().starts_with(['}', ']', ')']) {
                index
            } else {
                index - 1
            };
        }
    }
    limit
}

fn connect_calls(index: &mut Index, called: &[Vec<String>]) {
    let mut matches = BTreeMap::<String, Vec<usize>>::new();
    for (id, symbol) in index
        .symbols
        .iter()
        .enumerate()
        .filter(|(_, symbol)| symbol.kind != "doc" && symbol.name.len() >= 3)
    {
        matches.entry(symbol.name.clone()).or_default().push(id);
    }
    for (id, names) in called.iter().enumerate() {
        let mut calls = BTreeSet::new();
        for targets in names
            .iter()
            .filter_map(|name| matches.get(name))
            .filter(|targets| targets.len() <= 3)
        {
            calls.extend(targets.iter().copied().filter(|target| *target != id));
            if calls.len() >= 30 {
                break;
            }
        }
        for target in calls.into_iter().take(30) {
            index.symbols[id].calls.push(target);
            index.symbols[target].callers.push(id);
        }
    }
}

fn build_postings(index: &mut Index) {
    for (id, symbol) in index.symbols.iter().enumerate() {
        let mut counts = BTreeMap::new();
        for (text, weight) in [
            (symbol.name.as_str(), 4.0),
            (index.files[symbol.file].path.as_str(), 1.5),
            (symbol.snippet.as_str(), 1.0),
        ] {
            for token in tokenize(text, false) {
                *counts.entry(token).or_insert(0.0) += weight;
            }
        }
        index.lengths.push(counts.values().sum());
        for (word, count) in counts {
            index.postings.entry(word).or_default().push((id, count));
        }
    }
    index.average = index.lengths.iter().sum::<f64>() / index.symbols.len().max(1) as f64;
}

fn rank(index: &Index, terms: &BTreeSet<String>, limit: usize) -> Vec<Material> {
    let mut scores = BTreeMap::new();
    let total = index.symbols.len() as f64;
    for posting in terms.iter().filter_map(|term| index.postings.get(term)) {
        let df = posting.len() as f64;
        let idf = (1.0 + (total - df + 0.5) / (df + 0.5)).ln();
        for &(id, count) in posting {
            let norm = count + 1.2 * (0.25 + 0.75 * index.lengths[id] / index.average.max(1.0));
            *scores.entry(id).or_insert(0.0) += idf * count * 2.2 / norm;
        }
    }
    let mut lexical = scores.into_iter().collect::<Vec<_>>();
    lexical.sort_by(|a, b| b.1.total_cmp(&a.1));
    lexical.truncate(limit * 3);
    let mut boosted = lexical
        .iter()
        .map(|&(id, score)| (id, (score, None)))
        .collect::<BTreeMap<_, _>>();
    for (id, score) in lexical {
        let entry = &index.symbols[id];
        for &edge in entry.calls.iter().chain(&entry.callers) {
            let neighbor = boosted.entry(edge).or_insert((0.0, Some(id)));
            neighbor.0 += score * 0.35;
        }
    }
    let mut final_hits = boosted.into_iter().collect::<Vec<_>>();
    final_hits.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
    final_hits
        .into_iter()
        .take(limit)
        .map(|(id, (score, via))| material(index, id, score, via))
        .collect()
}

fn material(index: &Index, id: usize, score: f64, via: Option<usize>) -> Material {
    let symbol = &index.symbols[id];
    let file = &index.files[symbol.file];
    let mut text = symbol.snippet.clone();
    add_refs(&mut text, "calls", &symbol.calls, index);
    add_refs(&mut text, "called by", &symbol.callers, index);
    if !file.imports.is_empty() {
        let refs = file
            .imports
            .iter()
            .take(8)
            .map(|&id| index.files[id].path.as_str())
            .collect::<Vec<_>>();
        text.push_str(&format!("\nfile imports: {}", refs.join(", ")));
    }
    if let Some(source) = via {
        text.push_str(&format!(
            "\nrelated through call graph to: {}",
            reference(index, source)
        ));
    }
    let title = format!(
        "{}:{}-{} {} {}",
        file.path, symbol.line, symbol.end, symbol.kind, symbol.name
    );
    let origin = format!("{}:{}", file.path, symbol.line);
    let citation = file_span(
        "code-file",
        &file.source,
        &title,
        &origin,
        &file.revision,
        symbol.start_byte,
        &symbol.snippet,
    );
    Material {
        title,
        text,
        origin: Some(origin),
        score: Some(score),
        citation: Some(citation),
    }
}

fn add_refs(text: &mut String, label: &str, ids: &[usize], index: &Index) {
    if ids.is_empty() {
        return;
    }
    let list = ids
        .iter()
        .take(8)
        .map(|&id| reference(index, id))
        .collect::<Vec<_>>();
    text.push_str(&format!("\n{label}: {}", list.join(", ")));
    if ids.len() > 8 {
        text.push_str(&format!(" … (+{})", ids.len() - 8));
    }
}

fn reference(index: &Index, id: usize) -> String {
    let symbol = &index.symbols[id];
    format!(
        "{} ({}:{})",
        symbol.name, index.files[symbol.file].path, symbol.line
    )
}

fn samples(index: &Index, limit: usize) -> Vec<Material> {
    let mut docs = index
        .symbols
        .iter()
        .filter(|entry| entry.kind == "doc")
        .collect::<Vec<_>>();
    docs.sort_by_key(|entry| {
        (
            !entry.name.to_ascii_lowercase().starts_with("readme"),
            index.files[entry.file].path.len(),
        )
    });
    let code = index
        .symbols
        .iter()
        .filter(|entry| entry.kind != "doc")
        .collect::<Vec<_>>();
    let doc_count = docs.len().min((limit / 4).max(1)).min(limit);
    let code_count = (limit - doc_count).min(code.len());
    let symbols = docs
        .into_iter()
        .take(doc_count)
        .chain((0..code_count).map(|n| code[n * code.len() / code_count]));
    symbols
        .map(|symbol| {
            let file = &index.files[symbol.file].path;
            let reference = if symbol.kind == "doc" {
                file.clone()
            } else {
                format!("{file}#{}", symbol.name)
            };
            let text = if symbol.kind == "doc" {
                symbol.snippet.clone()
            } else {
                format!("{} {}\n{}", symbol.kind, symbol.name, symbol.snippet)
            };
            Material {
                title: reference.clone(),
                text,
                origin: Some(reference),
                score: None,
                citation: None,
            }
        })
        .collect()
}

fn resolve_import(
    from: &str,
    spec: &str,
    paths: &BTreeMap<&str, usize>,
    stems: &BTreeMap<&str, Vec<usize>>,
    files: &[(String, &languages::Rules, String)],
) -> Vec<usize> {
    if spec.starts_with('.') {
        let parent = Path::new(from).parent().unwrap_or_else(|| Path::new(""));
        let path = if spec.starts_with("./") || spec.starts_with("../") {
            parent.join(spec)
        } else {
            let dots = spec.bytes().take_while(|b| *b == b'.').count();
            let mut base = parent.to_path_buf();
            for _ in 1..dots {
                base.pop();
            }
            base.join(spec[dots..].replace('.', "/"))
        };
        let Some(path) = normalized_relative(&path) else {
            return Vec::new();
        };
        if let Some(&id) = paths.get(path.as_str()) {
            return vec![id];
        }
        let trimmed = strip_ext(&path);
        let mut variants = vec![trimmed.to_owned(), format!("{trimmed}/__init__.py")];
        for ext in languages::EXTENSIONS {
            variants.push(format!("{trimmed}.{ext}"));
            variants.push(format!("{trimmed}/index.{ext}"));
        }
        return variants
            .into_iter()
            .find_map(|candidate| paths.get(candidate.as_str()).copied())
            .into_iter()
            .collect();
    }
    let logical = spec.replace("::", "/").replace('.', "/");
    let parts = logical
        .split('/')
        .filter(|part| !part.is_empty() && *part != "*")
        .collect::<Vec<_>>();
    if parts.len() < 2 {
        return Vec::new();
    }
    let suffix = parts.join("/");
    let tail = parts.last().copied().unwrap_or("");
    let index_suffix = format!("{suffix}/index");
    let direct = stems
        .get(tail)
        .into_iter()
        .flatten()
        .copied()
        .filter(|&id| {
            let plain = strip_ext(&files[id].0);
            plain.ends_with(&suffix) || plain.ends_with(&index_suffix)
        })
        .take(5)
        .collect::<Vec<_>>();
    if !direct.is_empty() {
        return direct;
    }
    let folder = parts[parts.len() - 2..].join("/");
    paths
        .iter()
        .filter(|(path, _)| {
            **path != from
                && path
                    .rsplit_once('/')
                    .is_some_and(|(name, _)| name.ends_with(&folder))
        })
        .map(|(_, id)| *id)
        .take(5)
        .collect()
}

fn normalized_relative(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => (),
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::ParentDir => {
                parts.pop()?;
            }
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
fn strip_ext(path: &str) -> &str {
    path.rsplit_once('.')
        .filter(|(_, extension)| !extension.contains('/'))
        .map_or(path, |(stem, _)| stem)
}

fn tokenize(text: &str, drop_words: bool) -> Vec<String> {
    let mut tokens = Vec::new();
    for word in text
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .filter(|word| !word.is_empty())
    {
        let mut count = 0;
        for component in word.split('_').filter(|part| !part.is_empty()) {
            let bytes = component.as_bytes();
            let mut start = 0;
            for i in 1..=bytes.len() {
                let split = i == bytes.len()
                    || (bytes[i].is_ascii_uppercase()
                        && ((bytes[i - 1].is_ascii_lowercase() || bytes[i - 1].is_ascii_digit())
                            || (bytes[i - 1].is_ascii_uppercase()
                                && bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase))));
                if !split {
                    continue;
                }
                let part = component[start..i].to_ascii_lowercase();
                if part.len() >= 2 && (!drop_words || !STOP.contains(&part.as_str())) {
                    tokens.push(part);
                }
                count += 1;
                start = i;
            }
        }
        if count > 1 {
            tokens.push(word.trim_matches('_').to_ascii_lowercase());
        }
    }
    tokens
}

fn secret_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || name.starts_with("id_rsa")
        || name.starts_with("id_dsa")
        || name.starts_with("id_ecdsa")
        || name.starts_with("id_ed25519")
        || [
            ".npmrc",
            ".netrc",
            ".pypirc",
            "credentials",
            "credentials.json",
        ]
        .contains(&name.as_str())
        || name.rsplit_once('.').is_some_and(|(stem, ext)| {
            ["pem", "key", "p12", "pfx", "jks", "keystore", "crt"].contains(&ext)
                || (["secret", "secrets"].contains(&stem)
                    && ["json", "yaml", "yml", "toml"].contains(&ext))
        })
}

const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "vendor",
    "dist",
    "build",
    "out",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".nuxt",
    "coverage",
    ".cache",
    ".gradle",
    ".idea",
    ".vscode",
    "bower_components",
    "third_party",
    "private",
    "secrets",
];
const NOT_NAMES: &[&str] = &[
    "if",
    "for",
    "while",
    "switch",
    "catch",
    "return",
    "else",
    "function",
    "constructor",
    "super",
    "new",
    "do",
    "try",
    "sizeof",
    "defined",
    "elif",
    "with",
    "match",
    "when",
    "await",
    "typeof",
];
const STOP: &[&str] = &[
    "the", "an", "of", "to", "in", "is", "are", "how", "what", "where", "which", "does", "do",
    "and", "or", "for", "with", "this", "that", "find", "show", "me", "it", "be", "on", "by",
    "from", "use", "used", "work", "works", "code", "can", "who", "why", "when", "all",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_uses_named_symbols_imports_and_call_graph() {
        let ts = languages::of("entry.ts").expect("TypeScript");
        let python = languages::of("worker.py").expect("Python");
        let source="import { refreshQueue } from \"./queue.js\";\n\nexport function startScheduler() {\n  refreshQueue();\n}\n";
        let related = "export function refreshQueue() {\n  persistPending();\n}\n";
        let files = vec![
            ("entry.ts".to_owned(), ts, source.to_owned()),
            ("queue.ts".to_owned(), ts, related.to_owned()),
        ];
        let paths = BTreeMap::from([("entry.ts", 0), ("queue.ts", 1)]);
        let refs = languages::imports(ts, source);
        assert_eq!(
            resolve_import("entry.ts", &refs[0], &paths, &BTreeMap::new(), &files),
            vec![1]
        );
        let mut index = Index {
            files: vec![
                File {
                    path: "entry.ts".into(),
                    source: "test/entry.ts".into(),
                    revision: digest(source.as_bytes()),
                    imports: vec![1],
                },
                File {
                    path: "queue.ts".into(),
                    source: "test/queue.ts".into(),
                    revision: digest(related.as_bytes()),
                    imports: vec![],
                },
            ],
            ..Index::default()
        };
        let rows = extract(0, "entry.ts", ts, source)
            .into_iter()
            .chain(extract(1, "queue.ts", ts, related));
        let mut calls = Vec::new();
        for row in rows {
            index.symbols.push(row.symbol);
            calls.push(row.called_names);
        }
        connect_calls(&mut index, &calls);
        build_postings(&mut index);
        let hits = rank(&index, &BTreeSet::from(["startscheduler".to_owned()]), 2);
        assert_eq!(hits.len(), 2);
        assert!(hits[0].title.contains("startScheduler"));
        assert!(hits[0].text.contains("calls: refreshQueue (queue.ts:1)"));
        assert!(hits[0].text.contains("file imports: queue.ts"));
        let quote = hits[0].citation.as_ref().unwrap();
        assert_eq!(
            source.get(quote.start_byte..quote.end_byte),
            Some(quote.text.as_str())
        );
        assert!(hits[1]
            .text
            .contains("related through call graph to: startScheduler (entry.ts:3)"));
        let symbols = extract(
            0,
            "worker.py",
            python,
            "class Worker:\n    async def run(self):\n        await send()\n",
        );
        assert_eq!(symbols[1].symbol.kind, "method");
    }
}
