use super::TokenCounter;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::api::data_admin) struct Document {
    pub doc_id: String,
    pub source_id: String,
    pub title: String,
    pub body: String,
    pub embed_text: String,
    #[serde(skip)]
    pub markdown: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::api::data_admin) struct Chunk {
    pub doc_id: String,
    pub index: usize,
    pub text: String,
    pub tokens: usize,
    #[serde(skip)]
    pub split: bool,
}

pub(super) fn parse_file(
    path: &str,
    kind: &str,
    bytes: &[u8],
    limit: usize,
) -> Result<(Vec<Value>, Vec<Document>), &'static str> {
    use std::io::Read;
    let mut expanded = Vec::new();
    let bytes = if path.to_ascii_lowercase().ends_with(".gz") {
        flate2::read::MultiGzDecoder::new(bytes)
            .take(128 * 1024 * 1024 + 1)
            .read_to_end(&mut expanded)
            .map_err(|_| "invalid gzip input")?;
        if expanded.len() > 128 * 1024 * 1024 {
            return Err("expanded document is too large");
        }
        &expanded
    } else {
        bytes
    };
    let body = match kind {
        "docx" => docx(bytes)?,
        "pdf" if cfg!(windows) => parse_external(
            "python3",
            &[
                "-c",
                r#"import sys, pypdfium2 as pdf
doc = pdf.PdfDocument(sys.stdin.buffer.read())
for page in doc:
    text = page.get_textpage()
    sys.stdout.buffer.write(text.get_text_bounded().encode("utf-8") + b"\n")
    text.close()
    page.close()
"#,
            ],
            bytes,
        )?,
        "pdf" => parse_external("pdftotext", &["-", "-"], bytes)?,
        "parquet" => return parquet(bytes, limit).map(|rows| (rows, vec![])),
        _ => std::str::from_utf8(bytes)
            .map_err(|_| "invalid text encoding")?
            .trim_start_matches('\u{feff}')
            .to_owned(),
    };
    let rows = match kind {
        "csv" => {
            let path = path.to_ascii_lowercase();
            let delim = if path.trim_end_matches(".gz").ends_with(".tsv") {
                '\t'
            } else {
                ','
            };
            Some(csv_rows(&body, limit, delim)?)
        }
        "jsonl" => Some(
            body.lines()
                .filter(|line| !line.trim().is_empty())
                .take(limit)
                .map(|line| serde_json::from_str::<Value>(line).map_err(|_| "invalid JSON line"))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        "json" => {
            let value: Value = serde_json::from_str(&body).map_err(|_| "invalid JSON document")?;
            match value {
                Value::Array(rows) => Some(rows.into_iter().take(limit).collect()),
                Value::Object(_) => Some(vec![value]),
                _ => None,
            }
        }
        _ => None,
    };
    if let Some(rows) = rows {
        let rows = rows
            .into_iter()
            .map(|row| {
                if row.is_object() {
                    row
                } else {
                    json!({"body":row})
                }
            })
            .collect();
        return Ok((rows, vec![]));
    }
    let markdown = kind == "markdown";
    let mut documents = Vec::new();
    let mut remaining = body.as_str();
    while !remaining.trim().is_empty() && documents.len() < limit {
        let cutoff = if matches!(kind, "text" | "markdown") {
            remaining
                .char_indices()
                .nth(1_000_000)
                .map_or(remaining.len(), |(position, _)| {
                    let window = &remaining[..position];
                    let midpoint = position / 2;
                    if markdown {
                        if let Some(heading) = window
                            .rmatch_indices("\n#")
                            .map(|(at, _)| at + 1)
                            .find(|at| *at >= midpoint)
                        {
                            return heading;
                        }
                    }
                    ["\n\n", "\n"]
                        .iter()
                        .find_map(|delimiter| {
                            window
                                .rfind(delimiter)
                                .filter(|at| *at >= midpoint)
                                .map(|at| at + delimiter.len())
                        })
                        .unwrap_or(position)
                })
        } else {
            remaining.len()
        };
        let body = remaining[..cutoff].trim().to_owned();
        remaining = &remaining[cutoff..];
        if body.is_empty() {
            continue;
        }
        let title = body
            .lines()
            .find_map(|line| line.trim().strip_prefix("# "))
            .filter(|s| !s.is_empty())
            .unwrap_or(path)
            .to_owned();
        let id = if documents.is_empty() {
            path.into()
        } else {
            format!("{path}#{}", documents.len())
        };
        documents.push(Document {
            doc_id: id,
            source_id: path.into(),
            title,
            embed_text: body.clone(),
            body,
            markdown,
        });
    }
    Ok((vec![], documents))
}

