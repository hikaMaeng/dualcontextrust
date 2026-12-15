use super::*;
use axum::{routing::post, Json, Router as HttpRouter};
use std::sync::Mutex;

struct Fixture {
    cfg: Config,
    calls: Mutex<Vec<(i32, String)>>,
}

#[async_trait]
impl Store for Fixture {
    async fn settings(&self, _: &str) -> Result<Settings, AppError> {
        Ok(Settings {
            revision: 1,
            config: self.cfg.clone(),
        })
    }

    async fn keys(&self, _: &str, _: &Ai) -> Result<(String, String), AppError> {
        Ok((String::new(), String::new()))
    }

    async fn collect(
        &self,
        _: &str,
        researcher: &Researcher,
        query: &str,
        _: &Models,
    ) -> Result<Vec<Material>, AppError> {
        self.calls
            .lock()
            .unwrap()
            .push((researcher.id, query.to_owned()));
        Ok(vec![Material {
            title: "Operations handbook".into(),
            text: "The active release allows uploads up to 64 MiB.".into(),
            origin: Some("handbook".into()),
            score: None,
            citation: None,
        }])
    }
}

fn fixture() -> Fixture {
    let cfg: Config = serde_json::from_value(json!({
        "researchers":[
            {"id":1,"name":"Release handbook","type":"documents","enabled":true,"keywords":["upload"],"groupId":1,"procedureIds":[1,2],"defaultProcedureId":2},
            {"id":2,"name":"Other service","type":"documents","enabled":true,"keywords":["upload"],"groupId":1,
                "router":{"steps":[{"type":"keyword","topK":1}]}},
            {"id":3,"name":"Disabled","type":"documents","enabled":false,"keywords":["upload"],"groupId":1}
        ],
        "procedures":[
            {"id":1,"name":"Check format","enabled":true,"appliesWhen":["media type"]},
            {"id":2,"name":"Check active release","enabled":true,"steps":["Verify active release","Read limit"]}
        ],
        "groups":[{"id":1,"name":"Operations","routerId":1}],
        "routers":[{"id":1,"name":"Operations keywords","stage":{"steps":[{"type":"keyword","topK":2}]}}],
        "writers":[{"id":1,"name":"Reference writer","engine":"template","mode":"batch","prompt":"","active":true}]
    })).unwrap();
    Fixture {
        cfg,
        calls: Mutex::new(vec![]),
    }
}

#[tokio::test]
async fn cited_writer_requires_explicit_request_or_graph_opt_in() {
    let mut job = Job {
        request: RunRequest::api(Query {
            query: "find".into(),
            effort: Effort::Light,
            size: None,
        }),
        settings: fixture().settings("test").await.unwrap(),
        path: None,
        original_query: None,
    };
    job.request.source = RunSource::Mcp;
    assert_eq!(job.selected_writer(), None);
    for (mode, decompose, expected) in [
        (Mode::Classic, None, false),
        (Mode::Reevaluate, Some(false), false),
        (Mode::Reevaluate, None, true),
        (Mode::Classic, Some(true), true),
    ] {
        job.request.mode = Some(mode);
        job.path = Some(
            serde_json::from_value(json!({
                "name":"choice", "writer":"request", "decompose":decompose
            }))
            .unwrap(),
        );
        assert_eq!(job.decompose(), expected);
    }
    job.path = None;
    job.request.writer_id = Some(2);
    assert_eq!(job.selected_writer(), Some(2));
    for (policy, expected) in [
        ("citations", None),
        ("request", Some(2)),
        ("active", Some(1)),
    ] {
        job.path = Some(serde_json::from_value(json!({"name":"variant","writer":policy})).unwrap());
        assert_eq!(job.selected_writer(), expected);
    }
}

