use super::records::array;
use crate::domain::workspace::telemetry;
use ruvent_graph::Run;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn legacy(data: Value, nodes: Vec<String>) -> Value {
    json!({
        "id":data["id"],"createdAt":data["created_at"],"query":data["query"],
        "source":data["source"].as_str().unwrap_or("test"),"effort":data["effort"],
        "status":data["status"],"stage":data["stage"],"error":data["error"],
        "durationMs":data["duration_ms"],"researcherRouting":data["researcher_routing"],
        "routing":data["routing"],"settings":data["settings"],"pairs":array(&data["pairs"]),
        "context":data["context"],"answers":data["answers"],"plan":data["plan"],
        "planProgress":data["plan_progress"],"usage":data["usage"],"budget":data["budget"],"nodes":nodes,
        "writer":data["settings"]["writer"]
    })
}

fn events(snapshot: &Value) -> impl Iterator<Item = &Value> {
    snapshot["events"]
        .as_object()
        .into_iter()
        .flat_map(|events| events.values())
}

pub(super) fn native(
    id: i64,
    request: Value,
    snapshot: Value,
    failure: Option<String>,
    created_at: Value,
    duration: i64,
    activity: Value,
) -> Value {
    let result = &snapshot["termination"]["result"];
    // The request graph may replace the execution mode or prompts before planning.
    let effective = Run::snapshot_body_result(&snapshot, "cite-plan")
        .and_then(|body| body.pointer("/plan/job"))
        .or_else(|| Run::snapshot_body_result(&snapshot, "route"));
    let job = effective.and_then(|job| job.pointer("/settings/config"))
        .or_else(|| events(&snapshot).find_map(|entry| {
            entry
                .pointer("/data/Input/incoming/value/settings/config")
                .or_else(|| entry.pointer("/data/Body/inputs/0/value/settings/config"))
        }))
        .unwrap_or(&Value::Null);
    let mut plan_config = job["plan"].clone();
    if !plan_config.is_object() {
        plan_config = json!({});
    }
    let source = if request["source"] == "mcp" {
        "mcp"
    } else {
        "test"
    };
    let mode = if let Some(mode) = result.pointer("/plan/path/mode").and_then(Value::as_str)
        .or_else(|| effective.and_then(|job| job.pointer("/request/mode")).and_then(Value::as_str)) {
        mode
    } else if source == "mcp" {
        match request["effort"].as_str() {
            Some("middle") => "decompose",
            Some("high" | "xhigh") => "reevaluate",
            _ => "classic",
        }
    } else {
        request["mode"]
            .as_str()
            .or_else(|| plan_config["mode"].as_str())
            .unwrap_or("classic")
    }
    .to_owned();
    plan_config["mode"] = json!(mode);
    if source == "mcp" && mode == "reevaluate" && plan_config["reevaluate"].is_object() {
        plan_config["reevaluate"]["maxRounds"] =
            json!(if request["effort"] == "xhigh" { 3 } else { 1 });
    }
    let error = failure
        .as_deref()
        .or_else(|| result["context_error"].as_str());
    let error = error.map(|text| {
        if text == "Cancelled" {
            "취소됨(cancelled)"
        } else {
            text
        }
    });
    let status = if error.is_some() {
        "error"
    } else if result.is_null() {
        "running"
    } else {
        "ok"
    };
    let routed = Run::snapshot_body_result(&snapshot, "route").unwrap_or(&Value::Null);
    let researched = Run::snapshot_body_result(&snapshot, "research").unwrap_or(&Value::Null);
    let written = Run::snapshot_body_result(&snapshot, "write")
        .and_then(|result| result.get("result"))
        .unwrap_or(&Value::Null);
    let planned = &researched["planned"];
    let cited_preview = Run::snapshot_body_result(&snapshot, "cite-plan")
        .and_then(|result| result.get("plan"))
        .map(|plan| json!({"mode": mode, "items": array(&plan["items"]).iter().map(|item|
            json!({"id": item["id"], "name": item["query"], "needs": item["needs"], "status": "pending"})
        ).collect::<Vec<_>>() })).unwrap_or(Value::Null);
    let final_result = if result.is_object() { result } else { written };
    let plan = first(&[
        &final_result["plan"],
        &planned["trace"],
        &activity["progress"]["plan"],
        &cited_preview,
    ]);
    let route = first(&[
        &final_result["routing"],
        &planned["routing"],
        &researched["trace"],
        &routed["trace"],
    ]);
    let entries = array(route);
    let routed_by = main_method(entries);
    let materials = first(&[
        &final_result["pairs"],
        &planned["pairs"],
        &researched["pairs"],
    ]);
    let pairs = pairs(materials, entries, plan);
    let context = first(&[&final_result["context"], &planned["context"]]);
    let usage = if final_result["usage"].is_object() {
        final_result["usage"].clone()
    } else {
        telemetry::usage(&activity, context.as_str(), array(materials), entries, plan)
    };
    let plan = plan_trace(plan, &plan_config, duration, &pairs);
    let answers = if final_result["answers"].is_object() {
        answer_pair(&final_result["answers"])
    } else {
        answer_pair(
            &json!({"before":activity["before"]["answer"],"after":activity["after"]["answer"]}),
        )
    };
    let writer = if final_result.pointer("/plan/path/writer").and_then(Value::as_str) == Some("verified") {
        json!({"name":final_result["writer"]["name"], "engine":"llm","mode":"batch",
            "prompt":effective.and_then(|v| v.pointer("/path/writerPrompt"))})
    } else {array(&job["writers"])
        .iter()
        .find(|w| {
            if let Some(id) = final_result.pointer("/plan/path/writerId") {
                return id.is_number() && w["id"] == *id;
            }
            request["writerId"].as_i64()
                .map_or_else(|| w["active"] == true, |id| w["id"] == id)
        })
        .cloned()
        .unwrap_or_else(|| json!({"name":final_result["writer"]["name"].as_str().unwrap_or("기본 조립"),
            "engine":"template","mode":"batch"}))};
    let stage = if status == "running" {
        if written.is_object() {
            "answering"
        } else {
            "augment"
        }
    } else {
        "done"
    };
    let progress = if status == "running" && mode != "classic" && activity["progress"].is_object() {
        let progress = &activity["progress"];
        json!({"stage":progress["stage"],"detail":progress["detail"],"at":progress["at"]})
    } else if status == "running" && mode != "classic" {
        let has_node = |node| events(&snapshot).any(|entry| entry["event"]["node"] == node);
        let stage = if has_node("answer-evaluate") { "evaluate" }
            else if written.is_object() || has_node("answer-draft") { "answer" }
            else if cited_preview.is_object() || planned.is_object() { "build" }
            else { "analyze" };
        json!({"stage":stage,"at":created_at})
    } else {
        Value::Null
    };
    let mut nodes = BTreeSet::new();
    if !plan.is_null() {
        nodes.insert("analyze".to_owned());
        for item in array(&plan["items"]) {
            if let Some(key) = item["id"].as_str() {
                nodes.insert(format!("item:{key}"));
            }
        }
        for round in array(&plan["rounds"]) {
            if let Some(index) = round["round"].as_u64() {
                nodes.insert(format!("answer:{index}"));
                if !round["evaluation"].is_null() {
                    nodes.insert(format!("evaluate:{index}"));
                }
            }
        }
    } else if !final_result.is_null() || !researched.is_null() {
        nodes.insert("classic".to_owned());
    }
    for endpoint in ["before", "after"] {
        if !answers[endpoint].is_null() {
            nodes.insert(format!("answer:{endpoint}"));
        }
    }
    let mut node_versions = BTreeMap::<String, Vec<&Value>>::new();
    for phase in telemetry::phases(&activity) {
        let keys = array(&phase["nodeKeys"])
            .iter()
            .filter_map(Value::as_str)
            .chain(
                array(&phase["usage"])
                    .iter()
                    .filter(|call| call["kind"] == "chat")
                    .filter_map(|call| call["node"].as_str()),
            )
            .collect::<BTreeSet<_>>();
        for key in keys {
            nodes.insert(key.to_owned());
            node_versions
                .entry(key.to_owned())
                .or_default()
                .push(&phase["at"]);
        }
    }
    json!({
        "id":id,"createdAt":created_at,"query":request["query"],"source":source,
        "effort":if source=="mcp" {request["effort"].clone()} else {Value::Null},
        "status":status,"stage":stage,"error":error,"durationMs":duration,
        "routing":if entries.is_empty() {Value::Null} else {routing(entries,job)},
        "researcherRouting":routed_by,
        "settings":{"router":job["routing"],"groups":job["groups"],"writer":writer,
            "path":effective.and_then(|job|job.get("path")),
            "plan":plan_config,"chat":job["ai"]["chat"],"embedding":job["ai"]["embedding"]},
        "pairs":pairs,"context":context,
        "answers":answers,"plan":plan,"planProgress":first(&[&final_result["planProgress"],&progress]),
        "usage":usage,"budget":first(&[&final_result["budget"],&activity["write"]["budget"]]),"nodes":nodes,"nodeVersions":node_versions,
        "writer":if final_result["writer"].is_null() { json!({"mode":writer["mode"],"calls":0}) } else {final_result["writer"].clone()}
    })
}

