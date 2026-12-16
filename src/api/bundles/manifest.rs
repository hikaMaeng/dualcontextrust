use crate::domain::{
    graph::workspace_plan, project_graph::PublishedGraph, workspace::Config, AppError, Document,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    documents: Vec<Document>,
    #[serde(default)]
    researchers: Vec<Researcher>,
    #[serde(default)]
    procedures: Vec<Procedure>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Researcher {
    id: i32,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    procedure_ids: Vec<i32>,
    default_procedure_id: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Procedure {
    id: i32,
    name: String,
    #[serde(default)]
    applies_when: Vec<String>,
    steps: Vec<String>,
    #[serde(default)]
    impacts: Vec<String>,
    #[serde(default)]
    output_format: String,
}

pub(super) struct Prepared {
    pub documents: Vec<Document>,
    pub config: Value,
    pub graph: Option<PublishedGraph>,
    pub changes: Vec<String>,
}

pub(super) fn digest(value: &Value) -> String {
    format!("{:x}", Sha256::digest(value.to_string().as_bytes()))
}

fn invalid(reason: &str) -> AppError {
    AppError::BadRequest(reason.into())
}

fn label(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 256
}

fn lines(items: &[String]) -> bool {
    items.len() <= 64
        && items
            .iter()
            .all(|s| !s.trim().is_empty() && s.len() <= 2048)
}

fn approved_graph(project: &str, procedures: bool) -> Result<PublishedGraph, AppError> {
    let definition = serde_json::from_value(json!({
        "request":{"entry":"reference","maxSteps":1,"nodes":{"reference":{
            "body":{"implementation":"context-path.v1","name":"사내 참고 자료",
                "mode":"classic","decompose":false,"procedure":procedures,
                "writer":if procedures {"active"} else {"citations"}},
            "onPass":{"kind":"resume"},"onFail":{"kind":"reject"}
        }}}
    }))
    .map_err(|_| AppError::Internal("Invalid integration graph template".into()))?;
    PublishedGraph::compile(definition, workspace_plan(project))
}

/// The only source kind a bundle can install is the project's own document store.
pub(super) fn prepare(project: &str, raw: &Value, mut config: Value) -> Result<Prepared, AppError> {
    if raw.to_string().contains("\\u0000") {
        return Err(invalid("NUL is not supported in a document bundle"));
    }
    let inputs = raw["documents"]
        .as_array()
        .ok_or_else(|| invalid("Expected documents"))?;
    let mut bundle: Bundle = serde_json::from_value(raw.clone())
        .map_err(|_| invalid("Invalid document bundle or unsupported field"))?;
    if bundle.documents.is_empty() || bundle.documents.len() > 500 {
        return Err(invalid("Expected 1–500 documents"));
    }
    let mut ids = BTreeSet::new();
    let mut changes = Vec::new();
    for (doc, input) in bundle.documents.iter().zip(inputs) {
        doc.validate()?;
        if !ids.insert(&doc.id)
            || input.as_object().is_none_or(|row| {
                row.keys()
                    .any(|k| !matches!(k.as_str(), "id" | "title" | "revision" | "origin" | "text"))
            })
        {
            return Err(invalid(
                "Duplicate document ID or unsupported document field",
            ));
        }
        changes.push(format!("문서 추가 · {} ({})", doc.id, doc.revision));
    }
    let current: Config = serde_json::from_value(config.clone())
        .map_err(|_| AppError::Conflict("Invalid candidate configuration".into()))?;
    if !current.researchers.is_empty() || !current.procedures.is_empty() {
        return Err(AppError::Conflict(
            "Expected an empty candidate project".into(),
        ));
    }
    // With no researchers, DualContext's native document route runs without a model.
    if bundle.researchers.is_empty() && bundle.procedures.is_empty() {
        changes.push("검색 방식 · 문서 직접 검색".into());
        return Ok(Prepared {
            documents: bundle.documents,
            config,
            graph: None,
            changes,
        });
    }
    if current.ai.chat.model.trim().is_empty() || current.ai.chat.base_url.trim().is_empty() {
        return Err(AppError::Conflict(
            "Configure the verification model before adding researchers".into(),
        ));
    }
    if bundle.researchers.len() > 64 || bundle.procedures.len() > 128 {
        return Err(invalid("Too many researchers or procedures"));
    }
    let mut procedures = Vec::new();
    for p in &bundle.procedures {
        if !label(&p.name)
            || !lines(&p.applies_when)
            || p.steps.is_empty()
            || !lines(&p.steps)
            || !lines(&p.impacts)
            || p.output_format.len() > 2048
        {
            return Err(invalid("Invalid procedure fields"));
        }
        changes.push(format!("프로시저 추가 · {}", p.name));
        procedures.push(json!({"id":p.id,"name":p.name,"enabled":true,
            "appliesWhen":p.applies_when,"steps":p.steps,"impacts":p.impacts,
            "outputFormat":p.output_format}));
    }
    if bundle.researchers.is_empty() {
        bundle.researchers.push(Researcher {
            id: 1,
            name: "사내 문서".into(),
            keywords: vec![],
            description: String::new(),
            default_procedure_id: None,
            procedure_ids: bundle.procedures.iter().map(|p| p.id).collect(),
        });
    }
    let mut researchers = Vec::new();
    let mut linked = BTreeSet::new();
    for r in &bundle.researchers {
        if !label(&r.name)
            || !lines(&r.keywords)
            || r.description.len() > 2048
            || r.procedure_ids.len() != r.procedure_ids.iter().collect::<BTreeSet<_>>().len()
        {
            return Err(invalid("Invalid researcher fields"));
        }
        linked.extend(r.procedure_ids.iter().copied());
        changes.push(format!("조사원 추가 · {}", r.name));
        researchers.push(json!({"id":r.id,"name":r.name,"description":r.description,
            "keywords":r.keywords,"enabled":true,"type":"documents","config":{},
            "groupId":1,"procedureIds":r.procedure_ids,"defaultProcedureId":r.default_procedure_id}));
    }
    if bundle.procedures.iter().any(|p| !linked.contains(&p.id)) {
        return Err(invalid("Unlinked procedure"));
    }
    config["procedures"] = json!(procedures);
    config["researchers"] = json!(researchers);
    let proposed: Config =
        serde_json::from_value(config.clone()).map_err(|_| invalid("Invalid settings"))?;
    proposed.validate()?;
    let graph = approved_graph(project, !bundle.procedures.is_empty())?;
    changes.push("검색 방식 · 조사원과 원문 인용 검증".into());
    Ok(Prepared {
        documents: bundle.documents,
        config,
        graph: Some(graph),
        changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Value {
        json!({"documents":[{"id":"guide-1","title":"품질", "revision":"v1",
            "origin":"urn:plant:quality","text":"전체 불량 수를 전체 생산량으로 나눈다."}]})
    }

    fn settings() -> Value {
        json!({
            "ai":{"chat":{"model":"local","baseUrl":"https://intranet.example/v1"}},
            "routers":[{"id":1,"name":"기본","stage":{"steps":[{"type":"keyword","topK":2}]}}],
            "groups":[{"id":1,"name":"기본","routerId":1}],
            "writers":[{"id":1,"name":"기본","engine":"template","mode":"batch","prompt":"","active":true}]
        })
    }

    #[test]
    fn documents_use_native_lookup_and_leave_model_configuration_alone() {
        let prepared = prepare("test", &source(), json!({})).unwrap();
        assert_eq!(prepared.documents.len(), 1);
        assert_eq!(
            prepared.documents[0].origin.as_deref(),
            Some("urn:plant:quality")
        );
        assert!(prepared.graph.is_none());
        assert_eq!(prepared.config, json!({}));
    }

    #[test]
    fn procedures_install_a_documents_only_researcher_and_project_bound_graph() {
        let mut raw = source();
        raw["procedures"] = json!([{"id":2,"name":"불량률","steps":["분모를 확인한다."]}]);
        assert!(prepare("test", &raw, json!({})).is_err());
        let prepared = prepare("test", &raw, settings()).unwrap();
        let researcher = &prepared.config["researchers"][0];
        assert_eq!(researcher["type"], "documents");
        assert_eq!(researcher["procedureIds"], json!([2]));
        assert_eq!(prepared.config["ai"], settings()["ai"]);
        assert_eq!(prepared.config["writers"], settings()["writers"]);
        let graph = prepared.graph.unwrap();
        graph.verify("test").unwrap();
        assert!(graph.verify("other").is_err());
    }

    #[test]
    fn untrusted_payload_cannot_change_model_or_register_external_researchers() {
        for extra in [
            json!({"ai":{}}),
            json!({"graph":{}}),
            json!({"researchers":[{"id":1,"name":"web","type":"duckduckgo"}]}),
            json!({"researchers":[{"id":1,"name":"db","config":{"datasetId":3}}]}),
            json!({"researchers":[{"id":1,"name":"broken","procedureIds":[3]}]}),
            json!({"procedures":[{"id":2,"name":"broken","steps":[]}]}),
        ] {
            let mut raw = source();
            raw.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(prepare("test", &raw, settings()).is_err(), "{extra}");
        }
    }

    #[test]
    fn reject_empty_duplicate_or_existing_sources() {
        let doc = source()["documents"][0].clone();
        for raw in [
            json!({"documents":[]}),
            json!({"documents":[doc,doc]}),
            json!({"documents":[{"id":"empty","revision":"1","title":"title","text":" "}]}),
            json!({"documents":[{"id":"extra","revision":"1","title":"t","text":"a","url":"url"}]}),
        ] {
            assert!(prepare("test", &raw, settings()).is_err());
        }
        let mut existing = settings();
        existing["procedures"] = json!([{"id":1,"name":"old","enabled":false}]);
        assert!(matches!(
            prepare("test", &source(), existing),
            Err(AppError::Conflict(_))
        ));
    }
}