#[tokio::test]
async fn verified_paths_keep_existing_decomposition_and_separate_evaluation() {
    let mut job = Job {
        request: RunRequest::api(Query {
            query: "limit".into(),
            effort: Effort::High,
            size: None,
        }),
        settings: fixture().settings("test").await.unwrap(),
        path: Some(
            serde_json::from_value(json!({
                "name":"verified","writer":"verified","refined":true,
                "writerPrompt":"{{query}} {{pairs}}","procedure":false
            }))
            .unwrap(),
        ),
        original_query: None,
    };
    let original = serde_json::to_value(&job.settings.config.writers).unwrap();
    assert_eq!(job.selected_writer(), None);
    assert_eq!(job.verified_prompt(), Some("{{query}} {{pairs}}"));
    assert_eq!(job.procedure_policy(), Some(false));
    for (mode, expected) in [
        (Mode::Classic, false),
        (Mode::Reevaluate, false),
        (Mode::Decompose, true),
    ] {
        job.request.mode = Some(mode);
        assert_eq!(job.decompose(), expected);
    }
    job.request.mode = Some(Mode::Reevaluate);
    job.path.as_mut().unwrap().decompose = Some(true);
    assert!(job.decompose());
    assert_eq!(
        original,
        serde_json::to_value(&job.settings.config.writers).unwrap()
    );
}

async fn execute(store: &Fixture, effort: Effort) -> RunResult {
    let request = RunRequest {
        query: Query {
            query: "Find the current upload limit".into(),
            effort,
            size: None,
        },
        writer_id: None,
        mode: None,
        plan_override: None,
        source: RunSource::Mcp,
    };
    let job = Job {
        request,
        settings: store.settings("test").await.unwrap(),
        path: None,
        original_query: None,
    };
    let routed = route(store, "test", "", job).await.unwrap();
    let researched = research(store, "test", "", routed).await.unwrap();
    finish(store, "test", researched).await.unwrap()
}