fn csv_rows(body: &str, limit: usize, delimiter: char) -> Result<Vec<Value>, &'static str> {
    let mut lines = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut characters = body.chars().peekable();
    while let Some(ch) = characters.next() {
        match ch {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                field.push('"');
            }
            '"' if quoted || field.is_empty() => quoted = !quoted,
            ch if ch == delimiter && !quoted => row.push(std::mem::take(&mut field)),
            '\r' | '\n' if !quoted => {
                if ch == '\r' {
                    characters.next_if_eq(&'\n');
                }
                row.push(std::mem::take(&mut field));
                if row.iter().any(|s| !s.is_empty()) {
                    lines.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
                if lines.len() > limit {
                    break;
                }
            }
            _ => field.push(ch),
        }
    }
    if quoted {
        return Err("unterminated CSV field");
    }
    if !row.is_empty() || !field.is_empty() {
        row.push(field);
        lines.push(row);
    }
    let mut lines = lines.into_iter();
    let Some(headers) = lines.next() else {
        return Ok(vec![]);
    };
    Ok(lines
        .take(limit)
        .map(|row| {
            let mut record = Map::new();
            for (column, header) in headers.iter().enumerate() {
                let name = if header.trim().is_empty() {
                    format!("column_{}", column + 1)
                } else {
                    header.trim().to_owned()
                };
                record.insert(
                    name,
                    Value::String(row.get(column).cloned().unwrap_or_default()),
                );
            }
            Value::Object(record)
        })
        .collect())
}

fn parse_external(binary: &str, args: &[&str], bytes: &[u8]) -> Result<String, &'static str> {
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
    };
    let executable = if binary == "python3" {
        std::env::var_os("DC_PYTHON").unwrap_or_else(|| binary.into())
    } else {
        binary.into()
    };
    let mut tool = Command::new(executable)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "document converter unavailable")?;
    let mut stdin = tool
        .stdin
        .take()
        .ok_or("document converter is missing stdin")?;
    let stdout = tool
        .stdout
        .take()
        .ok_or("document converter is missing stdout")?;
    let limit = 128 * 1024 * 1024;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = stdin.write_all(bytes);
        });
        let timeout = std::env::var("DC_CONVERTER_TIMEOUT_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120)
            .clamp(1, 600);
        let (done, wait) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let mut output = Vec::new();
            let read = stdout.take(limit + 1).read_to_end(&mut output);
            let _ = done.send((output, read));
        });
        let start = std::time::Instant::now();
        let budget = std::time::Duration::from_secs(timeout);
        let result = wait.recv_timeout(budget);
        if let Ok((output, Ok(_))) = result {
            if output.len() <= limit as usize {
                while start.elapsed() < budget {
                    match tool.try_wait() {
                        Ok(Some(status)) if status.success() => {
                            return String::from_utf8(output).map_err(|_| "invalid decoded text")
                        }
                        Ok(Some(_)) => return Err("could not decode document"),
                        Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
                        Err(_) => break,
                    }
                }
            }
        }
        let _ = tool.kill();
        let _ = tool.wait();
        if start.elapsed() >= budget {
            Err("document converter timeout")
        } else {
            Err("could not decode document")
        }
    })
}

fn docx(bytes: &[u8]) -> Result<String, &'static str> {
    let xml = parse_external(
        "python3",
        &[
            "-c",
            r#"import io, sys, zipfile, xml.etree.ElementTree as E
z=zipfile.ZipFile(io.BytesIO(sys.stdin.buffer.read()))
p="word/document.xml"
if z.getinfo(p).file_size > 64*1024*1024: raise ValueError("document XML too large")
ns="{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
for paragraph in E.fromstring(z.read(p)).iter(ns+"p"):
    print("".join(run.text or "" for run in paragraph.iter(ns+"t")))
"#,
        ],
        bytes,
    )?;
    Ok(xml)
}

