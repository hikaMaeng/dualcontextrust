use super::Store;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const TEXT_LIMIT: usize = 60_000;
pub(super) const CALL_LIMIT: usize = 300;

#[derive(Clone)]
pub(super) struct Tags {
    pub node: String,
    pub stage: &'static str,
    pub researcher: Option<String>,
    pub router: Option<String>,
}

pub(super) struct Activity<'a> {
    pub store: &'a dyn Store,
    pub project: &'a str,
    pub run: &'a str,
}

impl Activity<'_> {
    pub async fn current(&self) -> Value {
        match self.store.read_run_activity(self.project, self.run).await {
            Ok(value) => value,
            Err(error) => {
                eprintln!("run activity {}: {error}", self.run);
                Value::Null
            }
        }
    }

    pub async fn save(&self, phase: &str, value: &Value) {
        if self.run.is_empty() {
            return;
        }
        let mut value = value.clone();
        if let Some(calls) = value["calls"].as_array() {
            value["usage"] = json!(compact_calls(calls));
        }
        if let Err(error) = self
            .store
            .record_run_activity(self.project, self.run, phase, &value)
            .await
        {
            eprintln!("run activity {}: {error}", self.run);
        }
    }
}

pub(super) fn compact_calls(calls: &[Value]) -> Vec<Value> {
    calls.iter().map(|call| {
        let mut record=json!({"node":call["node"],"stage":call["stage"],"kind":call["kind"],
            "server":call["server"],"model":call["model"],"at":call["at"],"ok":call["ok"],"ms":call["ms"],
            "input":call["tokens"]["input"],"output":call["tokens"]["output"],"reasoning":call["tokens"]["reasoning"],
            "estimatedInput":call["tokens"]["estimatedInput"],"estimatedOutput":call["tokens"]["estimatedOutput"],
            "source":call["tokens"]["source"]});
        for tag in ["researcher","router"] {
            if let Some(field)=call.get(tag) { record[tag]=field.clone(); }
        }
        record
    }).collect()
}

pub(crate) fn request_usage(calls: &[Value], route: &[Value]) -> Value {
    usage(
        &json!({"route":{"usage":compact_calls(calls)}}),
        None,
        &[],
        route,
        &Value::Null,
    )
}

pub(super) struct CallResult<'a> {
    pub kind: &'static str,
    pub server: &'a str,
    pub model: &'a str,
    pub prompt: &'a str,
    pub time: Instant,
    pub at: String,
    pub response: Option<&'a str>,
    pub error: Option<String>,
    pub usage: Option<&'a Value>,
    pub attempts: usize,
}

pub(super) fn call(tags: &Tags, report: CallResult<'_>) -> Value {
    let estimate_in = estimate(report.prompt);
    let estimate_out = report.response.map_or(0, estimate);
    let usage = report.usage.unwrap_or(&Value::Null);
    let server_in = usage["prompt_tokens"].as_u64();
    let server_out = if report.kind == "embedding" {
        server_in.map(|_| 0)
    } else {
        usage["completion_tokens"].as_u64()
    };
    let ok = report.error.is_none();
    let source = match (server_in, server_out, ok) {
        (Some(_), Some(_), _) => "server",
        (Some(_), _, _) | (_, Some(_), _) => "mixed",
        (_, _, true) => "estimate",
        _ => "none",
    };
    let token = json!({"input":server_in.unwrap_or(if ok {estimate_in} else {0}),
        "output":server_out.unwrap_or(if ok {estimate_out} else {0}),
        "reasoning":usage.pointer("/completion_tokens_details/reasoning_tokens").and_then(Value::as_u64).unwrap_or(0),
        "source":source,"estimatedInput":estimate_in,"estimatedOutput":estimate_out});
    let mut value = json!({"node":tags.node,"stage":tags.stage,"at":now(),"started":report.at,
        "kind":report.kind,"server":report.server,"model":report.model,"ok":ok,
        "ms":report.time.elapsed().as_millis() as u64,"tokens":token,
        "prompt":report.prompt.chars().take(TEXT_LIMIT).collect::<String>(),
        "response":report.response.map(|text| text.chars().take(TEXT_LIMIT).collect::<String>()),
        "truncated":report.prompt.chars().count()>TEXT_LIMIT || report.response.is_some_and(|text|text.chars().count()>TEXT_LIMIT),
        "error":report.error,"attempts":report.attempts});
    if let Some(researcher) = &tags.researcher {
        value["researcher"] = json!(researcher);
    }
    if let Some(router) = &tags.router {
        value["router"] = json!(router);
    }
    value
}

