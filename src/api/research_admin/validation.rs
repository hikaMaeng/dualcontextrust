use super::{bad, conflict, integer, items, required_text, Entity};
use crate::domain::AppError;
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub(super) fn entity(
    entity: Entity,
    mut row: Value,
    existing: Option<&Value>,
    config: &Value,
    datasets: &[Value],
) -> Result<Value, AppError> {
    if !row.is_object() {
        return Err(bad("Expected a JSON object"));
    }
    row["name"] = json!(required_text(&row, "name")?);
    let name_taken = items(&config[entity.key()]).iter().any(|other| {
        other["name"] == row["name"]
            && existing.is_none_or(|existing| other["id"] != existing["id"])
    });
    if name_taken {
        return Err(conflict(match entity {
            Entity::Group => "group name already exists",
            Entity::Router => "router name already exists",
            Entity::Researcher => "researcher name already exists",
            Entity::Procedure => "procedure name already exists",
        }));
    }
    match entity {
        Entity::Researcher => researcher(row, existing, config, datasets),
        Entity::Procedure => Ok(json!({
            "name": row["name"], "appliesWhen": text_list(&row,"appliesWhen")?,
            "steps":text_list(&row,"steps")?, "impacts":text_list(&row,"impacts")?,
            "outputFormat":optional_text(&row,"outputFormat","")?, "enabled":flag(&row,"enabled",true)?
        })),
        Entity::Router => {
            stage(&mut row["stage"])?;
            Ok(json!({"name":row["name"], "stage":row["stage"]}))
        }
        Entity::Group => {
            let router = integer(&row["routerId"]);
            let procedure = optional_id(&row, "procedureRouterId")?;
            let valid = |id| {
                items(&config["routers"])
                    .iter()
                    .any(|candidate| candidate["id"] == id)
            };
            if !router.is_some_and(valid) || procedure.is_some_and(|id| !valid(id)) {
                return Err(bad("routerId or procedureRouterId does not exist"));
            }
            Ok(
                json!({"name":row["name"],"description":optional_text(&row,"description","")?,"routerId":router,"procedureRouterId":procedure}),
            )
        }
    }
}

fn researcher(
    mut row: Value,
    existing: Option<&Value>,
    config: &Value,
    datasets: &[Value],
) -> Result<Value, AppError> {
    let group_id = optional_id(&row, "groupId")?
        .or_else(|| existing.and_then(|item| integer(&item["groupId"])))
        .unwrap_or(1);
    if !items(&config["groups"])
        .iter()
        .any(|group| group["id"] == group_id)
    {
        return Err(bad("groupId does not exist"));
    }
    let mut linked = Vec::new();
    for value in optional_list(&row, "procedureIds")? {
        let id = integer(value).ok_or_else(|| bad("procedureIds must contain integers"))?;
        if linked.contains(&id)
            || !items(&config["procedures"])
                .iter()
                .any(|procedure| procedure["id"] == id)
        {
            return Err(bad("procedureIds must identify different known procedures"));
        }
        linked.push(id);
    }
    let default = match row.get("defaultProcedureId") {
        Some(_) => optional_id(&row, "defaultProcedureId")?,
        None => existing
            .and_then(|item| integer(&item["defaultProcedureId"]))
            .filter(|id| linked.contains(id)),
    };
    if default.is_some_and(|id| !linked.contains(&id)) {
        return Err(bad("defaultProcedureId is not in procedureIds"));
    }
    if row.get("router").is_some_and(|value| !value.is_null()) {
        stage(&mut row["router"])?;
    }
    let typ = required_text(&row, "type")?;
    let mut source = row["config"].clone();
    source_config(&typ, &mut source, datasets)?;
    let profile = row
        .get("routing")
        .or_else(|| existing.and_then(|item| item.get("routing")))
        .cloned()
        .unwrap_or(Value::Null);
    if !profile.is_null() {
        if !profile.is_object() {
            return Err(bad("routing must be an object or null"));
        }
        for field in ["embeddingText", "scope", "exclude"] {
            optional_text(&profile, field, "")?;
        }
        if text_list(&profile, "examples")?.len() > 50 {
            return Err(bad("routing accepts at most 50 examples"));
        }
    }
    Ok(json!({
        "name":row["name"],"description":optional_text(&row,"description","")?,
        "keywords":text_list(&row,"keywords")?,"enabled":flag(&row,"enabled",true)?,"type":typ,
        "config":source,"procedureIds":linked,"defaultProcedureId":default,"groupId":group_id,
        "router":row["router"],"routing":profile,
    }))
}

