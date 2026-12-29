use super::{connection, DataError, DataResult};
use crate::infra::database::Database;
use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const HUB: &str = "https://huggingface.co";
const VIEWER: &str = "https://datasets-server.huggingface.co";

pub(super) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/settings/huggingface", get(settings).put(save))
        .route("/settings/huggingface/verify", post(verify))
        .route("/hf/search", get(search))
        .route("/hf/splits", get(splits))
        .route("/hf/preview", get(preview))
}

async fn settings(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> DataResult<Json<Value>> {
    let row = connection(&database, &project)
        .await?
        .query_one(
            "SELECT token <> '', to_jsonb(updated_at) FROM hf_settings WHERE id = 1",
            &[],
        )
        .await?;
    Ok(Json(
        json!({"hasToken":row.get::<_, bool>(0), "updatedAt":row.get::<_, Option<Value>>(1)}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HfInput {
    token: Option<String>,
    clear: Option<bool>,
}

async fn save(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    input: Result<Json<HfInput>, JsonRejection>,
) -> DataResult<Json<Value>> {
    let Json(input) = input.map_err(|_| DataError::bad("invalid-body"))?;
    let token = input.token.as_deref().unwrap_or("").trim();
    if token.len() > 512 || !token.is_ascii() || token.chars().any(char::is_whitespace) {
        return Err(DataError::bad("invalid-body"));
    }
    if input.clear == Some(true) || !token.is_empty() {
        let token = if input.clear == Some(true) { "" } else { token };
        connection(&database, &project)
            .await?
            .execute(
                "UPDATE hf_settings SET token=$1,updated_at=now() WHERE id=1",
                &[&token],
            )
            .await?;
    }
    settings(State(database), Path(project)).await
}

async fn verify(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
) -> DataResult<Json<Value>> {
    let hf = HfClient::new(&database, &project).await?;
    if hf.token.is_empty() {
        return Ok(Json(json!({"ok": false, "error": "no-token"})));
    }
    let data = match hf.get(HUB, &["api", "whoami-v2"], &[]).await {
        Ok(value) => value,
        Err(error) => return Ok(Json(json!({"ok":false,"error":error.1["error"]}))),
    };
    let Some(name) = data["name"].as_str().filter(|name| !name.is_empty()) else {
        return Ok(Json(json!({"ok":false,"error":"upstream"})));
    };
    let orgs = array(&data["orgs"])
        .iter()
        .filter_map(|org| org["name"].as_str())
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "ok": true, "name": name, "orgs": orgs,
        "role": data["auth"]["accessToken"]["role"],
    })))
}

#[derive(Deserialize)]
struct Search {
    q: Option<String>,
    limit: Option<u16>,
}

async fn search(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<Search>,
) -> DataResult<Json<Value>> {
    let hf = HfClient::new(&database, &project).await?;
    let text: String = query
        .q
        .as_deref()
        .unwrap_or("")
        .trim()
        .chars()
        .take(200)
        .collect();
    let limit = query.limit.unwrap_or(20).clamp(1, 50).to_string();
    let mut params = vec![("limit", limit.as_str())];
    if text.is_empty() {
        params.extend([("sort", "downloads"), ("direction", "-1")]);
    } else {
        params.push(("search", &text));
    }
    let value = hf.get(HUB, &["api", "datasets"], &params).await?;
    let items: Vec<Value> = array(&value)
        .iter()
        .filter_map(|dataset| {
            Some(json!({
                "id": dataset["id"].as_str()?,
                "downloads": dataset["downloads"].as_u64().unwrap_or(0),
                "likes": dataset["likes"].as_u64().unwrap_or(0),
                "gated": gated(dataset),
                "private": dataset["private"].as_bool().unwrap_or(false),
                "license": license(dataset),
                "lastModified": dataset["lastModified"],
                "description": dataset["description"],
            }))
        })
        .collect();
    Ok(Json(json!({"items":items})))
}

#[derive(Deserialize)]
struct SplitQuery {
    dataset: String,
    revision: Option<String>,
}

async fn splits(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(query): Query<SplitQuery>,
) -> DataResult<Json<Value>> {
    let hf = HfClient::new(&database, &project).await?;
    let revision = query.revision.as_deref().filter(|s| !s.is_empty());
    let info = hf.repo_info(&query.dataset, revision).await?;
    let params = [("dataset", query.dataset.as_str())];
    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut parquet = false;
    let mut access = if gated(&info) || info["private"] == true {
        "none"
    } else {
        "public"
    };

    if revision.is_none() {
        let (splits, sizes, files) = tokio::join!(
            hf.get(VIEWER, &["splits"], &params),
            hf.get(VIEWER, &["size"], &params),
            hf.get(VIEWER, &["parquet"], &params),
        );
        if let Ok(splits) = splits {
            if access == "none" {
                access = "granted";
            }
            let sizes = sizes.unwrap_or(Value::Null);
            for item in array(&splits["splits"]) {
                let (Some(config), Some(split)) = (item["config"].as_str(), item["split"].as_str())
                else {
                    continue;
                };
                let size = array(&sizes["size"]["splits"])
                    .iter()
                    .find(|row| row["config"] == config && row["split"] == split)
                    .and_then(|row| row["num_rows"].as_u64());
                grouped
                    .entry(config.to_owned())
                    .or_default()
                    .push(json!({"split":split, "rows":size}));
            }
        }
        parquet = files.is_ok_and(|value| !array(&value["parquet_files"]).is_empty());
    }

    if grouped.is_empty() {
        for dataset in array(&info["cardData"]["configs"]) {
            let config = dataset["config_name"].as_str().unwrap_or("default");
            for file in array(&dataset["data_files"]) {
                if let Some(split) = file["split"].as_str() {
                    let entries = grouped.entry(config.to_owned()).or_default();
                    if !entries.iter().any(|entry| entry["split"] == split) {
                        entries.push(json!({"split":split,"rows":null}));
                    }
                }
            }
        }
    }
    if grouped.is_empty() {
        grouped.insert("default".into(), vec![json!({"split":"train","rows":null})]);
    }
    let configs: Vec<Value> = grouped
        .into_iter()
        .map(|(config, splits)| json!({"config":config, "splits":splits}))
        .collect();
    Ok(Json(json!({
        "dataset":query.dataset, "revision":info["sha"], "access": access,
        "gated":gated(&info), "license":license(&info), "parquet":parquet, "configs":configs,
    })))
}

#[derive(Deserialize)]
struct Preview {
    dataset: String,
    config: String,
    split: String,
    offset: Option<usize>,
    length: Option<usize>,
}

async fn preview(
    State(database): State<Arc<Database>>,
    Path(project): Path<String>,
    Query(input): Query<Preview>,
) -> DataResult<Json<Value>> {
    let hf = HfClient::new(&database, &project).await?;
    Ok(Json(
        hf.rows(
            &input.dataset,
            &input.config,
            &input.split,
            input.offset.unwrap_or(0),
            input.length.unwrap_or(20),
        )
        .await?,
    ))
}

pub(super) struct HfClient {
    client: Client,
    token: String,
}

pub(super) struct DatasetFile {
    pub(super) path: String,
    pub(super) size: usize,
}

pub(super) struct DatasetFiles {
    pub(super) revision: String,
    pub(super) parquet: bool,
    pub(super) files: Vec<DatasetFile>,
}

impl HfClient {
    pub(super) async fn new(database: &Database, project: &str) -> DataResult<Self> {
        let token = connection(database, project)
            .await?
            .query_one("SELECT token FROM hf_settings WHERE id=1", &[])
            .await?
            .get(0);
        static CLIENT: std::sync::OnceLock<reqwest::Result<Client>> = std::sync::OnceLock::new();
        let client = CLIENT
            .get_or_init(|| {
                Client::builder()
                    .redirect(reqwest::redirect::Policy::custom(|hop| {
                        let same_origin = hop.previous().first().is_some_and(|start| {
                            start.origin() == hop.url().origin()
                                && hop.url().username().is_empty()
                                && hop.url().password().is_none()
                        });
                        if same_origin && hop.previous().len() < 6 {
                            hop.follow()
                        } else {
                            hop.stop()
                        }
                    }))
                    .timeout(Duration::from_secs(35))
                    .user_agent("dualcontextrust/0.1")
                    .build()
            })
            .as_ref()
            .cloned()
            .map_err(|_| DataError::unavailable("Could not configure the Hugging Face client"))?;
        Ok(Self { client, token })
    }

    async fn get(&self, origin: &str, path: &[&str], params: &[(&str, &str)]) -> DataResult<Value> {
        let url = hf_url(origin, path, params)?;
        let mut request = self.client.get(url);
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| hf_error(StatusCode::BAD_GATEWAY, "upstream"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(classify(
                status,
                response
                    .headers()
                    .get("x-error-code")
                    .and_then(|value| value.to_str().ok()),
                !self.token.is_empty(),
                origin == VIEWER,
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| hf_error(StatusCode::BAD_GATEWAY, "upstream"))?
        {
            if body.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err(hf_error(StatusCode::BAD_GATEWAY, "upstream"));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| hf_error(StatusCode::BAD_GATEWAY, "upstream"))
    }

    pub(super) async fn repo_info(
        &self,
        dataset: &str,
        revision: Option<&str>,
    ) -> DataResult<Value> {
        let Some((owner, name)) = repo_id(dataset) else {
            return Err(DataError::bad("invalid-query"));
        };
        let mut path = vec!["api", "datasets", owner, name];
        if let Some(revision) = revision {
            if revision.is_empty() || revision.len() > 200 {
                return Err(DataError::bad("invalid-query"));
            }
            path.extend(["revision", revision]);
        }
        self.get(HUB, &path, &[]).await
    }

    pub(super) async fn dataset_files(
        &self,
        repo: &str,
        config: &str,
        split: &str,
        requested: Option<&str>,
        info: &Value,
    ) -> DataResult<DatasetFiles> {
        let revision = info["sha"]
            .as_str()
            .ok_or_else(|| hf_error(StatusCode::BAD_GATEWAY, "upstream"))?;
        let (owner, name) = repo_id(repo).ok_or_else(|| DataError::bad("invalid-query"))?;
        if requested.is_none() {
            match self.get(VIEWER, &["parquet"], &[("dataset", repo)]).await {
                Ok(viewer) => {
                    let mut files: Vec<_> = array(&viewer["parquet_files"])
                        .iter()
                        .filter_map(|file| {
                            if file["config"] != config || file["split"] != split {
                                return None;
                            }
                            let (directory, tail) = file["url"]
                                .as_str()?
                                .split_once("/resolve/refs%2Fconvert%2Fparquet/")?;
                            if directory != format!("{HUB}/datasets/{repo}") {
                                return None;
                            }
                            let path = tail
                                .split('/')
                                .map(decode_segment)
                                .collect::<Option<Vec<_>>>()?
                                .join("/");
                            Some(DatasetFile {
                                path,
                                size: file_size(file)?,
                            })
                        })
                        .collect();
                    if !files.is_empty() {
                        let converted = self.repo_info(repo, Some("refs/convert/parquet")).await;
                        if let Ok(converted) = converted {
                            if let Some(sha) = converted["sha"].as_str() {
                                files.sort_by(|left, right| left.path.cmp(&right.path));
                                return Ok(DatasetFiles {
                                    revision: sha.into(),
                                    parquet: true,
                                    files,
                                });
                            }
                        }
                    }
                }
                Err(error) if error.0 == StatusCode::TOO_MANY_REQUESTS => return Err(error),
                Err(_) => (),
            }
        }
        let tree = self
            .get(
                HUB,
                &["api", "datasets", owner, name, "tree", revision],
                &[("recursive", "true")],
            )
            .await?;
        let mut files: Vec<_> = array(&tree)
            .iter()
            .filter_map(|file| {
                let path = file["path"].as_str()?;
                (file["type"] == "file"
                    && source_path(path)
                    && !path.eq_ignore_ascii_case("README.md")
                    && super::sources::format_of(path).is_some())
                .then(|| DatasetFile {
                    path: path.to_owned(),
                    size: file_size(file).unwrap_or(0),
                })
            })
            .collect();
        files.sort_by(|left, right| left.path.cmp(&right.path));
        let direct = format!("{config}/{split}/");
        let partial = format!("{config}/partial-{split}/");
        let has_conversion = requested.is_some()
            && files.iter().any(|file| {
                (file.path.starts_with(&direct) || file.path.starts_with(&partial))
                    && file.path.ends_with(".parquet")
            });
        if has_conversion {
            files.retain(|file| {
                (file.path.starts_with(&direct) || file.path.starts_with(&partial))
                    && file.path.ends_with(".parquet")
            });
        } else if let Some(card) = array(&info["cardData"]["configs"])
            .iter()
            .find(|card| card["config_name"] == config)
        {
            let patterns: Vec<&str> = array(&card["data_files"])
                .iter()
                .filter(|file| file["split"] == split)
                .flat_map(|file| {
                    file["path"]
                        .as_str()
                        .into_iter()
                        .chain(array(&file["path"]).iter().filter_map(Value::as_str))
                })
                .collect();
            files.retain(|file| {
                patterns
                    .iter()
                    .any(|pattern| super::sources::glob(pattern, &file.path))
            });
        } else {
            let prefix = format!("{config}/");
            if config != "default" && files.iter().any(|file| file.path.starts_with(&prefix)) {
                files.retain(|file| file.path.starts_with(&prefix));
            }
            if files.iter().any(|file| split_matches(&file.path, split)) {
                files.retain(|file| split_matches(&file.path, split));
            } else if split != "train"
                || files.iter().any(|file| {
                    ["train", "validation", "test"]
                        .iter()
                        .any(|split| split_matches(&file.path, split))
                })
            {
                files.clear();
            }
        }
        if files.is_empty() {
            return Err(hf_error(StatusCode::NOT_FOUND, "entry-not-found"));
        }
        Ok(DatasetFiles {
            revision: revision.into(),
            parquet: has_conversion,
            files,
        })
    }

    pub(super) async fn download(
        &self,
        repo: &str,
        revision: &str,
        path: &str,
        max: usize,
    ) -> DataResult<Vec<u8>> {
        let (owner, name) = repo_id(repo).ok_or_else(|| DataError::bad("invalid-query"))?;
        if !source_path(path) {
            return Err(DataError::bad("invalid-query"));
        }
        let mut segments = vec!["datasets", owner, name, "resolve", revision];
        segments.extend(path.split('/'));
        self.download_segments(&segments, max).await
    }

    pub(super) async fn model_tokenizer(&self, model: &str) -> DataResult<Vec<u8>> {
        let (owner, name) =
            repo_id(model).ok_or_else(|| DataError::bad("Invalid tokenizer model ID"))?;
        self.download_segments(
            &[owner, name, "resolve", "main", "tokenizer.json"],
            64 * 1024 * 1024,
        )
        .await
    }

    async fn download_segments(&self, segments: &[&str], max: usize) -> DataResult<Vec<u8>> {
        let mut url = hf_url(HUB, segments, &[])?;
        for _ in 0..6 {
            let mut request = self.client.get(url.clone());
            if url.host_str() == Some("huggingface.co") && !self.token.is_empty() {
                request = request.bearer_auth(&self.token);
            }
            let mut response = request
                .send()
                .await
                .map_err(|_| hf_error(StatusCode::BAD_GATEWAY, "upstream"))?;
            let status = response.status();
            if status.is_redirection() {
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|location| url.join(location).ok())
                    .filter(download_url)
                    .ok_or_else(|| hf_error(StatusCode::BAD_GATEWAY, "upstream"))?;
                url = location;
                continue;
            }
            if !status.is_success() {
                return Err(classify(
                    status,
                    response
                        .headers()
                        .get("x-error-code")
                        .and_then(|value| value.to_str().ok()),
                    !self.token.is_empty(),
                    false,
                ));
            }
            if response
                .content_length()
                .is_some_and(|size| size > max as u64)
            {
                return Err(hf_error(StatusCode::PAYLOAD_TOO_LARGE, "too-large"));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| hf_error(StatusCode::BAD_GATEWAY, "upstream"))?
            {
                if bytes.len().saturating_add(chunk.len()) > max {
                    return Err(hf_error(StatusCode::PAYLOAD_TOO_LARGE, "too-large"));
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(bytes);
        }
        Err(hf_error(StatusCode::BAD_GATEWAY, "upstream"))
    }

    pub(super) async fn rows(
        &self,
        dataset: &str,
        config: &str,
        split: &str,
        offset: usize,
        limit: usize,
    ) -> DataResult<Value> {
        if repo_id(dataset).is_none()
            || [config, split]
                .iter()
                .any(|s| s.is_empty() || s.len() > 200)
        {
            return Err(DataError::bad("invalid-query"));
        }
        let value = self
            .get(
                VIEWER,
                &["rows"],
                &[
                    ("dataset", dataset),
                    ("config", config),
                    ("split", split),
                    ("offset", &offset.to_string()),
                    ("length", &limit.clamp(1, 100).to_string()),
                ],
            )
            .await?;
        let columns: Vec<Value> = array(&value["features"]).iter().filter_map(|feature| {
            Some(json!({
                "name":feature["name"].as_str()?,
                "type":feature["type"]["dtype"].as_str().or_else(|| feature["type"]["_type"].as_str()).unwrap_or("unknown"),
            }))
        }).collect();
        let entries = array(&value["rows"]);
        let rows: Vec<&Value> = entries
            .iter()
            .map(|entry| &entry["row"])
            .filter(|row| row.is_object())
            .collect();
        let truncated = value["partial"] == true
            || entries
                .iter()
                .any(|entry| !array(&entry["truncated_cells"]).is_empty());
        Ok(
            json!({"columns":columns, "rows":rows, "offset":offset, "total":value["num_rows_total"], "truncated":truncated}),
        )
    }
}

fn file_size(file: &Value) -> Option<usize> {
    file["size"]
        .as_u64()
        .and_then(|size| usize::try_from(size).ok())
}

fn source_path(path: &str) -> bool {
    !path.contains(['\\', '?', '#'])
        && path.len() <= 2000
        && path.split('/').all(|part| {
            !part.is_empty() && !part.starts_with('.') && !part.chars().any(char::is_control)
        })
}

fn decode_segment(segment: &str) -> Option<String> {
    let mut decoded = Vec::new();
    let mut bytes = segment.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    let result = String::from_utf8(decoded).ok()?;
    (!result.contains('/') && source_path(&result)).then_some(result)
}

fn download_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            host == "huggingface.co"
                || host.ends_with(".huggingface.co")
                || host.ends_with(".hf.co")
        })
}

fn split_matches(path: &str, split: &str) -> bool {
    let names: &[&str] = match split {
        "train" => &["train", "training"],
        "validation" => &["validation", "valid", "dev", "val"],
        "test" => &["test", "testing", "eval", "evaluation"],
        _ => &[split],
    };
    path.split(['/', '.', '_', '-'])
        .any(|part| names.iter().any(|name| part.eq_ignore_ascii_case(name)))
}

fn hf_url(origin: &str, path: &[&str], params: &[(&str, &str)]) -> DataResult<Url> {
    let mut url =
        Url::parse(origin).map_err(|_| DataError::unavailable("Invalid Hugging Face origin"))?;
    url.path_segments_mut()
        .map_err(|_| DataError::unavailable("Invalid Hugging Face URL"))?
        .extend(path.iter().copied());
    if !params.is_empty() {
        url.query_pairs_mut().extend_pairs(params.iter().copied());
    }
    Ok(url)
}

pub(super) fn repo_id(dataset: &str) -> Option<(&str, &str)> {
    let (owner, name) = dataset.split_once('/')?;
    let valid = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(name)).then_some((owner, name))
}