pub(crate) fn estimate(text: &str) -> u64 {
    crate::tokenizer::count(text)
}

pub(crate) fn size(text: &str) -> Value {
    json!({"tokens":estimate(text),"chars":text.encode_utf16().count()})
}

pub(super) fn now() -> String {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = elapsed.as_secs();
    let days = 719_468 + (seconds / 86_400) as i64;
    // Convert UTC days since Unix epoch into Gregorian calendar components.
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_of_year = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_of_year + 2) / 5 + 1;
    let month = if month_of_year < 10 {
        month_of_year + 3
    } else {
        month_of_year - 9
    };
    let year = era * 400 + year_of_era + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        elapsed.subsec_millis()
    )
}

pub(crate) fn phases(activity: &Value) -> impl Iterator<Item = &Value> {
    ["route", "research", "write", "before", "after"]
        .into_iter()
        .filter_map(|phase| activity.get(phase))
        .chain(
            activity
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(phase, value)| {
                    (phase == "cite-plan" || phase.starts_with("cite-item:")).then_some(value)
                }),
        )
}

pub(crate) fn nodes(activity: &Value) -> BTreeMap<String, Value> {
    let mut nodes = BTreeMap::new();
    for phase in phases(activity) {
        if let Some(details) = phase["nodes"].as_object() {
            nodes.extend(details.clone());
        }
        for call in phase["calls"].as_array().into_iter().flatten() {
            let Some(key) = call["node"].as_str() else {
                continue;
            };
            if call["kind"] != "chat" || call["attempts"] == 0 {
                continue;
            }
            let entry = nodes
                .entry(key.into())
                .or_insert_with(|| json!({"key":key,"at":phase["at"],"calls":[]}));
            let purpose = call["stage"].as_str().unwrap_or_default();
            let section = match purpose {
                "prerequisites" => "prerequisitesCalls",
                "assess" => "assessCalls",
                "synthesize" => "synthesizeCalls",
                "fit" => "fitCalls",
                _ => "calls",
            };
            if !entry[section].is_array() {
                entry[section] = json!([]);
            }
            if let Some(calls) = entry[section].as_array_mut() {
                let mut record = json!({"seq":calls.len()+1,"prompt":call["prompt"],"response":call["response"],
                    "ms":call["ms"],"at":call["started"],"truncated":call["truncated"],"attempts":call["attempts"],
                    "server":call["server"],"model":call["model"]});
                if call["ok"] == true {
                    record["tokens"] = call["tokens"].clone();
                } else {
                    record["error"] = call["error"].clone();
                }
                if matches!(
                    purpose,
                    "analyze"
                        | "prerequisites"
                        | "dedupe"
                        | "answer"
                        | "evaluate"
                        | "assess"
                        | "synthesize"
                        | "fit"
                ) {
                    record["purpose"] = json!(purpose);
                }
                calls.push(record);
            }
        }
    }
    nodes
}