fn first<'a>(values: &[&'a Value]) -> &'a Value {
    values
        .iter()
        .copied()
        .find(|value| !value.is_null())
        .unwrap_or(&Value::Null)
}

fn step_mode(entry: &Value) -> String {
    let labels = array(&entry["steps"])
        .iter()
        .filter_map(|step| step["type"].as_str())
        .collect::<Vec<_>>();
    if labels.is_empty() {
        "none".into()
    } else {
        labels.join(" → ")
    }
}

fn main_method(entries: &[Value]) -> Option<String> {
    Some(step_mode(
        entries
            .iter()
            .find(|entry| entry["kind"] == "group")
            .or_else(|| entries.first())?,
    ))
}

fn pairs(raw: &Value, entries: &[Value], plan: &Value) -> Vec<Value> {
    array(raw).iter().map(|p| {
        let trace = entries.iter().find(|entry| {
            entry["kind"] == "procedure" && entry["researcher"] == p["researcher"] && entry["item"] == p["item"]
        });
        let material_count = array(&p["materials"]).len();
        let mode = trace.map_or_else(|| {
            if material_count == 0 {"skipped(no-material)".into()} else {"none".into()}
        },|entry| if entry["fallback"]==true {"default".into()} else {step_mode(entry)});
        let mut out = json!({"researcher":p["researcher"],"procedure":p["procedure"],
            "materials":array(&p["materials"]),"materialCount":material_count,"procedureRouting":mode});
        if p["error"].is_string() { out["error"] = p["error"].clone(); }
        if let Some(item) = p["item"].as_str() {
            out["item"] = array(&plan["items"]).iter().find(|i| i["id"]==item)
                .map_or_else(|| json!(item),|i|i["name"].clone());
            out["_itemId"] = json!(item);
        }
        out
    }).collect()
}