fn parquet(bytes: &[u8], limit: usize) -> Result<Vec<Value>, &'static str> {
    let output = parse_external(
        "python3",
        &[
            "-c",
            r#"import datetime, io, json, sys
import pyarrow.parquet as P
left=int(sys.argv[1])
for batch in P.ParquetFile(io.BytesIO(sys.stdin.buffer.read())).iter_batches(batch_size=min(256,left or 1)):
    for row in batch.to_pylist()[:left]:
        print(json.dumps(row, default=str, ensure_ascii=False))
        left-=1
    if left <= 0: break
"#,
            &limit.to_string(),
        ],
        bytes,
    )?;
    output
        .lines()
        .map(|line| serde_json::from_str(line).map_err(|_| "invalid converted Parquet row"))
        .collect()
}

pub(super) fn columns(rows: &[Value]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    for row in rows.iter().take(200) {
        if let Some(map) = row.as_object() {
            for key in map.keys() {
                if seen.insert(key) {
                    result.push(key.clone());
                }
            }
        }
    }
    result
}

pub(super) fn guess_mapping(columns: &[String]) -> Value {
    let find = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            columns
                .iter()
                .find(|column| column.eq_ignore_ascii_case(key))
        })
    };
    let title = find(&["title", "name", "question", "heading", "subject"])
        .map(|s| format!("{{{s}}}"))
        .unwrap_or_default();
    let source = find(&["source_id", "sourceId", "id", "url", "source"])
        .map(|s| format!("{{{s}}}"))
        .unwrap_or_default();
    let body = if let Some(body) = find(&[
        "body",
        "text",
        "content",
        "document",
        "abstract",
        "passage",
        "description",
    ]) {
        format!("{{{body}}}")
    } else if let (Some(q), Some(a)) = (
        find(&["question", "instruction", "prompt"]),
        find(&["answer", "response", "output"]),
    ) {
        format!("{{{q}}}\n{{{a}}}")
    } else {
        columns
            .iter()
            .filter(|column| Some(*column) != find(&["id", "source_id"]))
            .map(|s| format!("{{{s}}}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    json!({"title":title,"body":body,"embedText":"","sourceId":source})
}

pub(super) fn map_rows(
    rows: &[Value],
    paths: &[(String, usize)],
    mapping: &Value,
) -> Vec<Document> {
    let field = |key: &str| mapping[key].as_str().unwrap_or("");
    rows.iter()
        .zip(paths)
        .filter_map(|(row, (path, index))| {
            let body = if field("body").trim().is_empty() {
                row.as_object()?
                    .iter()
                    .map(|(key, value)| format!("{key}: {}", value_text(value)))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                render(field("body"), row)
            };
            if body.is_empty() {
                return None;
            }
            let source = render(field("sourceId"), row);
            let title = render(field("title"), row);
            let embed_text = render(field("embedText"), row);
            let doc_id = format!("{path}#{index}");
            let title = if !title.is_empty() {
                title
            } else if !source.is_empty() {
                source.clone()
            } else {
                doc_id.clone()
            };
            Some(Document {
                doc_id,
                source_id: if source.is_empty() {
                    index.to_string()
                } else {
                    source
                },
                title,
                markdown: false,
                embed_text: if embed_text.is_empty() {
                    body.clone()
                } else {
                    embed_text
                },
                body,
            })
        })
        .collect()
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Null => String::new(),
        value => value.to_string(),
    }
}

fn render(template: &str, row: &Value) -> String {
    let mut output = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        output.push_str(before);
        let Some((column, next)) = after.split_once('}') else {
            output.push('{');
            rest = after;
            break;
        };
        match &row[column] {
            Value::String(text) => output.push_str(text),
            Value::Null => (),
            value => output.push_str(&value.to_string()),
        }
        rest = next;
    }
    output.push_str(rest);
    output.trim().into()
}

fn hangul(ch: char) -> bool {
    matches!(ch, '\u{ac00}'..='\u{d7a3}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}')
}

