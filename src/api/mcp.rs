use crate::domain::{
    invocation_key, validate_project,
    workspace::{RunRequest, RunSource},
    AppError, Application, Progress, Query,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::mpsc,
    task::{AbortHandle, Id, JoinSet},
};

const TOOL: &str = "augment_context";
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_MESSAGE: u64 = 64 * 1024;
const MAX_PENDING: usize = 32;

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn id_key(id: &Value) -> Option<String> {
    (id.is_string() || id.is_i64() || id.is_u64()).then(|| id.to_string())
}

pub(super) async fn dispatch(
    app: &dyn Application,
    project: &str,
    message: Value,
) -> Option<Value> {
    dispatch_progress(app, project, message, None).await
}

async fn dispatch_progress(
    app: &dyn Application,
    project: &str,
    message: Value,
    progress: Option<Progress>,
) -> Option<Value> {
    let method = message.get("method").and_then(Value::as_str);
    let id = message.get("id");
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || method.is_none()
        || id.is_some_and(|id| id_key(id).is_none())
    {
        return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
    }
    let params = &message["params"];
    if id.is_none() && method == Some("notifications/cancelled") {
        if let Some(key) = params["invocationKey"]
            .as_str()
            .and_then(|key| invocation_key(key).ok())
        {
            if let Err(error) = app.cancel_invocation(project, &key).await {
                eprintln!("cancel invocation: {error}");
            }
        }
        return None;
    }
    let id = id?.clone();
    let result = match method? {
        "initialize" => {
            let wanted = params["protocolVersion"].as_str();
            let version = wanted
                .filter(|v| VERSIONS.contains(v))
                .unwrap_or(VERSIONS[0]);
            json!({"protocolVersion": version, "capabilities": {"tools": {}},
                "serverInfo": {"name": "dualcontext", "version": env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": [{
            "name": TOOL,
            "description": "Builds reference context from the project's specialist researchers and procedures. Use it for an information need that general knowledge cannot cover. The client writes the final answer from the context.",
            "inputSchema": {
                "type": "object", "required": ["query"],
                "properties": {
                    "query": {"type": "string", "minLength": 1, "description": "One information need in the user's own words."},
                    "effort": {"enum": ["light", "middle", "high", "xhigh"], "description": "light (default): direct research. middle: analyze needs and dependencies. high/xhigh: evaluate and reinforce the context. Above light may outlast the client's timeout."},
                    "size": {"enum": ["small", "medium", "large"], "description": "Optional final context size. Omit to return all gathered context."}
                }
            }
        }]}),
        "tools/call" => {
            if params["name"].as_str() != Some(TOOL) {
                return Some(rpc_error(id, -32602, "Unknown tool"));
            }
            let Ok(query) = serde_json::from_value::<Query>(params["arguments"].clone()) else {
                return Some(rpc_error(id, -32602, "Invalid augment_context arguments"));
            };
            let invocation = match params.pointer("/_meta/dualcontextInvocation") {
                None => None,
                Some(raw) => match raw.as_str().and_then(|key| invocation_key(key).ok()) {
                    Some(key) => Some(key),
                    None => return Some(rpc_error(id, -32602, "Invalid invocation key")),
                },
            };
            augment(app, project, query, progress, invocation.as_deref()).await
        }
        _ => return Some(rpc_error(id, -32601, "Method not found")),
    };
    Some(rpc_result(id, result))
}

