//! Compile the offline project's citation policy using the installed server's plan format.
use dualcontextrust::domain::{
    project_graph::{GraphDefinition, PublishedGraph},
    validate_project, workspace_plan,
};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let project = std::env::args().nth(1).ok_or("missing project ID")?;
    validate_project(&project)?;
    let policy: GraphDefinition = serde_json::from_value(json!({
        "request": {"entry":"reference","maxSteps":1,"nodes":{"reference":{
            "body":{
                "implementation":"context-path.v1",
                "name":"시사 근거의 발표일, 적용 범위와 후속 조치",
                "writer":"citations","procedure":false,"reasoningEffort":"none",
                "selectPrompt":include_str!("../scripts/commonsense/news/select.txt")
            },
            "onPass":{"kind":"resume"}, "onFail":{"kind":"reject"}
        }}}
    }))?;
    let graph = PublishedGraph::compile(policy, workspace_plan(&project))?;
    graph.verify(&project)?;
    println!("{}", serde_json::to_string(&graph)?);
    Ok(())
}