pub(super) fn sentences(text: &str) -> Vec<String> {
    let normalized: String = text.nfc().collect();
    let text = normalized.as_str();
    let mut result = vec![];
    let mut start = 0;
    let mut characters = text.char_indices().peekable();
    while let Some((index, ch)) = characters.next() {
        let punctuation = matches!(ch, '.' | '!' | '?' | '。' | '！' | '？');
        let mut end = index + ch.len_utf8();
        if punctuation {
            while let Some(&(i, close @ ('”' | '’' | '」' | '』' | '\"'))) = characters.peek()
            {
                end = i + close.len_utf8();
                characters.next();
            }
        }
        let boundary = ch == '\n'
            || (punctuation
                && characters.peek().is_none_or(|(_, next)| {
                    next.is_whitespace()
                        || (hangul(*next) && text[..index].ends_with(['다', '요', '까', '죠']))
                }));
        if boundary {
            let item = text[start..end].trim();
            if !item.is_empty() {
                result.push(item.to_owned());
            }
            start = end;
        }
    }
    if !text[start..].trim().is_empty() {
        result.push(text[start..].trim().to_owned());
    }
    result
}

pub(super) fn chunk(document: &Document, options: &Value, counter: &TokenCounter) -> Vec<Chunk> {
    let method = options["method"].as_str().unwrap_or("recursive");
    let (max, overlap) = limits(options);
    let normalized: String = document.embed_text.nfc().collect();
    let body = normalized.as_str();
    let body = if options["stripFrontMatter"] == true {
        body.strip_prefix("---\n")
            .and_then(|stripped| stripped.split_once("\n---\n"))
            .map_or(body, |(_, text)| text)
    } else {
        body
    };
    let paragraphs = match method {
        "none" => vec![body.to_owned()],
        "token" => cuts(body, max, overlap, counter),
        "markdown" if document.markdown => markdown(
            body,
            max,
            overlap,
            options["headingPrefix"] == true,
            counter,
        ),
        _ => joined_chunks(&sentences(body), max, overlap, counter),
    };
    encode_chunks(document, options, paragraphs, counter)
}

pub(super) fn semantic_chunk(
    document: &Document,
    options: &Value,
    sentences: &[String],
    vectors: &[Vec<f64>],
    counter: &TokenCounter,
) -> Vec<Chunk> {
    let all: Vec<f64> = vectors
        .windows(2)
        .map(|pair| distance(&pair[0], &pair[1]))
        .collect();
    if all.is_empty() {
        return chunk(document, options, counter);
    }
    let mut ordered = all.clone();
    ordered.sort_by(f64::total_cmp);
    let percentile = options["semantic"]["breakpointPercentile"]
        .as_u64()
        .unwrap_or(95)
        .clamp(50, 99) as usize;
    let threshold = ordered[(ordered.len() * percentile).div_ceil(100).saturating_sub(1)];
    let (max, overlap) = limits(options);
    let mut chunks = vec![];
    let mut start = 0;
    for (index, score) in all.iter().enumerate() {
        if *score >= threshold && *score > f64::EPSILON {
            chunks.extend(joined_chunks(
                &sentences[start..=index],
                max,
                overlap,
                counter,
            ));
            start = index + 1;
        }
    }
    chunks.extend(joined_chunks(&sentences[start..], max, overlap, counter));
    encode_chunks(document, options, chunks, counter)
}

fn encode_chunks(
    document: &Document,
    options: &Value,
    chunks: Vec<String>,
    counter: &TokenCounter,
) -> Vec<Chunk> {
    let min = options["minTokens"].as_u64().unwrap_or(0) as usize;
    let max = limits(options).0;
    let method = options["method"].as_str().unwrap_or("recursive");
    let mut merged: Vec<String> = vec![];
    for text in chunks.into_iter().filter(|text| !text.is_empty()) {
        if let Some(previous) = merged.last_mut() {
            if counter.count(&text) < min || counter.count(previous) < min {
                let combined = format!("{previous}\n{text}");
                if counter.count(&combined) <= max {
                    *previous = combined;
                    continue;
                }
            }
        }
        merged.push(text);
    }
    merged
        .into_iter()
        .enumerate()
        .map(|(index, text)| {
            let tokens = counter.count(&text);
            let split = method != "none"
                && !document.embed_text.contains(&text)
                && !text.ends_with(['.', '!', '?', '。', '！', '？'])
                && tokens >= max;
            Chunk {
                doc_id: document.doc_id.clone(),
                index,
                tokens,
                text,
                split,
            }
        })
        .collect()
}