pub(crate) fn usage(
    activity: &Value,
    context: Option<&str>,
    pairs: &[Value],
    route: &[Value],
    plan: &Value,
) -> Value {
    if activity
        .as_object()
        .is_none_or(|entries| entries.is_empty())
    {
        return Value::Null;
    }
    let mut requests = phases(activity)
        .flat_map(|phase| phase["usage"].as_array().into_iter().flatten().cloned())
        .collect::<Vec<_>>();
    requests.sort_by(|a, b| a["at"].as_str().cmp(&b["at"].as_str()));
    let mut tallies: BTreeMap<String, Value> = BTreeMap::new();
    let tags = [
        "node",
        "stage",
        "kind",
        "server",
        "model",
        "researcher",
        "router",
    ];
    let counters = [
        "input",
        "output",
        "reasoning",
        "estimatedInput",
        "estimatedOutput",
        "ms",
    ];
    for (index, request) in requests.iter_mut().enumerate() {
        request["seq"] = json!(index + 1);
        let tag_object = tags
            .iter()
            .filter_map(|&key| {
                request
                    .get(key)
                    .map(|value| (key.to_owned(), value.clone()))
            })
            .collect();
        let mut tag_value = Value::Object(tag_object);
        let row = tallies.entry(tag_value.to_string()).or_insert_with(|| {
            for key in counters.into_iter().chain(["calls", "failed", "measured"]) {
                tag_value[key] = json!(0);
            }
            tag_value
        });
        row["calls"] = json!(row["calls"].as_u64().unwrap_or(0) + 1);
        row["failed"] =
            json!(row["failed"].as_u64().unwrap_or(0) + u64::from(request["ok"] == false));
        row["measured"] =
            json!(row["measured"].as_u64().unwrap_or(0) + u64::from(request["source"] == "server"));
        for key in counters {
            row[key] = json!(row[key].as_u64().unwrap_or(0) + request[key].as_u64().unwrap_or(0));
        }
    }

    let mut contexts: BTreeMap<String, Value> = BTreeMap::new();
    let mut materials: BTreeMap<(String, String), Vec<&str>> = BTreeMap::new();
    for pair in pairs {
        let node = pair["item"]
            .as_str()
            .map_or("classic".into(), |item| format!("item:{item}"));
        let Some(researcher) = pair["researcher"].as_str() else {
            continue;
        };
        let texts = materials.entry((node, researcher.into())).or_default();
        for text in pair["materials"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["text"].as_str())
        {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
    }
    let material = materials
        .into_iter()
        .map(|((node, researcher), texts)| {
            let mut usage = size(&texts.join("\n\n"));
            usage["node"] = json!(node);
            usage["researcher"] = json!(researcher);
            usage["count"] = json!(texts.len());
            usage
        })
        .collect::<Vec<_>>();
    let routes=route.iter().filter(|entry|entry["kind"]!="procedure").map(|entry| {
        let node=entry["item"].as_str().map_or("classic".into(),|item|format!("item:{item}"));
        let input=entry["steps"].as_array().and_then(|steps|steps.first()).map_or(0, |step|step["input"].as_u64().unwrap_or(0));
        json!({"node":node,"router":entry["group"].as_str().or_else(||entry["researcher"].as_str()).unwrap_or_default(),
            "candidates":input,"selected":entry["selected"].as_array().map_or(0,Vec::len)})
    }).collect::<Vec<_>>();
    for item in plan["items"].as_array().into_iter().flatten() {
        if let (Some(id), Some(text)) = (item["id"].as_str(), item["context"].as_str()) {
            contexts.insert(format!("item:{id}"), size(text));
        }
    }
    if plan.is_null() {
        if let Some(text) = context {
            contexts.insert("classic".into(), size(text));
        }
    }
    let dropped = requests.len().saturating_sub(CALL_LIMIT);
    requests.truncate(CALL_LIMIT);
    json!({"tokenizer":"Qwen3.5 BPE","entries":tallies.into_values().collect::<Vec<_>>(),"requests":requests,
        "droppedRequests":dropped,"materials":material,"routes":routes,"contexts":contexts,"context":context.map(size)})
}
