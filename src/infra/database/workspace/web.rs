mod robots;

use super::{browser_crawl, top_k, unavailable};
use crate::domain::{
    workspace::{evidence::captured_citation, Material, Models},
    AppError,
};
use futures_util::{stream, StreamExt};
use regex::{RegexSet, RegexSetBuilder};
use reqwest::{Client, Url};
use robots::Robots;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, Instant},
};

pub(super) async fn search(
    config: &Value,
    query: &str,
    models: &Models,
) -> Result<Vec<Material>, AppError> {
    let searched = if config["rewrite"] == false || !models.chat_ready() {
        query.to_owned()
    } else {
        web_query(models, query).await
    };
    let client = client()?;
    let html = get(client
        .get("https://html.duckduckgo.com/html/")
        .header("accept-language", "ko,en;q=0.8")
        .query(&[("q", &searched)]))
    .await?;
    let mut results = vec![];
    for section in html.split("class=\"result__a\"").skip(1) {
        let link = if let Some((head, _)) = section.split_once('>') {
            attribute(head, "href")
        } else {
            None
        };
        let Some((_, rest)) = section.split_once('>') else {
            continue;
        };
        let Some((title, rest)) = rest.split_once("</a>") else {
            continue;
        };
        let Some((_, snippet)) = rest.split_once("result__snippet") else {
            continue;
        };
        let Some((_, snippet)) = snippet.split_once('>') else {
            continue;
        };
        let Some((snippet, _)) = snippet.split_once("</a>") else {
            continue;
        };
        let origin = link
            .and_then(|s| {
                Url::parse("https://duckduckgo.com")
                    .ok()?
                    .join(&entities(s))
                    .ok()
            })
            .map(|url| {
                url.query_pairs()
                    .find(|(k, _)| k == "uddg")
                    .map_or_else(|| url.to_string(), |(_, v)| v.into_owned())
            });
        let text = plain(snippet);
        if text.is_empty() {
            continue;
        }
        results.push(Material {
            title: plain(title),
            text,
            origin,
            score: None,
            citation: None,
        });
        if results.len() >= top_k(config, 5) {
            break;
        }
    }
    if searched != query {
        if let Some(first) = results.first_mut() {
            first.text = format!("(검색어: {searched}) {}", first.text);
        }
    }
    Ok(results)
}

pub(super) async fn search_cited(
    config: &Value,
    query: &str,
    models: &Models,
) -> Result<Vec<Material>, AppError> {
    let results = search(config, query, models).await?;
    let pages = stream::iter(results)
        .filter_map(|result| async move {
            let url = Url::parse(result.origin.as_deref()?).ok()?;
            public_page(&url).then_some((result.title, url))
        })
        .take(top_k(config, 5).min(6))
        .map(|(title, url)| async move {
            let collected = tokio::time::timeout(Duration::from_secs(12), async {
                let robots = fetch_robots(&url).await?;
                if !robots.allows(&request_target(&url)) {
                    return Ok(Vec::new());
                }
                tokio::time::sleep(robots.delay).await;
                let html = read_success(get_public(&url).await?, 2_000_000).await?;
                let visible = plain(&html);
                let clipped = &visible[..visible.floor_char_boundary(180_000)];
                Ok::<_, AppError>(captured_chunks(
                    "web-page-text",
                    &title,
                    url.as_str(),
                    clipped,
                    1600,
                    120,
                ))
            })
            .await;
            match collected {
                Ok(Ok(materials)) => materials,
                _ => vec![],
            }
        })
        .buffered(4)
        .collect::<Vec<_>>()
        .await;
    let mut materials = rank_crawl(config, query, pages.into_iter().flatten().collect());
    materials.truncate(top_k(config, 5));
    Ok(materials)
}

