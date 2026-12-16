use super::Grant;
use crate::{
    api::mcp,
    domain::{
        workspace::{RunRequest, RunSource},
        Application, Coverage, Effort, Query, Size,
    },
};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    query: String,
    effort: Option<String>,
    size: Option<String>,
}

fn parse(params: &Value) -> Option<Query> {
    if params.get("name")?.as_str()? != "augment_context" || params.get("_meta").is_some() {
        return None;
    }
    let args: Arguments = serde_json::from_value(params.get("arguments")?.clone()).ok()?;
    let text = args.query.trim();
    if text.is_empty()
        || text.len() > 8192
        || text.contains('\0')
        || args.effort.is_some_and(|e| e != "light")
        || args.size.is_some_and(|s| s != "small")
    {
        return None;
    }
    Some(Query {
        query: text.into(),
        effort: Effort::Light,
        size: Some(Size::Small),
    })
}

pub(super) async fn dispatch(
    State((app, slots)): State<(Arc<dyn Application>, Arc<Semaphore>)>,
    Extension(grant): Extension<Grant>,
    Json(message): Json<Value>,
) -> Response {
    let method = message["method"].as_str().unwrap_or("");
    if message["jsonrpc"] != "2.0" {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if method == "notifications/initialized" && message.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let id = &message["id"];
    if !id.is_string() && !id.is_i64() && !id.is_u64() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let rpc_error = |code: i32, note: &str| {
        Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":note}})).into_response()
    };
    let result = match method {
        "initialize" | "ping" => {
            let clean = json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"protocolVersion":message["params"]["protocolVersion"]}});
            return Json(
                mcp::dispatch(&*app, &grant.project, clean)
                    .await
                    .unwrap_or_default(),
            )
            .into_response();
        }
        "tools/list" => {
            json!({"tools":[{"name":"augment_context","description":"Look up supporting evidence in the configured project. Provide a short question without credentials or private data.","inputSchema":{"type":"object","required":["query"],"additionalProperties":false,"properties":{"query":{"type":"string","minLength":1,"maxLength":8192},"effort":{"enum":["light"]},"size":{"enum":["small"]}}}}]})
        }
        "tools/call" => {
            let Some(query) = parse(&message["params"]) else {
                return rpc_error(-32602, "Invalid integration query");
            };
            let Ok(_permit) = slots.try_acquire() else {
                return StatusCode::TOO_MANY_REQUESTS.into_response();
            };
            let mut request = RunRequest::api(query);
            request.source = RunSource::Integration;
            let result = tokio::time::timeout(
                Duration::from_secs(90),
                app.context(&grant.project, request),
            )
            .await;
            match result {
                Ok(Ok(result))
                    if result.answer.coverage != Coverage::None || result.warnings.is_empty() =>
                {
                    let answer = result.answer;
                    json!({"content":[{"type":"text","text":if answer.context.is_empty() {"No verified evidence."} else {&answer.context}}],"structuredContent":answer})
                }
                Ok(_) => {
                    json!({"isError":true,"content":[{"type":"text","text":"Context lookup failed"}]})
                }
                Err(_) => return StatusCode::GATEWAY_TIMEOUT.into_response(),
            }
        }
        _ => return rpc_error(-32601, "Method not found"),
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn server_sets_limits_and_rejects_extra_arguments() {
        let mut p = json!({"name":"augment_context","arguments":{"query":" test "}});
        let q = parse(&p).unwrap();
        assert_eq!(q.query, "test");
        assert!(matches!(q.size, Some(Size::Small)));
        for args in [
            json!({"query":" "}),
            json!({"query":"test","project":"other"}),
            json!({"query":"test","effort":"high"}),
            json!({"query":"가".repeat(2731)}),
        ] {
            p["arguments"] = args;
            assert!(parse(&p).is_none());
        }
    }
}
