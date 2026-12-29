use super::{Database, Failure};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use tokio::sync::broadcast::{self, Receiver, Sender};
use tokio_postgres::{AsyncMessage, Config, NoTls};

// One LISTEN connection per database with viewers. The last receiver releases it.
#[derive(Default)]
pub(super) struct Changes(Mutex<HashMap<Option<String>, Weak<Feed>>>);

struct Feed {
    tx: Sender<String>,
    ready: AtomicBool,
}

impl Database {
    pub(crate) fn ui_changes(&self, project: Option<&str>) -> (Receiver<String>, bool) {
        let mut feeds = self.ui.0.lock().unwrap();
        let key = project.map(str::to_owned);
        if let Some(feed) = feeds
            .get(&key)
            .and_then(Weak::upgrade)
            .filter(|feed| feed.tx.receiver_count() > 0)
        {
            let rx = feed.tx.subscribe();
            return (rx, feed.ready.load(Ordering::Acquire));
        }
        feeds.retain(|_, tx| tx.strong_count() > 0);
        let (tx, rx) = broadcast::channel(256);
        let feed = Arc::new(Feed {
            tx,
            ready: AtomicBool::new(false),
        });
        feeds.insert(key, Arc::downgrade(&feed));
        let config = match project {
            Some(project) => self
                .settings
                .project_config(project, self.is_migrated(project)),
            None => self.settings.catalog_config(),
        };
        let catalog = project.is_none();
        tokio::spawn(async move {
            tokio::select! {
                _ = feed.tx.closed() => (),
                _ = async {
                    loop {
                        if let Err(error) = listen(&config, &feed, catalog).await {
                            eprintln!("UI notifications: {error}");
                        }
                        feed.ready.store(false, Ordering::Release);
                        let _ = feed.tx.send("offline".into());
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                } => ()
            }
        });
        (rx, false)
    }
}

async fn listen(config: &Config, feed: &Feed, catalog: bool) -> Result<(), Failure> {
    let (client, mut connection) = config.connect(NoTls).await?;
    let subscribe = async {
        client.batch_execute("LISTEN dc_ui").await?;
        let trigger = if catalog {
            "dc_ui_registry"
        } else {
            "dc_ui_run"
        };
        if client
            .query_opt(
                "SELECT 1 FROM pg_trigger WHERE tgname=$1 AND tgenabled <> 'D' LIMIT 1",
                &[&trigger],
            )
            .await?
            .is_none()
        {
            return Err("UI notifications require provision".into());
        }
        // Reconcile commits made before LISTEN or while disconnected.
        feed.ready.store(true, Ordering::Release);
        let _ = feed.tx.send("sync".into());
        std::future::pending::<Result<(), Failure>>().await
    };
    tokio::select! {
        result = subscribe => result,
        result = async {
            while let Some(message) = std::future::poll_fn(|cx| connection.poll_message(cx)).await {
                if let AsyncMessage::Notification(change) = message? {
                    let _ = feed.tx.send(change.payload().to_owned());
                }
            }
            Ok(())
        } => result,
    }
}