fn source_config(kind: &str, config: &mut Value, datasets: &[Value]) -> Result<(), AppError> {
    if !config.is_object() {
        return Err(bad("config must be an object"));
    }
    let top_k = optional_integer(config, "topK", 1, 20)?.unwrap_or(if kind == "duckduckgo" {
        5
    } else {
        3
    });
    config["topK"] = json!(top_k);
    match kind {
        "documents" => {}
        "duckduckgo" => {
            flag(config, "rewrite", false)?;
        }
        "folder" => {
            required_text(config, "path")?;
        }
        "pgvector" | "hybrid" => {
            if let Some(dataset) = optional_integer(config, "datasetId", 1, i32::MAX)? {
                if !datasets.iter().any(|row| row["id"] == dataset) {
                    return Err(bad(format!("dataset {dataset} not found")));
                }
                optional_integer(config, "perDoc", 1, 20)?;
            } else if kind == "hybrid" {
                return Err(bad("datasetId is required for hybrid search"));
            } else {
                for field in ["table", "vectorColumn", "textColumn"] {
                    if !identifier(&required_text(config, field)?) {
                        return Err(bad(format!("invalid {field}")));
                    }
                }
                if [
                    "researchers",
                    "procedures",
                    "routing_queries",
                    "routing_findings",
                    "routing_checks",
                    "datasets",
                    "dataset_builds",
                ]
                .contains(&config["table"].as_str().unwrap_or_default())
                    || config["table"]
                        .as_str()
                        .is_some_and(|table| table.starts_with("dc_"))
                {
                    return Err(bad("table-not-allowed"));
                }
                for field in ["titleColumn", "reducedColumn", "idColumn"] {
                    if let Some(value) = config.get(field) {
                        if !value.as_str().is_some_and(identifier) {
                            return Err(bad(format!("invalid {field}")));
                        }
                    }
                }
                if config.get("reducedColumn").is_some()
                    && optional_integer(config, "reducedDim", 1, i32::MAX)?.is_none()
                {
                    return Err(bad(
                        "reducedDimension is required when reducedColumn is present",
                    ));
                }
                optional_integer(config, "snippetChars", 100, 8000)?;
            }
            if config.get("minScore").is_some() {
                decimal(config, "minScore")?;
            }
            flag(config, "identifierSearch", false)?;
        }
        "codebase" => {
            if let Some(value) = config.get("tokenEnv") {
                if !value
                    .as_str()
                    .is_some_and(crate::infra::database::Database::valid_git_token_env)
                {
                    return Err(bad(
                        "tokenEnv must name a DUALCONTEXT_GIT_TOKEN environment variable",
                    ));
                }
            }
            match config["source"].as_str() {
                Some("git") => {
                    let url = reqwest::Url::parse(&required_text(config, "url")?)
                        .map_err(|_| bad("Invalid repository URL"))?;
                    if url.scheme() != "https"
                        || !url.has_host()
                        || !url.username().is_empty()
                        || url.password().is_some()
                    {
                        return Err(bad("Repository URL must use HTTPS without credentials"));
                    }
                    if flag(config, "projects", false)? {
                        return Err(bad("projects requires a directory repository"));
                    }
                }
                Some("directory") => {
                    required_text(config, "path")?;
                }
                _ => return Err(bad("Unknown repository source")),
            }
            for (field, min, max) in [
                ("refreshHours", 0, 720),
                ("maxFiles", 10, 5000),
                ("maxRepoMB", 1, 500),
                ("maxIndexSeconds", 10, 600),
            ] {
                optional_integer(config, field, min, max)?;
            }
        }
        "crawler" => {
            let starts = text_list(config, "startUrls")?;
            if starts.is_empty() || starts.len() > 10 {
                return Err(bad("startUrls must contain 1–10 URLs"));
            }
            let domains = text_list(config, "allowedDomains")?;
            if domains.len() > 10
                || domains.iter().any(|domain| {
                    !domain
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'.'))
                })
            {
                return Err(bad("allowedDomains requires up to 10 domain names"));
            }
            for value in &starts {
                let url = reqwest::Url::parse(value).map_err(|_| bad("Invalid start URL"))?;
                let host = url.host_str().ok_or_else(|| bad("Invalid start URL"))?;
                if value.len() > 2000
                    || !matches!(url.scheme(), "http" | "https")
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || (!domains.is_empty()
                        && !domains.iter().any(|domain| {
                            host == domain.to_ascii_lowercase()
                                || host
                                    .strip_suffix(&domain.to_ascii_lowercase())
                                    .is_some_and(|prefix| prefix.ends_with('.'))
                        }))
                {
                    return Err(bad("startUrls must use an allowed domain"));
                }
            }
            for field in ["includePatterns", "excludePatterns"] {
                text_list(config, field)?;
            }
            crate::infra::database::Database::validate_crawl_patterns(config)?;
            for (field, min, max) in [
                ("depth", 0, 3),
                ("maxPages", 1, 200),
                ("delayMs", 500, 60000),
                ("refreshHours", 1, 720),
                ("maxCrawlSeconds", 10, 600),
                ("chunkChars", 300, 4000),
                ("perPage", 1, 5),
            ] {
                optional_integer(config, field, min, max)?;
            }
            if config.get("minScore").is_some() {
                decimal(config, "minScore")?;
            }
        }
        _ => return Err(bad("Unknown researcher type")),
    }
    Ok(())
}