#[tokio::test]
async fn classic_context_uses_router_procedure_and_writer_configuration() {
    let store = fixture();
    let result = execute(&store, Effort::Light).await;
    assert_eq!(
        result
            .pairs
            .iter()
            .map(|p| p.researcher_id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        result.pairs[0].procedure.as_deref(),
        Some("Check active release")
    );
    assert_eq!(result.writer.name, "Reference writer");
    assert_eq!(result.writer.calls, 1);
    assert!(result.answer.context.contains("Verify active release"));
    assert!(result.answer.context.contains("64 MiB"));
    assert!(result
        .routing
        .iter()
        .any(|trace| trace["kind"] == "individual"));
    assert!(result.answers.is_none());
}

#[tokio::test]
async fn high_effort_researches_dependencies_and_reinforces_missing_context() {
    let fake = HttpRouter::new().route("/chat/completions", post(|Json(body): Json<Value>| async move {
        let prompt = body["messages"][1]["content"].as_str().unwrap();
        let text = if prompt.starts_with("Find up to") {
            r#"{"items":[{"name":"Upload limits","description":"Find the active upload limit."}]}"#
        } else if prompt.starts_with("Name up to") && prompt.contains("Item: Upload limits") {
            r#"{"needs":[{"name":"Release status","description":"Find the release with the upload limit."}]}"#
        } else if prompt.starts_with("Name up to") {
            r#"{"needs":[]}"#
        } else if prompt.starts_with("Evaluate") && !prompt.contains("# Upload exceptions") {
            r#"{"score":60,"reason":"Potential exceptions missing","missing":[{"name":"Upload exceptions","description":"Check upload exceptions in the release."}]}"#
        } else if prompt.starts_with("Evaluate") {
            r#"{"score":95,"reason":"All required material was gathered","missing":[]}"#
        } else {
            "The upload limit is 64 MiB."
        };
        Json(json!({"choices":[{"message":{"content":text}}]}))
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let mut store = fixture();
    store.cfg.plan.dedupe = Dedupe::Name;
    store.cfg.plan.gap_check = GapCheck::Off;
    store.cfg.plan.prompts.analyze = "Find up to {{max}}: {{query}}".into();
    store.cfg.plan.prompts.prerequisites = "Name up to {{max}}.\nItem: {{item}}".into();
    store.cfg.plan.prompts.evaluate = "Evaluate {{query}}.\n{{context}}\n{{answer}}".into();
    store.cfg.ai.chat = Endpoint {
        base_url: base,
        model: "test".into(),
        ..Endpoint::default()
    };
    let result = execute(&store, Effort::High).await;
    server.abort();
    assert_eq!(result.answer.coverage, Coverage::Ok);
    let plan = result.plan.unwrap();
    assert_eq!(plan["stop"], "passed");
    assert_eq!(plan["rounds"].as_array().unwrap().len(), 2);
    assert_eq!(plan["waves"][0][0], "i2");
    assert_eq!(plan["items"][0]["needs"][0], "i2");
    assert!(result.answer.context.contains("# Upload exceptions"));
    assert!(result.answers.is_none());
}

#[tokio::test]
async fn chat_stream_keeps_text_and_ignores_reasoning_across_byte_boundaries() {
    let fake = HttpRouter::new().route("/chat/completions", post(|Json(request): Json<Value>| async move {
        assert_eq!(request["stream"], true);
        assert_eq!(request["stream_options"]["include_usage"],true);
        let events = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"private reasoning\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"포괄승계\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":8,\"completion_tokens_details\":{\"reasoning_tokens\":4}}}\n\ndata: [DONE]\n\n";
        let split = events.find("포").unwrap() + 1;
        let pieces = [events.as_bytes()[..split].to_vec(), events.as_bytes()[split..].to_vec()];
        let body = axum::body::Body::from_stream(futures_util::stream::iter(pieces.into_iter().map(Ok::<_,std::convert::Infallible>)));
        ([(axum::http::header::CONTENT_TYPE,"text/event-stream")],body)
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = Endpoint {
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        model: "fixture".into(),
        ..Endpoint::default()
    };
    let server = tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let models = Models::new(
        Ai {
            chat: endpoint,
            ..Ai::default()
        },
        String::new(),
        String::new(),
    )
    .unwrap()
    .tracked()
    .at_node("answer:after")
    .stage("answer");
    assert_eq!(models.chat("question", 256).await.unwrap(), "포괄승계");
    let calls = models.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["node"], "answer:after");
    assert_eq!(calls[0]["tokens"]["input"], 10);
    assert_eq!(calls[0]["tokens"]["output"], 8);
    assert_eq!(calls[0]["tokens"]["reasoning"], 4);
    assert_eq!(calls[0]["tokens"]["source"], "server");
    server.abort();
}

#[tokio::test]
async fn per_pair_writer_sends_the_source_to_each_model_call() {
    let fake = HttpRouter::new().route(
        "/chat/completions",
        post(|Json(request): Json<Value>| async move {
            let prompt = request["messages"][1]["content"].as_str().unwrap();
            let text = if prompt.contains("[S1] Handbook\nThe active quota is 64 MiB.") {
                "The active quota is 64 MiB. [S1]"
            } else {
                "Missing source in the writer input"
            };
            Json(json!({"choices":[{"message":{"content":text}}]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = fixture().cfg;
    config.ai.chat = Endpoint {
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        model: "fixture".into(),
        ..Endpoint::default()
    };
    config.writers[0].engine = WriterEngine::Llm;
    config.writers[0].mode = WriterMode::PerPair;
    config.writers[0].prompt = "{{pair}}".into();
    let server = tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let models = Models::new(config.ai.clone(), String::new(), String::new()).unwrap();
    let pair = |procedure_id| Pair {
        researcher_id: 1,
        researcher: "Release handbook".into(),
        kind: ResearcherKind::Documents,
        procedure: None,
        procedure_id: Some(procedure_id),
        error: None,
        item: None,
        materials: vec![Material {
            title: "Handbook".into(),
            text: "The active quota is 64 MiB.".into(),
            origin: None,
            score: None,
            citation: None,
        }],
    };
    let (context, trace) = writer::write(
        &config,
        &models,
        None,
        "quota",
        &[pair(1), pair(2)],
        &[],
        &mut writer::Labels::default(),
        None,
    )
    .await;
    assert_eq!(trace.calls, 2);
    assert_eq!(
        context.matches("The active quota is 64 MiB. [S1]").count(),
        2
    );
    server.abort();
}