fn score_entries(entry: &Value, config: &Value) -> Vec<Value> {
    let names = array(config)
        .iter()
        .filter_map(|candidate| Some((candidate["id"].as_i64()?, candidate["name"].as_str()?)))
        .collect::<BTreeMap<_, _>>();
    array(&entry["steps"])
        .iter()
        .rev()
        .find(|step| !array(&step["scores"]).is_empty())
        .into_iter()
        .flat_map(|step| array(&step["scores"]))
        .filter_map(|score| {
            let name = *names.get(&score["id"].as_i64()?)?;
            let selected = array(&entry["selected"])
                .iter()
                .any(|chosen| chosen == name);
            Some(json!({"name":name,"score":score["score"],"selected":selected}))
        })
        .collect()
}

fn routing(entries: &[Value], config: &Value) -> Value {
    let mut groups = BTreeMap::<String, Vec<Value>>::new();
    let mut individual = BTreeMap::<String, Vec<Value>>::new();
    let mut researchers = BTreeMap::<String, Value>::new();
    let mut procedures = Vec::new();
    let mut parts = Vec::new();
    for entry in entries {
        match entry["kind"].as_str() {
            Some("procedure") => {
                let mut result = json!({"researcher":entry["researcher"],"candidates":score_entries(entry,&config["procedures"])});
                if entry["fallback"] == true {
                    result["fallback"] = json!("default");
                }
                procedures.push(result);
            }
            Some("group" | "individual") => {
                let query = entry["query"].as_str().unwrap_or_default().to_owned();
                if !parts.contains(&query) {
                    parts.push(query.clone());
                }
                for score in score_entries(entry, &config["researchers"]) {
                    let name = score["name"].as_str().unwrap_or_default().to_owned();
                    let previous = researchers.entry(name).or_insert_with(|| score.clone());
                    let selected = previous["selected"] == true || score["selected"] == true;
                    if score["score"].as_f64().unwrap_or(f64::MIN)
                        > previous["score"].as_f64().unwrap_or(f64::MIN)
                    {
                        *previous = score;
                    }
                    previous["selected"] = json!(selected);
                }
                if entry["kind"] == "individual" {
                    individual.entry(query).or_default().push(json!({"researcher":entry["researcher"],"selected":!array(&entry["selected"]).is_empty(),
                        "mode":step_mode(entry),"steps":entry["steps"]}));
                } else {
                    let id = array(&config["groups"])
                        .iter()
                        .find(|group| group["name"] == entry["group"])
                        .map_or(Value::Null, |group| group["id"].clone());
                    groups.entry(query).or_default().push(json!({"groupId":id,"group":entry["group"],
                        "router":entry["router"],"selected":entry["selected"],"mode":step_mode(entry),"steps":entry["steps"]}));
                }
            }
            _ => {}
        }
    }
    let group_steps = groups
        .iter()
        .map(|(query, items)| {
            let steps = items
                .iter()
                .flat_map(|item| array(&item["steps"]))
                .collect::<Vec<_>>();
            json!({"asked":query,"steps":steps})
        })
        .collect::<Vec<_>>();
    let grouped = |entry: BTreeMap<String, Vec<Value>>| {
        entry
            .into_iter()
            .map(|(asked, results)| json!({"asked":asked,"results":results}))
            .collect::<Vec<_>>()
    };
    json!({"parts":parts.get(1..).unwrap_or_default(),"researcherSteps":group_steps,
        "groups":grouped(groups),"individual":grouped(individual),
        "researchers":researchers.into_values().collect::<Vec<_>>(),"procedures":procedures})
}

