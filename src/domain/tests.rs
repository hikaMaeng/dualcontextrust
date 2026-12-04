use super::*;
use ruvent_graph::{Preparation, Run};
use std::{collections::BTreeMap, sync::Mutex};

struct InlineRunner(ContextExecutor);

#[async_trait]
impl GraphRunner for InlineRunner {
    async fn run(&self, plan: Plan, entry: &str, message: Message) -> Result<Value, AppError> {
        let mut run = Run::new(plan, "test".into()).unwrap();
        run.register_input(entry, message).unwrap();
        for _ in 0..64 {
            if let Some(result) = run.result() {
                return Ok(result.clone());
            }
            let event = run.ready().pop().expect("graph still has a continuation");
            let Preparation::Work(work) = run.prepare(&event).unwrap() else {
                panic!("already processed work")
            };
            let result = work.evaluate(&self.0).await.unwrap();
            run.commit(result).unwrap();
        }
        Err(AppError::Internal(
            "test did not reach a terminal event".into(),
        ))
    }
}

#[derive(Default)]
struct Corpus {
    projects: Mutex<BTreeMap<(String, String), Document>>,
}

#[async_trait]
impl Sources for Corpus {
    async fn put(&self, project: &str, document: Document) -> Result<(), AppError> {
        self.projects
            .lock()
            .unwrap()
            .insert((project.into(), document.id.clone()), document);
        Ok(())
    }

    async fn snapshot(&self, project: &str) -> Result<Vec<Document>, AppError> {
        Ok(self
            .projects
            .lock()
            .unwrap()
            .iter()
            .filter(|((slug, _), _)| slug == project)
            .map(|(_, document)| document.clone())
            .collect())
    }
}

fn document(id: &str, text: &str) -> Document {
    Document {
        id: id.into(),
        revision: "r1".into(),
        title: "System manual".into(),
        text: text.into(),
        origin: None,
    }
}

async fn insert(service: &Service, project: &str, documents: &[Document]) {
    for doc in documents {
        service.put(project, doc.clone()).await.unwrap();
    }
}

fn query(text: &str) -> Query {
    Query {
        query: text.into(),
        effort: Effort::Light,
        size: Some(Size::Small),
    }
}

#[tokio::test]
async fn deployment_evidence_joins_the_exact_release_row_in_its_own_project() {
    let corpus = Arc::new(Corpus::default());
    let service = Service::new(
        corpus.clone(),
        Arc::new(InlineRunner(ContextExecutor::new(corpus))),
    );
    let documents = [
        document(
            "release",
            "안내. 현재 운영 버전은 v3입니다. 출시 이력은 별도입니다.",
        ),
        document(
            "limits",
            "| Version | Upload capacity |\r\n| --- | --- |\r\n| v2 | 32 MiB |\r\n| v3 | 64 MiB |",
        ),
    ];
    insert(&service, "docs", &documents).await;
    insert(
        &service,
        "other",
        &[document("release", "Current deployed release is v2.")],
    )
    .await;
    let answer = service
        .augment("docs", query("현재 운영판의 파일 업로드 한도는?"))
        .await
        .unwrap();
    assert_eq!(answer.coverage, Coverage::Ok);
    assert!(answer.context.contains("64 MiB") && answer.context.contains("Upload capacity"));
    assert!(!answer.context.contains("32 MiB"));
    assert!(answer.context.contains("현재 운영 버전은 v3입니다."));
    assert_eq!(answer.citations.len(), 3);
    for citation in &answer.citations {
        let original = documents
            .iter()
            .find(|doc| doc.id == citation.document_id)
            .unwrap();
        assert_eq!(
            &original.text[citation.start_byte..citation.end_byte],
            citation.text
        );
    }
    let other = service
        .augment(
            "other",
            query("What is the current production upload capacity?"),
        )
        .await
        .unwrap();
    assert_eq!(other.coverage, Coverage::Partial);
    assert!(!other.context.contains("64 MiB"));
}

#[tokio::test]
async fn conflicting_deployment_holds_back_both_limit_values() {
    let corpus = Arc::new(Corpus::default());
    let service = Service::new(
        corpus.clone(),
        Arc::new(InlineRunner(ContextExecutor::new(corpus))),
    );
    insert(
        &service,
        "docs",
        &[
            document("first", "The active release is v3."),
            document("second", "Current production version: v2."),
            document(
                "rules",
                "| Version | Upload capacity |\n| --- | --- |\n| v2 | 32 MiB |\n| v3 | 64 MiB |",
            ),
        ],
    )
    .await;
    let answer = service
        .augment("docs", query("What is the current upload capacity?"))
        .await
        .unwrap();
    assert_eq!(answer.coverage, Coverage::Partial);
    assert!(answer
        .missing
        .iter()
        .any(|message| message.contains("disagree")));
    assert!(!answer.context.contains("MiB"));
    assert_eq!(answer.citations.len(), 2);
}

#[tokio::test]
async fn a_versioned_limit_does_not_by_itself_prove_active_deployment() {
    let corpus = Arc::new(Corpus::default());
    let service = Service::new(
        corpus.clone(),
        Arc::new(InlineRunner(ContextExecutor::new(corpus))),
    );
    insert(
        &service,
        "docs",
        &[document(
            "rules",
            "The production file upload limit is 64 MiB in v3.",
        )],
    )
    .await;
    let answer = service
        .augment("docs", query("What is the current upload capacity?"))
        .await
        .unwrap();
    assert_eq!(answer.coverage, Coverage::None);
    assert!(answer.citations.is_empty());
    assert!(answer.missing[0].contains("deployment version"));
}

#[tokio::test]
async fn configured_model_can_only_rank_original_evidence() {
    use axum::{extract::State, routing::post, Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let requests = Arc::new(AtomicUsize::new(0));
    let upstream = Router::new()
        .route(
            "/v1/chat/completions",
            post(
                async |State(counter): State<Arc<AtomicUsize>>, Json(body): Json<Value>| {
                    let request = counter.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(body["model"], "small-instruct");
                    let input: Value =
                        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap())
                            .unwrap();
                    assert!(input["candidates"].as_array().unwrap().len() >= 2);
                    let preferred = if request == 0 {
                        r#"{"preferred":[1]}"#
                    } else {
                        r#"{"preferred":[99]}"#
                    };
                    Json(json!({"choices":[{"message":{"content":preferred}}]}))
                },
            ),
        )
        .with_state(requests.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let judge = Arc::new(
        WeakJudge::new(&format!("http://{addr}/v1"), "small-instruct".into(), None).unwrap(),
    );
    let corpus = Arc::new(Corpus::default());
    let runner = Arc::new(InlineRunner(ContextExecutor::with_judge(
        corpus.clone(),
        judge.clone(),
    )));
    let service = Service::with_judge(corpus.clone(), runner.clone(), &judge);
    insert(
        &service,
        "docs",
        &[
            document("a", "Upload capacity is limited at ingress."),
            document("b", "Upload capacity includes file size."),
        ],
    )
    .await;
    let ranked = service
        .augment("docs", query("upload capacity"))
        .await
        .unwrap();
    assert_eq!(ranked.citations[0].document_id, "b");
    let fallback = service
        .augment("docs", query("upload capacity"))
        .await
        .unwrap();
    assert_eq!(fallback.citations[0].document_id, "a");
    let pinned_without_model = Service::new(corpus, runner)
        .augment("docs", query("upload capacity"))
        .await
        .unwrap();
    assert_eq!(pinned_without_model, fallback);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    server.abort();
}