async fn web_query(models: &Models, query: &str) -> String {
    let prompt=format!("다음 질의를 웹 검색엔진(덕덕고)에 넣을 검색어 한 줄로 바꿔라.\n\n규칙:\n- 공개 웹에 없는 내부 이름(사내 프로젝트 · 저장소 · 도구의 고유 이름)은 검색어에 넣지 않고, 그것이 가리키는 일반 개념어로 바꾸거나 뺀다. 알 수 없는 낱말을 둘로 쪼개 의미가 달라지게 쓰지 않는다.\n- 질의의 핵심 주제와 찾고 싶은 것만 남긴다. 조사 · 말투 · 군더더기는 뺀다.\n- 기술 용어는 영어가 검색에 유리하면 영어로 쓴다.\n- 검색어 한 줄만 답한다. 설명 · 따옴표 · 목록은 쓰지 않는다.\n\n질의: {query}");
    let result = tokio::time::timeout(Duration::from_secs(30), models.chat(&prompt, 128)).await;
    let Ok(Ok(answer)) = result else {
        return query.to_owned();
    };
    let line = answer
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let without_label = line
        .split_once([':', '：'])
        .filter(|(label, _)| label.trim() == "검색어" || label.trim().eq_ignore_ascii_case("query"))
        .map_or(line, |(_, body)| body.trim());
    let text = without_label
        .trim_matches(&['"', '\'', '“', '”', '‘', '’', '\u{0060}'][..])
        .trim();
    if text.is_empty() || text.chars().count() > 120 {
        query.to_owned()
    } else {
        text.to_owned()
    }
}
pub(super) async fn crawl(config: &Value, query: &str) -> Result<Vec<Material>, AppError> {
    let (_, material) = crawl_pages(config).await?;
    Ok(rank_crawl(config, query, material))
}

pub(super) fn rank_crawl(
    config: &Value,
    query: &str,
    mut material: Vec<Material>,
) -> Vec<Material> {
    let terms: BTreeSet<_> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2)
        .map(str::to_lowercase)
        .take(32)
        .collect();
    material.retain_mut(|entry| {
        let lower = entry.text.to_lowercase();
        let score = terms
            .iter()
            .filter(|word| lower.contains(word.as_str()))
            .count();
        entry.score = Some(score as f64);
        score > 0
    });
    material.sort_by(|a, b| {
        b.score
            .unwrap_or_default()
            .total_cmp(&a.score.unwrap_or_default())
    });
    limit_per_page(config, &mut material);
    material.truncate(top_k(config, 5));
    material
}

pub(super) fn limit_per_page(config: &Value, material: &mut Vec<Material>) {
    let limit = config["perPage"].as_u64().unwrap_or(2).clamp(1, 5);
    let mut counts = BTreeMap::new();
    material.retain(|row| {
        let count = counts.entry(row.origin.clone()).or_insert(0);
        *count += 1;
        *count <= limit
    });
}

pub(super) fn patterns(config: &Value, field: &str) -> Result<RegexSet, AppError> {
    let strings = config[field]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    if strings.len() > 10 || strings.iter().any(|entry| entry.chars().count() > 200) {
        return Err(AppError::BadRequest(format!(
            "{field} accepts up to 10 regular expressions of at most 200 characters"
        )));
    }
    RegexSetBuilder::new(strings)
        .size_limit(1_000_000)
        .dfa_size_limit(1_000_000)
        .build()
        .map_err(|error| AppError::BadRequest(format!("Invalid {field}: {error}")))
}