fn answer(value: &Value, error: &Value) -> Value {
    if value.is_object() {
        let mut answer = value.clone();
        if answer["ms"].is_null() {
            answer["ms"] = json!(0);
        }
        return answer;
    }
    json!({"text":value,"error":error,"ms":0})
}

fn answer_pair(value: &Value) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    let mut answers = json!({});
    for key in ["before", "after"] {
        if !value[key].is_null() {
            answers[key] = answer(&value[key], &Value::Null);
        }
    }
    if answers
        .as_object()
        .is_some_and(|answers| answers.is_empty())
    {
        Value::Null
    } else {
        answers
    }
}

fn plan_trace(raw: &Value, plan_config: &Value, duration: i64, pairs: &[Value]) -> Value {
    if !raw.is_object() {
        return Value::Null;
    }
    let mut result = raw.clone();
    let mut limits = plan_config.clone();
    if let Some(limits) = limits.as_object_mut() {
        limits.remove("prompts");
        limits.remove("mode");
    }
    if result["limits"].is_null() {
        result["limits"] = limits;
    }
    if result["levels"].is_null() {
        result["levels"] = json!([]);
    }
    if result["ms"].is_null() {
        result["ms"] = json!(duration);
    }
    if let Some(items) = result["items"].as_array_mut() {
        for item in items.iter_mut() {
            if item["pairs"].is_null() {
                item["pairs"] = json!(pairs.iter().filter(|p| p["_itemId"]==item["id"]).map(|p| {
                    json!({"researcher":p["researcher"],"procedure":p["procedure"],"materialCount":p["materialCount"],
                        "procedureRouting":p["procedureRouting"],"error":p["error"]})
                }).collect::<Vec<_>>());
            }
            if let Some(assessment) = item.get_mut("assessment").filter(|v| v.is_object()) {
                if assessment["decision"].is_null() {
                    let skip = assessment["outcome"] == "synthesized";
                    assessment["decision"] = json!(if skip { "skip" } else { "research" });
                    assessment["reason"] = json!(if skip {
                        "covered"
                    } else if assessment["error"].is_string() {
                        "assess-failed"
                    } else {
                        "gaps"
                    });
                    if !assessment["facts"].is_array() {
                        assessment["facts"] = json!([]);
                    }
                }
            }
        }
    }
    let items = result["items"].as_array().cloned().unwrap_or_default();
    let steps = array(&result["steps"]).iter().enumerate().filter_map(|(index,step)| {
        let mut out = step.clone();
        let item = items.iter().find(|item| item["id"] == step["item"]);
        let is_old_shape = |key:&str| step[key].is_null();
        if is_old_shape("seq") { out["seq"] = json!(index+1); }
        if is_old_shape("at") { out["at"] = json!(0); }
        if is_old_shape("ms") { out["ms"] = json!(0); }
        if is_old_shape("round") { out["round"] = json!(item.and_then(|i|i["round"].as_u64()).unwrap_or(0)); }
        match step["kind"].as_str()? {
            "seed" if is_old_shape("created") => {
                if step["item"].is_string() { return None; }
                out["source"] = json!(if out["round"]==0 {"query"} else {"evaluation"});
                out["method"] = plan_config["dedupe"].clone();
                out["created"] = step["items"].clone();
                out["candidates"] = json!(array(&step["items"]).iter().filter_map(|id| items.iter().find(|i| &i["id"] == id))
                    .map(|i|json!({"name":i["name"],"description":i["description"]})).collect::<Vec<_>>());
                out["promoted"] = json!([]);
                out["rebuild"] = json!([]);
                out["dropped"] = json!(0);
            }
            "build" if is_old_shape("provided") => {
                let wave = array(&result["waves"]).iter().position(|wave|array(wave).contains(&step["item"])).unwrap_or(0)+1;
                out["wave"] = json!(wave);
                let provided: Vec<_> = item.into_iter().flat_map(|i|array(&i["needs"])).filter_map(|id|items.iter().find(|i|&i["id"]==id))
                    .map(|source| json!({"item":source["id"],"chars":source["context"].as_str().unwrap_or_default().chars().count()})).collect();
                out["provided"] = json!(provided);
                out["contextChars"] = json!(item.and_then(|i|i["context"].as_str()).unwrap_or_default().chars().count());
            }
            "prerequisites" if is_old_shape("level") => {
                out["level"] = json!(item.and_then(|i|i["level"].as_u64()).unwrap_or(1)+1);
                if !out["drafts"].is_array() { out["drafts"] = json!([]); }
            }
            "evaluate" if step["missing"].is_array() => out["missing"] = json!(array(&step["missing"]).len()),
            _ => {}
        }
        Some(out)
    }).collect::<Vec<_>>();
    result["steps"] = json!(steps);
    let rounds = array(&result["rounds"])
        .iter()
        .map(|round| {
            let mut out = round.clone();
            out["answer"] = answer(&round["answer"], &round["answerError"]);
            if out["evaluation"].is_object() && out["evaluation"]["pass"].is_null() {
                out["evaluation"]["pass"] = json!(round["pass"] == true);
            }
            if out["contextChars"].is_null() {
                out["contextChars"] = json!(0);
            }
            if out["addedItemIds"].is_null() {
                let next = out["round"].as_u64().unwrap_or_default() + 1;
                out["addedItemIds"] = json!(items
                    .iter()
                    .filter(|i| i["round"] == next && i["top"] == true)
                    .map(|i| &i["id"])
                    .collect::<Vec<_>>());
            }
            out
        })
        .collect::<Vec<_>>();
    result["rounds"] = json!(rounds);
    result
}

