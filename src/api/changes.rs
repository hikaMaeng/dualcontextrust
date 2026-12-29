use super::{Database, Extension, HttpError, Path, State};
use axum::{
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::get,
    Router,
};
use futures_util::stream;
use std::{convert::Infallible, sync::Arc};
use tokio::sync::broadcast::{error::RecvError, Receiver};

pub(super) fn routes(db: Arc<Database>) -> Router {
    Router::new()
        .route("/api/catalog-events", get(catalog))
        .route("/projects/{project}/api/admin/changes", get(project_events))
        .with_state(db)
}

async fn catalog(
    State(db): State<Arc<Database>>,
    Extension(_): Extension<super::auth::SessionAccount>,
) -> Response {
    events(db.ui_changes(None), true)
}

async fn project_events(
    State(db): State<Arc<Database>>,
    Path(project): Path<String>,
) -> Result<Response, HttpError> {
    db.pool(&project)?;
    Ok(events(db.ui_changes(Some(&project)), false))
}

fn events((rx, ready): (Receiver<String>, bool), catalog: bool) -> Response {
    let updates = stream::unfold((rx, ready), move |(mut rx, first)| async move {
        let key = if first {
            "ready".to_owned()
        } else {
            loop {
                match rx.recv().await {
                    Err(RecvError::Closed) => return None,
                    Err(RecvError::Lagged(_)) => break "sync".into(),
                    Ok(key) if matches!(key.as_str(), "sync" | "offline") => break key,
                    Ok(key) if catalog && key == "catalog" => break key,
                    Ok(key)
                        if !catalog
                            && (key == "runs"
                                || matches!(key.split_once(':'),
                        Some(("crawl" | "checks" | "build", id)) if id.parse::<i32>().is_ok())) =>
                    {
                        break key
                    }
                    _ => continue,
                }
            }
        };
        Some((Ok::<_, Infallible>(Event::default().data(key)), (rx, false)))
    });
    (
        [("x-accel-buffering", "no"), ("cache-control", "no-store")],
        Sse::new(updates).keep_alive(KeepAlive::default()),
    )
        .into_response()
}