pub(super) async fn crawl_pages(config: &Value) -> Result<(usize, Vec<Material>), AppError> {
    let starts: Vec<_> = config["startUrls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|text| Url::parse(text).ok())
        .filter(public_page)
        .collect();
    if starts.is_empty() {
        return Err(unavailable("No crawler starting URL is configured"));
    }
    let mut domains: BTreeSet<_> = config["allowedDomains"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_ascii_lowercase)
        .collect();
    if domains.is_empty() {
        domains.extend(
            starts
                .iter()
                .filter_map(|u| u.host_str().map(str::to_owned)),
        );
    }
    let max_pages = config["maxPages"].as_u64().unwrap_or(30).clamp(1, 200) as usize;
    let max_depth = config["depth"].as_u64().unwrap_or(1).min(3);
    let delay = Duration::from_millis(
        config["delayMs"]
            .as_u64()
            .unwrap_or(1000)
            .clamp(500, 60_000),
    );
    let budget = Duration::from_secs(
        config["maxCrawlSeconds"]
            .as_u64()
            .unwrap_or(120)
            .clamp(10, 600),
    );
    let chunk_chars = config["chunkChars"]
        .as_u64()
        .unwrap_or(1000)
        .clamp(300, 4000) as usize;
    let include = patterns(config, "includePatterns")?;
    let exclude = patterns(config, "excludePatterns")?;
    let started = Instant::now();
    let mut pending: VecDeque<_> = starts.into_iter().map(|url| (url, 0)).collect();
    let mut visited = BTreeSet::new();
    let mut found = vec![];
    let mut successful = 0;
    let mut requested = BTreeMap::<String, Instant>::new();
    let mut rules = BTreeMap::<String, Robots>::new();
    while let Some((page, depth)) = pending.pop_front() {
        let page = normalized_page(page);
        let host = page.host_str().unwrap_or_default();
        if !public_page(&page)
            || !domain_allowed(host, &domains)
            || !visited.insert(page.to_string())
        {
            continue;
        }
        if successful >= max_pages || started.elapsed() >= budget || found.len() >= 3000 {
            break;
        }
        let origin = page.origin().ascii_serialization();
        if !rules.contains_key(&origin) {
            let robots = tokio::time::timeout(
                budget
                    .saturating_sub(started.elapsed())
                    .min(Duration::from_secs(10)),
                fetch_robots(&page),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_else(Robots::denied);
            rules.insert(origin.clone(), robots);
        }
        let robots = &rules[&origin];
        if !robots.allows(&request_target(&page)) {
            continue;
        }
        let delay = delay.max(robots.delay);
        if let Some(since) = requested.get(host) {
            let wait = delay.saturating_sub(since.elapsed());
            if wait > budget.saturating_sub(started.elapsed()) {
                break;
            }
            tokio::time::sleep(wait).await;
        }
        requested.insert(host.into(), Instant::now());
        let Ok(Ok(rendered)) =
            tokio::time::timeout(budget.saturating_sub(started.elapsed()), fetch_page(&page)).await
        else {
            continue;
        };
        let final_page = normalized_page(rendered.url);
        if !public_page(&final_page)
            || !final_page
                .host_str()
                .is_some_and(|host| domain_allowed(host, &domains))
            || (final_page != page && !visited.insert(final_page.to_string()))
        {
            continue;
        }
        successful += 1;
        if depth < max_depth && pending.len() < max_pages * 20 {
            for link in rendered
                .links
                .iter()
                .filter_map(|href| final_page.join(href).ok())
                .take(150)
            {
                let link = normalized_page(link);
                if link_allowed(&link, &domains, &include, &exclude) {
                    pending.push_back((link, depth + 1));
                }
            }
        }
        let title = rendered.title.trim().chars().take(300).collect::<String>();
        let clipped = rendered.markdown.chars().take(100_000).collect::<String>();
        found.extend(captured_chunks(
            "web-page-markdown",
            &title,
            final_page.as_str(),
            &clipped,
            chunk_chars,
            3000 - found.len(),
        ));
    }
    if successful == 0 {
        return Err(unavailable("Crawler could not read the configured pages"));
    }
    Ok((successful, found))
}

fn captured_chunks(
    kind: &str,
    title: &str,
    url: &str,
    text: &str,
    chunk_chars: usize,
    wanted: usize,
) -> Vec<Material> {
    let revision = crate::domain::workspace::evidence::digest(text.as_bytes());
    browser_crawl::chunks(text, chunk_chars)
        .into_iter()
        .take(wanted)
        .enumerate()
        .map(|(index, text)| {
            let key = serde_json::json!([url, index]).to_string();
            let citation = captured_citation(kind, &key, Some(&revision), title, Some(url), &text);
            Material {
                title: title.to_owned(),
                text,
                origin: Some(url.to_owned()),
                score: None,
                citation: Some(citation),
            }
        })
        .collect()
}

fn domain_allowed(host: &str, domains: &BTreeSet<String>) -> bool {
    domains.iter().any(|domain| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

fn request_target(url: &Url) -> String {
    url.query().map_or_else(
        || url.path().to_owned(),
        |query| format!("{}?{query}", url.path()),
    )
}

fn link_allowed(
    url: &Url,
    domains: &BTreeSet<String>,
    include: &RegexSet,
    exclude: &RegexSet,
) -> bool {
    if !public_page(url)
        || !url
            .host_str()
            .is_some_and(|host| domain_allowed(host, domains))
        || static_asset(url.path())
    {
        return false;
    }
    let target = request_target(url);
    (include.is_empty() || include.is_match(&target)) && !exclude.is_match(&target)
}

fn normalized_page(mut url: Url) -> Url {
    url.set_fragment(None);
    if url.path().len() > 1 && url.path().ends_with('/') {
        let path = url.path().trim_end_matches('/').to_owned();
        url.set_path(&path);
    }
    if url.query().is_some() {
        let kept = url
            .query_pairs()
            .filter(|(key, _)| {
                let key = key.to_ascii_lowercase();
                !key.starts_with("utm_") && !key.starts_with("fbclid") && !key.starts_with("gclid")
            })
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<Vec<_>>();
        url.set_query(None);
        if !kept.is_empty() {
            url.query_pairs_mut().extend_pairs(kept);
        }
    }
    url
}

fn static_asset(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        [
            "png", "jpg", "jpeg", "gif", "svg", "webp", "ico", "pdf", "zip", "gz", "tgz", "tar",
            "mp4", "mp3", "wav", "woff", "woff2", "ttf", "css", "js", "json", "xml", "exe", "dmg",
        ]
        .contains(&ext.to_ascii_lowercase().as_str())
    })
}

pub(super) fn public_page(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|host| {
            host.contains('.')
                && host.parse::<std::net::IpAddr>().is_err()
                && !host.ends_with(".localhost")
                && !host.ends_with(".local")
                && ![".internal", ".lan", ".home.arpa", ".intranet", ".corp"]
                    .iter()
                    .any(|suffix| host.ends_with(suffix))
        })
}

async fn fetch_page(page: &Url) -> Result<browser_crawl::RenderedPage, AppError> {
    if let Some(rendered) = browser_crawl::render(page).await? {
        return Ok(rendered);
    }
    let html = read_success(get_public(page).await?, 2_000_000).await?;
    let title = html
        .split_once("<title>")
        .and_then(|(_, tail)| tail.split_once("</title>"))
        .map_or_else(|| page.to_string(), |(title, _)| plain(title));
    let links = html
        .split('<')
        .filter_map(|tag| tag.strip_prefix("a "))
        .filter_map(|tag| attribute(tag.split('>').next().unwrap_or(""), "href"))
        .map(entities)
        .take(150)
        .collect();
    Ok(browser_crawl::RenderedPage {
        url: page.clone(),
        title,
        markdown: plain(&html),
        links,
    })
}

async fn fetch_robots(page: &Url) -> Result<Robots, AppError> {
    let mut target = page
        .join("/robots.txt")
        .map_err(|_| unavailable("Invalid robots.txt URL"))?;
    for _ in 0..4 {
        let response = get_public(&target).await?;
        let status = response.status();
        if status.is_client_error() {
            return Ok(Robots::default());
        }
        if status.is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|loc| loc.to_str().ok())
                .and_then(|loc| target.join(loc).ok())
                .filter(|next| next.origin() == page.origin() && public_page(next))
                .ok_or_else(|| unavailable("Unsafe robots.txt redirect"))?;
            target = next;
            continue;
        }
        return Ok(Robots::parse(&read_success(response, 512 * 1024).await?));
    }
    Err(unavailable("robots.txt redirect loop"))
}