async fn augment(
    app: &dyn Application,
    project: &str,
    query: Query,
    progress: Option<Progress>,
    invocation: Option<&str>,
) -> Value {
    let start = Instant::now();
    let effort = query.effort.label();
    let query_size = query.size.map(|size| size.label());
    let size = query_size
        .map(|size| format!(" size={size}"))
        .unwrap_or_default();
    let mut request = RunRequest::api(query);
    request.source = RunSource::Mcp;
    match app
        .context_invocation(project, request, progress, invocation)
        .await
    {
        Ok(result) => {
            let answer = result.answer;
            let expired = result
                .plan
                .as_ref()
                .is_some_and(|plan| plan["stop"] == "deadline");
            if answer.coverage == crate::domain::Coverage::None
                && !result.warnings.is_empty()
                && !expired
            {
                let note = format!(
                    "The project could not collect usable context. {}",
                    result.warnings.join(" / ")
                );
                return json!({"isError":true,"content":[{"type":"text","text":note}]});
            }
            let sources = answer
                .citations
                .iter()
                .map(|c| &c.document_id)
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            let reflections = result
                .plan
                .as_ref()
                .and_then(|plan| plan["rounds"].as_array())
                .filter(|_| matches!(effort, "high" | "xhigh"))
                .map_or(String::new(), |rounds| {
                    format!(" reflections={}", rounds.len())
                });
            let next = if effort == "high" && answer.coverage == crate::domain::Coverage::Partial {
                "effort=xhigh"
            } else {
                "-"
            };
            let mut text = format!("[dualcontext] effort={effort} coverage={} sources={sources}{reflections} elapsed={}s{size}",
                answer.coverage.label(), (start.elapsed().as_secs_f64()).round() as u64);
            if let Some(usage) = &result.usage {
                let mut input = 0u64;
                let mut output = 0u64;
                let mut embedding = 0u64;
                for entry in usage["entries"].as_array().into_iter().flatten() {
                    let amount = entry["input"].as_u64().unwrap_or(0);
                    match entry["kind"].as_str() {
                        Some("chat") => {
                            input = input.saturating_add(amount);
                            output = output.saturating_add(entry["output"].as_u64().unwrap_or(0));
                        }
                        Some("embedding") => embedding = embedding.saturating_add(amount),
                        _ => {}
                    }
                }
                let context = if answer.coverage == crate::domain::Coverage::None {
                    0
                } else {
                    usage["context"]["tokens"].as_u64().unwrap_or(0)
                };
                text.push_str(&format!(" context_tokens={context} input_tokens={input} output_tokens={output} embedding_tokens={embedding}"));
            }
            text.push_str(&format!("\nnext: {next}\n"));
            if let Some(requested) = query_size {
                let methods = result
                    .budget
                    .as_ref()
                    .and_then(|budget| budget["fits"].as_array())
                    .into_iter()
                    .flatten()
                    .filter(|fit| matches!(fit["kind"].as_str(), Some("final" | "output")))
                    .filter_map(|fit| fit["method"].as_str())
                    .collect::<Vec<_>>();
                if methods.contains(&"cut") || (methods.is_empty() && result.trimmed) {
                    text.push_str(&format!("note: trimmed to size={requested}; some paragraphs were left out, call again with a larger size if details are missing\n"));
                } else if methods.contains(&"compressed") {
                    text.push_str(&format!("note: condensed to size={requested}; wording is shortened, numbers and names were kept\n"));
                }
            }
            if answer.coverage != crate::domain::Coverage::Ok {
                for missing in &answer.missing {
                    text.push_str(&format!(
                        "missing: {}\n",
                        missing.split_whitespace().collect::<Vec<_>>().join(" ")
                    ));
                }
            }
            text.push_str("---\n");
            if answer.context.is_empty() {
                text.push_str("No original evidence was verified for this query.");
            } else {
                text.push_str(&answer.context);
            }
            json!({"content": [{"type": "text", "text": text}], "structuredContent":answer})
        }
        Err(error) => {
            let visible = match error {
                AppError::BadRequest(message)
                | AppError::NotFound(message)
                | AppError::Conflict(message) => message,
                AppError::Unavailable(_) => "service is unavailable".into(),
                AppError::Internal(_) => "internal service error".into(),
            };
            json!({"isError": true, "content": [{"type": "text", "text": visible}]})
        }
    }
}

pub async fn stdio(app: Arc<dyn Application>, project: String) -> io::Result<()> {
    validate_project(&project)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    serve(
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        app,
        project,
    )
    .await
}