pub(super) fn node(detail: &Value, activity: &Value, key: &str) -> Option<Value> {
    let actual = telemetry::nodes(activity).remove(key);
    if actual.is_none() && !array(&detail["nodes"]).iter().any(|node| node == key) {
        return None;
    }
    let mut doc = actual.unwrap_or_else(|| json!({"key":key,"at":detail["createdAt"],"calls":[]}));
    if let Some(item_id) = key.strip_prefix("item:") {
        let items = array(&detail["plan"]["items"]);
        let Some(item) = items.iter().find(|item| item["id"] == item_id) else {
            return Some(doc);
        };
        let pairs = array(&detail["pairs"])
            .iter()
            .filter(|pair| pair["_itemId"] == item_id)
            .collect::<Vec<_>>();
        if !pairs.is_empty() {
            doc["augment"] = json!({"routing":detail["routing"],"pairs":pairs,"context":item["context"],
                "researcherRouting":detail["researcherRouting"],"writer":detail["writer"]});
        }
    }
    Some(doc)
}

pub(super) fn token_summary(usage: &Value) -> Value {
    let mut models = BTreeMap::<(&str, &str, &str), [u64; 4]>::new();
    for entry in array(&usage["entries"]) {
        let key = (
            entry["kind"].as_str().unwrap_or("chat"),
            entry["server"].as_str().unwrap_or_default(),
            entry["model"].as_str().unwrap_or_default(),
        );
        let total = models.entry(key).or_default();
        for (current, name) in total
            .iter_mut()
            .zip(["input", "output", "calls", "measured"])
        {
            *current += entry[name].as_u64().unwrap_or_default();
        }
    }
    let models = models.into_iter().map(|((kind,server,model),[input,output,calls,measured])| {
        json!({"kind":kind,"server":server,"model":model,"input":input,"output":output,"calls":calls,"measured":measured})
    }).collect::<Vec<_>>();
    json!({"context":usage["context"]["tokens"],"models":models})
}