async fn get_public(page: &Url) -> Result<reqwest::Response, AppError> {
    if !public_page(page) {
        return Err(unavailable("Web source must be a public URL"));
    }
    let host = page
        .host_str()
        .ok_or_else(|| unavailable("Web source has no host"))?;
    let port = page
        .port_or_known_default()
        .ok_or_else(|| unavailable("Web source has an unsupported scheme"))?;
    let public = resolve_public(host, port).await?;
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .resolve_to_addrs(host, &public)
        .user_agent("Mozilla/5.0 (compatible; DualContext)")
        .build()
        .map_err(|_| unavailable("Could not create web client"))?;
    client
        .get(page.clone())
        .send()
        .await
        .map_err(|_| unavailable("Web source could not be reached"))
}

pub(super) async fn resolve_public(
    host: &str,
    port: u16,
) -> Result<Vec<std::net::SocketAddr>, AppError> {
    let resolved = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| unavailable("Web source DNS timed out"))?
    .map_err(|_| unavailable("Web source DNS failed"))?;
    let public: Vec<_> = resolved
        .filter(|a| match a.ip() {
            std::net::IpAddr::V4(v) => {
                let [a, b, _, _] = v.octets();
                !(v.is_private()
                    || v.is_loopback()
                    || v.is_link_local()
                    || v.is_unspecified()
                    || v.is_multicast()
                    || a == 0
                    || a >= 224
                    || (a == 100 && (64..=127).contains(&b)))
            }
            std::net::IpAddr::V6(v) => (v.segments()[0] & 0xe000) == 0x2000,
        })
        .collect();
    if public.is_empty() {
        return Err(unavailable("Web source must resolve to a public address"));
    }
    Ok(public)
}

