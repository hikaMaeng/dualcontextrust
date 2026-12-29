use super::unavailable;
use crate::domain::AppError;
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::json;
use std::{sync::OnceLock, time::Duration};

pub(super) struct RenderedPage {
    pub(super) url: Url,
    pub(super) title: String,
    pub(super) markdown: String,
    pub(super) links: Vec<String>,
}

#[derive(Deserialize)]
struct Reply {
    results: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    success: bool,
    status_code: Option<u16>,
    url: Option<String>,
    redirected_url: Option<String>,
    markdown: Option<Markdown>,
    metadata: Option<Metadata>,
    links: Option<Links>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Markdown {
    Text(String),
    Converted {
        raw_markdown: Option<String>,
        fit_markdown: Option<String>,
    },
}

#[derive(Deserialize)]
struct Metadata {
    title: Option<String>,
}

#[derive(Deserialize)]
struct Links {
    internal: Option<Vec<Link>>,
}

#[derive(Deserialize)]
struct Link {
    href: Option<String>,
}

pub(super) async fn render(page: &Url) -> Result<Option<RenderedPage>, AppError> {
    let Some(token) = std::env::var("DC_CRAWLER_TOKEN")
        .ok()
        .filter(|token| !token.is_empty())
    else {
        return Ok(None);
    };
    static CLIENT: std::sync::OnceLock<reqwest::Result<Client>> = std::sync::OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(60))
                .build()
        })
        .as_ref()
        .cloned()
        .map_err(|_| unavailable("The crawler client could not start"))?;
    let mut response = client
        .post("http://127.0.0.1:11235/crawl")
        .bearer_auth(token)
        .json(&json!({
            "urls": [page.as_str()],
            "browser_config": {"type":"BrowserConfig","params":{
                "headless":true,"user_agent":"Mozilla/5.0 (compatible; dualcontext-crawler/1.0)"
            }},
            "crawler_config": {"type":"CrawlerRunConfig","params":{
                "cache_mode":"bypass","page_timeout":45000,
                "excluded_tags":["nav","footer","header","aside","form","script","style"],
                "exclude_external_links":true,
                "markdown_generator":{"type":"DefaultMarkdownGenerator","params":{
                    "content_filter":{"type":"PruningContentFilter","params":{
                        "threshold":0.48,"threshold_type":"dynamic"
                    }},"options":{"ignore_links":true,"ignore_images":true}
                }}
            }}
        }))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| unavailable("The browser crawler did not return a page"))?;
    let mut payload = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| unavailable("The crawler response was interrupted"))?
    {
        if payload.len() + chunk.len() > 32 * 1024 * 1024 {
            return Err(unavailable("The browser crawler response exceeded 32 MiB"));
        }
        payload.extend_from_slice(&chunk);
    }
    let result = serde_json::from_slice::<Reply>(&payload)
        .ok()
        .and_then(|reply| reply.results.into_iter().next())
        .filter(|page| page.success && page.status_code.is_none_or(|status| status < 400))
        .ok_or_else(|| unavailable("The browser crawler could not render the page"))?;
    let title = result
        .metadata
        .and_then(|meta| meta.title)
        .unwrap_or_default();
    let markdown = match result.markdown {
        Some(Markdown::Text(text)) => text,
        Some(Markdown::Converted {
            raw_markdown,
            fit_markdown,
        }) => fit_markdown
            .filter(|text| !text.is_empty())
            .or(raw_markdown)
            .unwrap_or_default(),
        None => String::new(),
    };
    let links = result
        .links
        .and_then(|links| links.internal)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|link| link.href)
        .collect();
    let url = result
        .redirected_url
        .or(result.url)
        .filter(|value| !value.is_empty())
        .map(|value| Url::parse(&value))
        .transpose()
        .map_err(|_| unavailable("The browser crawler returned an invalid page address"))?
        .unwrap_or_else(|| page.clone());
    Ok(Some(RenderedPage {
        url,
        title,
        markdown,
        links,
    }))
}

pub(super) fn chunks(markdown: &str, maximum: usize) -> Vec<String> {
    static TITLE: OnceLock<regex::Regex> = OnceLock::new();
    let title = TITLE.get_or_init(|| regex::Regex::new(r"^#{1,4}\s+(.+?)\s*#*$").unwrap());
    let mut result = Vec::new();
    let mut heading = "";
    let mut lines = Vec::new();
    let mut fenced = false;
    for line in markdown.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.len() <= 16_000 && units(line) <= 4000 {
            if let Some(found) = title.captures(line).and_then(|matched| matched.get(1)) {
                append_section(heading, &lines.join("\n"), maximum, &mut result);
                heading = found.as_str();
                lines.clear();
                continue;
            }
        }
        lines.push(line);
    }
    append_section(heading, &lines.join("\n"), maximum, &mut result);
    result
}

fn append_section(heading: &str, body: &str, maximum: usize, result: &mut Vec<String>) {
    let body = body.trim();
    if body.is_empty() {
        return;
    }
    if units(body) <= maximum {
        result.push(with_heading(heading, body));
        return;
    }
    let mut buffer = String::new();
    let mut parts = Vec::new();
    for paragraph in body
        .split("\n\n")
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let mut rest = paragraph;
        loop {
            let mut length = 0;
            let at = rest
                .char_indices()
                .find_map(|(offset, ch)| {
                    length += ch.len_utf16();
                    (length > maximum).then_some(offset)
                })
                .unwrap_or(rest.len());
            let cut = if at < rest.len() {
                let window = &rest[..at];
                [". ", "? ", "! ", "。", "\n"]
                    .iter()
                    .filter_map(|mark| {
                        window
                            .rfind(mark)
                            .map(|offset| offset + mark.trim_end_matches(' ').len())
                    })
                    .max()
                    .filter(|end| units(&window[..*end]) > maximum / 2)
                    .unwrap_or(at)
            } else {
                at
            };
            let (part, tail) = rest.split_at(cut);
            let part = part.trim();
            if !buffer.is_empty() && units(&buffer) + units(part) + 2 > maximum {
                parts.push(std::mem::take(&mut buffer));
            }
            if !buffer.is_empty() {
                buffer.push_str("\n\n");
            }
            buffer.push_str(part);
            rest = tail.trim_start();
            if rest.is_empty() {
                break;
            }
        }
    }
    if !buffer.is_empty() {
        if let Some(previous) = parts
            .last_mut()
            .filter(|part| units(&buffer) < 40 && units(part) + units(&buffer) < maximum)
        {
            previous.push_str("\n\n");
            previous.push_str(&buffer);
        } else {
            parts.push(buffer);
        }
    }
    result.extend(parts.into_iter().map(|part| with_heading(heading, &part)));
}

fn with_heading(heading: &str, body: &str) -> String {
    if heading.is_empty() {
        body.to_owned()
    } else {
        format!("{heading}\n{body}")
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::chunks;

    #[test]
    fn keeps_heading_and_code_blocks_in_rendered_crawl_text() {
        let markdown =
            "# 설정\n첫 문단입니다.\n\n```\n# 코드 예제\n```\n\n## 연결 ##\n둘째 문단입니다.";
        assert_eq!(
            chunks(markdown, 300),
            [
                "설정\n첫 문단입니다.\n\n```\n# 코드 예제\n```",
                "연결\n둘째 문단입니다."
            ]
        );
    }
}