#[cfg(test)]
mod graph_result_tests {
    use super::*;
    use async_trait::async_trait;
    use ruvent_graph::{Activation, Binding, ExecutionStep, Executor, Inbox, Input, InputPolicy, Message, Node, Output, Plan, Preparation, Stage};

    struct Writer;

    #[async_trait]
    impl Executor for Writer {
        async fn input(&self, _: &Binding, snapshot: &Inbox) -> ruvent_graph::Result<Input> {
            Ok(Input::Fire { key: "first".into(), take: snapshot.pending.iter().map(|message| message.id.clone()).collect(), read: Vec::new(), state: Value::Null })
        }

        async fn body(&self, _: &Binding, _: &Activation, _: &[Message]) -> ruvent_graph::Result<Value> {
            Ok(json!({"result": {"context": "written context"}}))
        }

        async fn output(&self, _: &Binding, _: &Activation, _: &Value) -> ruvent_graph::Result<Output> {
            unreachable!("the fixture inspects the body result before running the gate")
        }
    }

    #[tokio::test]
    async fn admin_reads_committed_body_results_across_snapshot_versions() {
        for version in [1, 2, 3, 4] {
            let native_binding = Binding { implementation: "test".into(), config: Value::Null };
            let input = if version == 1 { native_binding.clone() } else { Binding::all_of(InputPolicy { required: [("query".into(), 1)].into(), ..Default::default() }).unwrap() };
            let plan = Plan {
                project: "project".into(),
                revision: "1".into(),
                entries: ["write".into()].into(),
                max_activations: 1,
                nodes: [("write".into(), Node { input, body: native_binding.clone(), output: native_binding, targets: Default::default() })].into(),
            };
            let mut snapshot = serde_json::to_value(Run::new(plan, "test".into()).unwrap()).unwrap();
            let fields = snapshot.as_object_mut().unwrap();
            if version < 4 {
                fields.remove("result_references");
            }
            if version < 3 {
                fields.remove("split_execution");
            }
            let mut run: Run = serde_json::from_value(snapshot).unwrap();
            assert_eq!(run.snapshot_version(), version);
            let mut event = run.register_input("write", Message { id: "producer".into(), kind: "query".into(), group: "group".into(), value: Value::Null }).unwrap();
            while event.stage != Stage::Output {
                if event.step == ExecutionStep::Result {
                    assert_admin_context(&run);
                }
                let Preparation::Work(work) = run.prepare(&event).unwrap() else { panic!("expected work") };
                event = run.commit(work.evaluate(&Writer).await.unwrap()).unwrap().remove(0);
            }
            assert_admin_context(&run);
        }
    }

    fn assert_admin_context(run: &Run) {
        let response = native(1, json!({"query": "input"}), serde_json::to_value(run).unwrap(), None, Value::Null, 0, Value::Null);
        assert_eq!(response["stage"], "answering");
        assert_eq!(response["context"], "written context");
    }
}