fn client() -> Result<Client, AppError> {
    static CLIENT: std::sync::OnceLock<reqwest::Result<Client>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("Mozilla/5.0 (compatible; DualContext)")
                .build()
        })
        .as_ref()
        .cloned()
        .map_err(|_| unavailable("Could not create web client"))
}

async fn get(request: reqwest::RequestBuilder) -> Result<String, AppError> {
    let response = request
        .send()
        .await
        .map_err(|_| unavailable("Web source could not be reached"))?;
    read_success(response, 2_000_000).await
}

async fn read_success(mut response: reqwest::Response, max: usize) -> Result<String, AppError> {
    if response.status() != reqwest::StatusCode::OK {
        return Err(unavailable(&format!(
            "Web source returned HTTP {}",
            response.status().as_u16()
        )));
    }
    let mut data = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| unavailable("Could not read web source"))?
    {
        if data.len() + chunk.len() > max {
            return Err(unavailable("Web page exceeds the size limit"));
        }
        data.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(&format!("{name}="))?;
    let quote = rest.chars().next()?;
    if !matches!(quote, '\'' | '"') {
        return None;
    }
    rest[1..].split_once(quote).map(|(text, _)| text)
}

fn entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn plain(html: &str) -> String {
    let mut output = String::new();
    let mut skip = None;
    for (i, chunk) in html.split('<').enumerate() {
        if i == 0 {
            output.push_str(chunk);
            continue;
        }
        let Some((tag, text)) = chunk.split_once('>') else {
            continue;
        };
        let tag = tag
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match tag.as_str() {
            "script" => skip = Some("/script"),
            "style" => skip = Some("/style"),
            _ if skip == Some(tag.as_str()) => skip = None,
            _ => (),
        }
        if skip.is_none() {
            output.push(' ');
            output.push_str(text);
        }
    }
    entities(&output)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