pub(super) fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn gated(value: &Value) -> bool {
    value["gated"] == true || matches!(value["gated"].as_str(), Some("manual" | "auto"))
}

pub(super) fn license(value: &Value) -> Option<&str> {
    value["cardData"]["license"]
        .as_str()
        .or_else(|| {
            array(&value["cardData"]["license"])
                .first()
                .and_then(Value::as_str)
        })
        .or_else(|| {
            array(&value["tags"])
                .iter()
                .filter_map(Value::as_str)
                .find_map(|tag| tag.strip_prefix("license:"))
        })
}

fn classify(status: StatusCode, code: Option<&str>, token: bool, viewer: bool) -> DataError {
    let (response, code) = match (code, status) {
        (Some("GatedRepo"), _) => (StatusCode::FORBIDDEN, "gated"),
        (Some("EntryNotFound"), _) => (StatusCode::NOT_FOUND, "entry-not-found"),
        (Some("RevisionNotFound"), _) => (StatusCode::NOT_FOUND, "revision-not-found"),
        (_, StatusCode::TOO_MANY_REQUESTS) => (status, "rate-limited"),
        (_, StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY) => {
            (StatusCode::BAD_REQUEST, "bad-request")
        }
        (_, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) if viewer => {
            (StatusCode::FAILED_DEPENDENCY, "viewer-unavailable")
        }
        (_, StatusCode::UNAUTHORIZED) => (
            status,
            if token {
                "invalid-token"
            } else {
                "auth-required"
            },
        ),
        (_, StatusCode::FORBIDDEN) => (status, "forbidden"),
        (_, StatusCode::NOT_FOUND) => (status, "not-found"),
        _ => (StatusCode::BAD_GATEWAY, "upstream"),
    };
    hf_error(response, code)
}

fn hf_error(status: StatusCode, code: &str) -> DataError {
    DataError(status, json!({"error":code,"code":code}))
}
