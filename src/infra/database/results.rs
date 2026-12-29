use std::{collections::HashMap, sync::Mutex};
use tokio::sync::watch;

type Key = (String, String);

// The PostgreSQL notification is a hint. Only the durable result answers a caller.
#[derive(Default)]
pub(super) struct Signals(Mutex<HashMap<Key, watch::Sender<()>>>);

pub(crate) struct Waiter<'a> {
    signals: &'a Signals,
    key: Key,
    receiver: Option<watch::Receiver<()>>,
}

impl Signals {
    pub(super) fn subscribe(&self, project: &str, id: &str) -> Waiter<'_> {
        let key = (project.to_owned(), id.to_owned());
        let receiver = self
            .0
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_insert_with(|| watch::channel(()).0)
            .subscribe();
        Waiter {
            signals: self,
            key,
            receiver: Some(receiver),
        }
    }

    pub(super) fn complete(&self, project: &str, id: &str) {
        if let Some(tx) = self
            .0
            .lock()
            .unwrap()
            .get(&(project.to_owned(), id.to_owned()))
        {
            tx.send_replace(());
        }
    }
}

impl Waiter<'_> {
    pub(crate) async fn changed(&mut self) {
        let _ = self.receiver.as_mut().unwrap().changed().await;
    }
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        let mut entries = self.signals.0.lock().unwrap();
        drop(self.receiver.take());
        if entries
            .get(&self.key)
            .is_some_and(|tx| tx.receiver_count() == 0)
        {
            entries.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn remembered_until_read_and_scoped_to_project_and_run() {
        let signals = Signals::default();
        let mut a = signals.subscribe("p", "r");
        let b = signals.subscribe("p", "r");
        let other = signals.subscribe("q", "r");
        let different = signals.subscribe("p", "s");
        signals.complete("p", "r");
        assert!(a.receiver.as_ref().unwrap().has_changed().unwrap());
        assert!(b.receiver.as_ref().unwrap().has_changed().unwrap());
        assert!(!other.receiver.as_ref().unwrap().has_changed().unwrap());
        assert!(!different.receiver.as_ref().unwrap().has_changed().unwrap());
        drop(b);
        a.changed().await;
        signals.complete("p", "r");
        assert!(a.receiver.as_ref().unwrap().has_changed().unwrap());
        drop((a, other, different));
        assert!(signals.0.lock().unwrap().is_empty());
    }
}
