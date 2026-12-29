use dualcontextrust::{
    api,
    domain::{Application, ContextExecutor, GraphRunner, Service, WeakJudge},
    infra::{
        database::{self, Database, Failure},
        events::{Events, InlineGraph},
    },
};
use std::{env, sync::Arc};

#[tokio::main]
async fn main() -> Result<(), Failure> {
    let mut arguments = env::args().skip(1);
    let command = arguments.next().unwrap_or_else(|| "serve".into());
    match command.as_str() {
        "--version" | "-V" => {
            println!("dualcontextrust {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "provision" => return database::provision().await,
        "project-control" => return database::project_control(shutdown()).await,
        "ledger" => return ledger().await,
        "account" => {
            let operation = arguments.next().ok_or("Missing account operation")?;
            let email = arguments.next().ok_or("Missing email address")?;
            if operation == "assign-project" {
                let project = arguments.next().ok_or("Missing project ID")?;
                if arguments.next().is_some() {
                    return Err("Use account assign-project <email> <project>".into());
                }
                return api::assign_project(&email, &project).await;
            }
            if arguments.next().is_some() {
                return Err("Use account set-password <email> or account remove <email>".into());
            }
            return api::account_command(&operation, &email).await;
        }
        "serve" | "worker" | "--stdio" | "serve-inline-evaluation" => {}
        _ => {
            return Err(
                "usage: dualcontextrust [serve|worker|ledger|provision|account|--stdio [project]]"
                    .into(),
            )
        }
    }
    let database = Arc::new(Database::connect()?);
    database.refresh_projects().await?;
    let registry = Arc::clone(&database);
    let refresh = tokio::spawn(async move { registry.watch_projects().await });
    let judge = weak_judge()?;
    let executor = || {
        match &judge {
            Some(judge) => ContextExecutor::with_judge(database.clone(), judge.clone()),
            None => ContextExecutor::new(database.clone()),
        }
        .with_workspace(database.clone())
    };
    if command == "worker" {
        let worker = Events::worker(database.clone(), Arc::new(executor()))?;
        shutdown().await;
        worker.shutdown().await;
        refresh.abort();
        return Ok(());
    }
    let default_project = env::var("DC_DEFAULT_PROJECT")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "default".into());
    let stdio = if command == "--stdio" {
        Some(match arguments.next().as_deref() {
            Some("--project") => arguments.next().ok_or("Missing project after --project")?,
            Some(project) => project.into(),
            None => default_project.clone(),
        })
    } else {
        None
    };
    let (runner, publisher): (Arc<dyn GraphRunner>, _) = if command == "serve-inline-evaluation" {
        if env::var("DC_INLINE_EVALUATION").as_deref() != Ok("true") {
            return Err("Inline evaluation requires an isolated evaluation deployment".into());
        }
        let workers = env::var("DC_WORKERS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(2);
        (
            Arc::new(InlineGraph::new(
                database.clone(),
                Arc::new(executor()),
                workers,
            )?),
            None,
        )
    } else {
        let events = Arc::new(Events::connect(database.clone())?);
        let publisher = tokio::spawn({
            let events = events.clone();
            let scope = stdio.clone();
            async move { events.publish_entries(scope).await }
        });
        (events, Some(publisher))
    };
    let service: Arc<dyn Application> = Arc::new(
        match judge {
            Some(judge) => Service::with_judge(database.clone(), runner, &judge),
            None => Service::new(database.clone(), runner),
        }
        .with_workspace(database.clone())
        .with_project_graphs(database.clone()),
    );
    let result = if let Some(project) = stdio {
        api::stdio(service, project).await.map_err(Into::into)
    } else {
        let listener = tokio::net::TcpListener::bind(
            env::var("DC_LISTEN").unwrap_or_else(|_| "127.0.0.1:18083".into()),
        )
        .await?;
        let (owner, mut session) = database.web_owner().await?;
        let web = async {
            database.recover_authoring().await?;
            let router = api::router(service, default_project, database.clone()).await?;
            tokio::select! {
                result = async { axum::serve(listener, router).with_graceful_shutdown(shutdown()).await } => result.map_err(Into::into),
                _ = database.run_templates(&owner) => Err("Template driver exited".into()),
            }
        };
        tokio::select! {
            result = web => result,
            _ = &mut session => Err("Lost web ownership connection".into()),
        }
    };
    if let Some(publisher) = publisher {
        publisher.abort();
    }
    refresh.abort();
    result
}

fn weak_judge() -> Result<Option<Arc<WeakJudge>>, Failure> {
    let endpoint = env::var("DC_MODEL_BASE_URL").unwrap_or_default();
    let model = env::var("DC_MODEL_NAME").unwrap_or_default();
    if endpoint.is_empty() && model.is_empty() {
        return Ok(None);
    }
    if endpoint.is_empty() || model.is_empty() {
        return Err("Set DC_MODEL_BASE_URL and DC_MODEL_NAME together".into());
    }
    let token = env::var("DC_MODEL_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    Ok(Some(Arc::new(WeakJudge::new(&endpoint, model, token)?)))
}

async fn ledger() -> Result<(), Failure> {
    let token = env::var("DC_RUVENT_TOKEN")?;
    if token.len() < 32 {
        return Err("DC_RUVENT_TOKEN must be at least 32 bytes".into());
    }
    let text = serde_json::json!({
        "listen": env::var("DC_LEDGER_LISTEN").unwrap_or_else(|_| "0.0.0.0:7400".into()),
        "credentials": [{
            "name": "graph",
            "token": token,
            "methods": ["register_claimable", "claim", "complete"]
        }]
    });
    let config = ruvent_server::Config::from_json(&text.to_string())
        .map_err(|_| "Invalid ledger configuration")?;
    ruvent_server::run(&config, shutdown())
        .await
        .map_err(Into::into)
}

async fn shutdown() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