fn markdown(
    body: &str,
    max: usize,
    overlap: usize,
    prefix: bool,
    counter: &TokenCounter,
) -> Vec<String> {
    let mut headings: Vec<(usize, &str)> = vec![];
    let mut items = vec![];
    let mut chunks = vec![];
    let flush = |headings: &[(usize, &str)], items: &mut Vec<String>, chunks: &mut Vec<String>| {
        if items.is_empty() {
            return;
        }
        let heading = if prefix {
            headings
                .iter()
                .map(|(_, heading)| *heading)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            String::new()
        };
        let reserve = counter.count(&heading);
        if !heading.is_empty() && reserve + 3 < max {
            let room = max - reserve - 3;
            for text in joined_chunks(items, room, overlap.min(room - 1), counter) {
                let with_heading = format!("{heading}\n\n{text}");
                chunks.push(if counter.count(&with_heading) <= max {
                    with_heading
                } else {
                    text
                });
            }
        } else {
            chunks.extend(joined_chunks(items, max, overlap, counter));
        }
        items.clear();
    };
    let mut fence = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        if !fence && (1..=6).contains(&level) && line.as_bytes().get(level) == Some(&b' ') {
            flush(&headings, &mut items, &mut chunks);
            headings.retain(|(parent, _)| *parent < level);
            headings.push((level, line));
            if !prefix {
                items.push(line.to_owned());
            }
        } else {
            items.extend(sentences(line));
        }
    }
    flush(&headings, &mut items, &mut chunks);
    if chunks.is_empty() {
        joined_chunks(&sentences(body), max, overlap, counter)
    } else {
        chunks
    }
}

fn limits(options: &Value) -> (usize, usize) {
    let max = options["maxTokens"]
        .as_u64()
        .unwrap_or(512)
        .clamp(1, 32_768) as usize;
    let overlap = options["overlapTokens"]
        .as_u64()
        .unwrap_or(0)
        .min(max as u64 - 1) as usize;
    (max, overlap)
}