pub(super) fn stage(body: &mut Value) -> Result<(), AppError> {
    let steps = body["steps"]
        .as_array_mut()
        .ok_or_else(|| bad("Router steps are required"))?;
    if !(1..=6).contains(&steps.len()) {
        return Err(bad("A router must have 1–6 steps"));
    }
    for step in steps {
        if !step.is_object() {
            return Err(bad("Invalid router step"));
        }
        let typ = required_text(step, "type")?;
        let default_error = if typ == "keyword" { "none" } else { "keyword" };
        let policy = optional_text(step, "onError", default_error)?;
        if !matches!(policy.as_str(), "skip" | "keyword" | "none") {
            return Err(bad("Unsupported onError policy"));
        }
        step["onError"] = json!(policy);
        step["parts"] = json!(flag(step, "parts", true)?);
        bounded_integer(step, "topK", 1, 20)?;
        match typ.as_str() {
            "keyword" => {}
            "embedding" => {
                decimal(step, "minScore")?;
                decimal(step, "margin")?;
                if !matches!(
                    optional_text(step, "text", "combined")?.as_str(),
                    "combined" | "embedding-text"
                ) {
                    return Err(bad("Invalid embedding text selection"));
                }
                flag(step, "examples", false)?;
            }
            "llm" => {
                required_text(step, "prompt")?;
                flag(step, "showScores", false)?;
                flag(step, "allowNone", false)?;
                flag(step, "scope", false)?;
            }
            _ => return Err(bad("Unknown router step")),
        }
    }
    Ok(())
}

pub(super) fn display_stage(body: &mut Value) {
    if let Some(steps) = body.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if step["type"] == "keyword" && step.get("onError").is_none() {
                step["onError"] = json!("none");
            }
            if step["type"] == "embedding" && step.get("text").and_then(Value::as_str) == Some("") {
                step["text"] = json!("combined");
            }
        }
    }
}

pub(super) fn common_router(body: &mut Value) -> Result<(), AppError> {
    if !body.is_object() || !body["split"].is_object() {
        return Err(bad("Router split settings are required"));
    }
    let split = &mut body["split"];
    if !matches!(split["method"].as_str(), Some("none" | "heuristic" | "llm")) {
        return Err(bad("Invalid split method"));
    }
    bounded_integer(split, "maxParts", 2, 8)?;
    bounded_integer(split, "minChars", 1, 100)?;
    bounded_integer(split, "partTopK", 1, 5)?;
    required_text(split, "prompt")?;
    stage(&mut body["procedure"])
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() < 64
        && value.bytes().enumerate().all(|(i, byte)| {
            byte == b'_' || byte.is_ascii_lowercase() || (i > 0 && byte.is_ascii_digit())
        })
}

pub(super) fn optional_text(body: &Value, field: &str, default: &str) -> Result<String, AppError> {
    body.get(field).map_or_else(
        || Ok(default.to_owned()),
        |value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| bad(format!("{field} must be a string")))
        },
    )
}

pub(super) fn flag(body: &Value, field: &str, default: bool) -> Result<bool, AppError> {
    body.get(field).map_or(Ok(default), |value| {
        value
            .as_bool()
            .ok_or_else(|| bad(format!("{field} must be a boolean")))
    })
}

pub(super) fn optional_id(body: &Value, field: &str) -> Result<Option<i32>, AppError> {
    if body[field].is_null() {
        Ok(None)
    } else {
        integer(&body[field])
            .map(Some)
            .ok_or_else(|| bad(format!("{field} must be an integer or null")))
    }
}

pub(super) fn bounded_integer(
    body: &Value,
    field: &str,
    min: i32,
    max: i32,
) -> Result<i32, AppError> {
    integer(&body[field])
        .filter(|value| (min..=max).contains(value))
        .ok_or_else(|| {
            bad(format!(
                "{field} must be an integer between {min} and {max}"
            ))
        })
}

fn optional_integer(
    body: &Value,
    field: &str,
    min: i32,
    max: i32,
) -> Result<Option<i32>, AppError> {
    body.get(field)
        .map(|_| bounded_integer(body, field, min, max))
        .transpose()
}

fn decimal(body: &Value, field: &str) -> Result<(), AppError> {
    if body[field]
        .as_f64()
        .is_some_and(|value| (0.0..=1.0).contains(&value))
    {
        Ok(())
    } else {
        Err(bad(format!("{field} must be between 0 and 1")))
    }
}

pub(super) fn optional_list<'a>(body: &'a Value, field: &str) -> Result<&'a [Value], AppError> {
    body.get(field).map_or(Ok(&[]), |value| {
        value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| bad(format!("{field} must be an array")))
    })
}

pub(super) fn text_list(body: &Value, field: &str) -> Result<Vec<String>, AppError> {
    optional_list(body, field)?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| bad(format!("{field} must contain non-empty strings")))
        })
        .collect()
}

pub(super) fn id_list(body: &Value, field: &str) -> Result<BTreeSet<i32>, AppError> {
    optional_list(body, field)?
        .iter()
        .map(|value| integer(value).ok_or_else(|| bad(format!("{field} must contain integers"))))
        .collect()
}