async fn serve<R, W>(
    mut input: R,
    mut output: W,
    app: Arc<dyn Application>,
    project: String,
) -> io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut active: HashMap<String, (AbortHandle, String)> = HashMap::new();
    let mut requests = JoinSet::new();
    let (progress_sender, mut progress_receiver) = mpsc::channel::<(String, Id, Value)>(64);
    let mut line = Vec::new();
    loop {
        let remaining = MAX_MESSAGE + 1 - line.len() as u64;
        let mut bounded = (&mut input).take(remaining);
        tokio::select! {
            read = bounded.read_until(b'\n', &mut line) => {
                if read? == 0 && line.is_empty() { break; }
                if line.len() as u64 > MAX_MESSAGE {
                    write(&mut output, &rpc_error(Value::Null, -32700, "Message exceeds stdio limit")).await?;
                    break;
                }
                if line.iter().all(u8::is_ascii_whitespace) { line.clear(); continue; }
                let parsed = serde_json::from_slice::<Value>(&line);
                line.clear();
                let Ok(mut message) = parsed else {
                    write(&mut output, &rpc_error(Value::Null, -32700, "Parse error")).await?;
                    continue;
                };
                if message["jsonrpc"] == "2.0" && message.get("id").is_none() && message["method"] == "notifications/cancelled" {
                    if let Some(key) = id_key(&message["params"]["requestId"]) {
                        if let Some((request, invocation)) = active.remove(&key) {
                            if let Err(error) = app.cancel_invocation(&project, &invocation).await {
                                eprintln!("cancel stdio invocation: {error}");
                            }
                            request.abort();
                        }
                    } else {
                        dispatch(&*app, &project, message).await;
                    }
                    continue;
                }
                let key = message.get("id").and_then(id_key);
                if message["method"] == "tools/call" {
                    if let Some(key) = key {
                        if active.contains_key(&key) || requests.len() >= MAX_PENDING {
                            write(&mut output, &rpc_error(message["id"].clone(), -32600, "Request already active or queue full")).await?;
                            continue;
                        }
                        let (app, project, task_key) = (app.clone(), project.clone(), key.clone());
                        let token = message.pointer("/params/_meta/progressToken").filter(|value| id_key(value).is_some()).cloned();
                        let invocation = if let Some(raw) = message.pointer("/params/_meta/dualcontextInvocation") {
                            let Some(value) = raw.as_str().and_then(|value| invocation_key(value).ok()) else {
                                write(&mut output, &rpc_error(message["id"].clone(), -32602, "Invalid invocation key")).await?;
                                continue;
                            };
                            value
                        } else {
                            let value = uuid::Uuid::now_v7().to_string();
                            if message["params"].is_object() {
                                if !message["params"]["_meta"].is_object() {
                                    message["params"]["_meta"] = json!({});
                                }
                                message["params"]["_meta"]["dualcontextInvocation"] = json!(value);
                            }
                            value
                        };
                        let progress_sender = progress_sender.clone();
                        let handle = requests.spawn(async move {
                            let progress = token.map(|token| {
                                let sequence = AtomicU64::new(0);
                                let key = task_key.clone();
                                let task = tokio::task::id();
                                Arc::new(move |message: &str| {
                                    let progress = sequence.fetch_add(1,Ordering::Relaxed) + 1;
                                    let notification = json!({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":token,"progress":progress,"message":message}});
                                    let _ = progress_sender.try_send((key.clone(),task,notification));
                                }) as Progress
                            });
                            let response = dispatch_progress(&*app, &project, message, progress).await;
                            (task_key,response)
                        });
                        active.insert(key, (handle, invocation));
                        continue;
                    }
                }
                if let Some(response) = dispatch(&*app, &project, message).await {
                    write(&mut output, &response).await?;
                }
            }
            Some((key, task, notification)) = progress_receiver.recv() => {
                if active.get(&key).is_some_and(|(handle,_)| handle.id() == task) {
                    write(&mut output, &notification).await?;
                }
            }
            completed = requests.join_next_with_id(), if !requests.is_empty() => {
                match completed {
                    Some(Ok((task_id, (key, response)))) => {
                        if active.get(&key).is_some_and(|(handle,_)| handle.id() == task_id) {
                            while let Ok((key, task, notification)) = progress_receiver.try_recv() {
                                if active.get(&key).is_some_and(|(handle,_)| handle.id() == task) {
                                    write(&mut output, &notification).await?;
                                }
                            }
                            active.remove(&key);
                            if let Some(response) = response {
                                write(&mut output, &response).await?;
                            }
                        }
                    }
                    Some(Err(error)) => {
                        active.retain(|_, (handle,_)| handle.id() != error.id());
                    }
                    None => {}
                }
            }
        }
    }
    requests.shutdown().await;
    Ok(())
}

async fn write(output: &mut (impl AsyncWrite + Unpin), value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    output.write_all(&bytes).await?;
    output.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Answer, Coverage, Document};
    use async_trait::async_trait;
    use tokio::sync::Notify;

    #[derive(Default)]
    struct App {
        started: Notify,
        dropped: Notify,
    }

    struct Pending<'a>(&'a Notify);
    impl Drop for Pending<'_> {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    #[async_trait]
    impl Application for App {
        async fn put(&self, _project: &str, _document: Document) -> Result<(), AppError> {
            Ok(())
        }

        async fn augment(&self, project: &str, query: Query) -> Result<Answer, AppError> {
            if query.query == "wait" {
                let _guard = Pending(&self.dropped);
                self.started.notify_one();
                std::future::pending::<()>().await;
            }
            Ok(Answer {
                context: format!("{project}-{}", query.query),
                coverage: Coverage::Ok,
                citations: Vec::new(),
                missing: Vec::new(),
            })
        }

        async fn context_with_progress(
            &self,
            project: &str,
            request: RunRequest,
            progress: Option<Progress>,
        ) -> Result<crate::domain::workspace::RunResult, AppError> {
            if let Some(progress) = progress {
                progress("Routing");
                progress("Writing");
            }
            self.context(project, request).await
        }
    }

    #[tokio::test]
    async fn tool_arguments_and_legacy_text_envelope_are_preserved() {
        let app = App::default();
        let reply = dispatch(&app, "docs", json!({"jsonrpc":"2.0","id":0,"method":"tools/call",
            "params":{"name": TOOL, "arguments":{"query":"upload", "effort":"high", "size":"small"}}}))
            .await.unwrap();
        assert_eq!(reply["id"], 0);
        let content = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(content.starts_with("[dualcontext] effort=high coverage=ok"));
        assert!(content.ends_with("\n---\ndocs-upload"));
    }

    #[tokio::test]
    async fn stdio_sends_monotonic_progress_before_reply_only_for_instrumented_calls() {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            let (client,server) = tokio::io::duplex(8192);
            let (client_in,mut client_out) = tokio::io::split(client);
            let (server_in,server_out) = tokio::io::split(server);
            let task = tokio::spawn(serve(BufReader::new(server_in),server_out,Arc::new(App::default()),"docs".into()));
            let mut lines = BufReader::new(client_in).lines();
            write(&mut client_out, &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":TOOL,"arguments":{"query":"test"},"_meta":{"progressToken":"a"}}})).await.unwrap();
            for sequence in [1,2] {
                let event: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                assert_eq!(event["method"],"notifications/progress");
                assert_eq!(event["params"]["progressToken"],"a");
                assert_eq!(event["params"]["progress"],sequence);
            }
            let result: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(result["id"],1);
            write(&mut client_out, &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":TOOL,"arguments":{"query":"quiet"}}})).await.unwrap();
            let result: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(result["id"],2);
            drop(client_out);
            task.abort();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn stdio_cancelled_id_zero_drops_work_and_can_be_reused() {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            let (client, server) = tokio::io::duplex(8192);
            let (client_in, mut client_out) = tokio::io::split(client);
            let (server_in, server_out) = tokio::io::split(server);
            let (service, mut client_in) =
                (Arc::new(App::default()), BufReader::new(client_in).lines());
            let task = tokio::spawn(serve(
                BufReader::new(server_in),
                server_out,
                service.clone(),
                "docs".into(),
            ));
            let call = |query| {
                json!({"jsonrpc":"2.0","id":0,"method":"tools/call","params":
                {"name":TOOL,"arguments":{"query":query}}})
            };
            write(&mut client_out, &call("wait")).await.unwrap();
            service.started.notified().await;
            write(
                &mut client_out,
                &json!({"jsonrpc":"2.0","method":"notifications/cancelled",
                "params":{"requestId":0}}),
            )
            .await
            .unwrap();
            service.dropped.notified().await;
            write(&mut client_out, &call("ready")).await.unwrap();
            let reply: Value =
                serde_json::from_str(&client_in.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(reply["id"], 0);
            assert!(reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .ends_with("docs-ready"));
            client_out.shutdown().await.unwrap();
            task.await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }
}