fn joined_chunks(
    items: &[String],
    max: usize,
    overlap: usize,
    counter: &TokenCounter,
) -> Vec<String> {
    let mut chunks = vec![];
    let mut start = 0;
    while start < items.len() {
        if counter.count(&items[start]) > max {
            chunks.extend(cuts(&items[start], max, overlap, counter));
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < items.len() {
            if counter.count(&items[start..=end].join("\n")) > max {
                break;
            }
            end += 1;
        }
        chunks.push(items[start..end].join("\n"));
        let mut next = end;
        while next > start + 1 {
            if counter.count(&items[next - 1..end].join("\n")) > overlap {
                break;
            }
            next -= 1;
        }
        start = next;
    }
    chunks
}

fn cuts(text: &str, max: usize, overlap: usize, counter: &TokenCounter) -> Vec<String> {
    let characters = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let total = characters.len() - 1;
    let mut out = vec![];
    let mut start = 0;
    while start < total {
        let left = characters[start];
        let within = |end: usize| counter.count(&text[left..characters[end]]) <= max;
        let mut end = (start + 1).min(total);
        let mut high = (start + max.saturating_mul(8)).max(end).min(total);
        while high < total && within(high) {
            end = high;
            high = (start + (high - start).saturating_mul(2)).min(total);
        }
        while end < high {
            let mid = end + (high - end).div_ceil(2);
            if within(mid) {
                end = mid;
            } else {
                high = mid - 1;
            }
        }
        // With Korean text prefer the last complete word within the budget.
        if end < total && text[left..characters[end]].chars().any(hangul) {
            if let Some(boundary) = (start + (end - start).div_ceil(2)..=end)
                .rev()
                .find(|&at| text[characters[at]..].starts_with(char::is_whitespace) && within(at))
            {
                end = boundary;
            }
        }
        let right = characters[end];
        out.push(text[left..right].trim().into());
        if end == total {
            break;
        }
        let mut next = end;
        while overlap > 0
            && next > start + 1
            && counter.count(&text[characters[next - 1]..right]) <= overlap
        {
            next -= 1;
        }
        if next < end && text[characters[next]..right].chars().any(hangul) {
            while next < end && !text[..characters[next]].ends_with(char::is_whitespace) {
                next += 1;
            }
        }
        start = next;
    }
    out
}

fn distance(left: &[f64], right: &[f64]) -> f64 {
    let norm = |v: &[f64]| v.iter().map(|n| n * n).sum::<f64>().sqrt();
    let denom = norm(left) * norm(right);
    if denom == 0.0 {
        0.0
    } else {
        1.0 - left.iter().zip(right).map(|(a, b)| a * b).sum::<f64>() / denom
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::api::data_admin) struct PreviewMetrics {
    documents: usize,
    chunks: usize,
    tokens: Option<Value>,
    pub oversized: usize,
    pub split_sentences: usize,
    mid_sentence_cuts: usize,
    no_overlap_chunks: usize,
}

impl PreviewMetrics {
    pub(super) fn new(
        documents: usize,
        chunks: &[Chunk],
        options: &Value,
        embedding: &Value,
        counter: &TokenCounter,
    ) -> Self {
        let mut sizes = chunks.iter().map(|chunk| chunk.tokens).collect::<Vec<_>>();
        sizes.sort_unstable();
        let stats = sizes.first().map(|min| {
            let len = sizes.len();
            let count = |percent: usize| sizes[(len * percent).div_ceil(100).saturating_sub(1)];
            let mean = (sizes.iter().sum::<usize>() as f64 / len as f64 * 10.0).round() / 10.0;
            json!({"min":min,"max":sizes[len-1],"mean":mean,"p50":count(50),"p95":count(95)})
        });
        let input_limit = embedding["inputLimit"].as_u64().map(|n| n as usize);
        let prefix = embedding["documentPrefix"].as_str().unwrap_or("");
        let (max, overlap) = limits(options);
        let oversized = chunks
            .iter()
            .filter(|chunk| {
                chunk.tokens > max
                    || input_limit.is_some_and(|limit| {
                        counter.count(&format!("{prefix}{}", chunk.text)) > limit
                    })
            })
            .count();
        let split_sentences = chunks.iter().filter(|chunk| chunk.split).count();
        let no_overlap_chunks =
            if overlap == 0 {
                0
            } else {
                chunks
                    .windows(2)
                    .filter(|pair| {
                        pair[0].doc_id == pair[1].doc_id
                            && !pair[1].text.lines().next().is_some_and(|line| {
                                !line.is_empty() && pair[0].text.ends_with(line)
                            })
                    })
                    .count()
            };
        Self {
            documents,
            chunks: chunks.len(),
            tokens: stats,
            oversized,
            split_sentences,
            mid_sentence_cuts: split_sentences,
            no_overlap_chunks,
        }
    }
}

#[cfg(test)]
mod korean_tests {
    use super::*;

    #[test]
    fn korean_sentences_quotes_numbers_and_decomposed_hangul() {
        let text: String = "“몇 도인가요?” 기온은 3.5도입니다.다음 날은 맑아요!"
            .nfd()
            .collect();
        assert_eq!(
            sentences(&text),
            ["“몇 도인가요?”", "기온은 3.5도입니다.", "다음 날은 맑아요!"]
        );
    }

    #[test]
    fn korean_chunks_keep_words_and_token_budget() {
        let text = "서울역에서 부산역까지 고속열차를 타고 이동합니다. ".repeat(8);
        let counter = TokenCounter::Builtin;
        let result = cuts(&text, 18, 0, &counter);
        assert!(result.len() > 2);
        assert!(result
            .iter()
            .all(|s| !s.is_empty() && counter.count(s) <= 18));
        assert_eq!(result.join(" "), text.trim());
        let long = "대한민국".repeat(60);
        let result = cuts(&long, 12, 0, &counter);
        assert!(result.iter().all(|s| counter.count(s) <= 12));
        assert_eq!(result.concat(), long);
    }
}
