use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use tokio::sync::watch;

#[derive(Debug, Clone, Default)]
pub struct ActiveStreamRegistry {
    entries: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
}

impl ActiveStreamRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, stream_id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        let mut guard = self.entries.lock().expect("stream registry mutex poisoned");
        guard.insert(stream_id.to_string(), tx);
        rx
    }

    pub fn cancel(&self, stream_id: &str) -> bool {
        let guard = self.entries.lock().expect("stream registry mutex poisoned");
        if let Some(tx) = guard.get(stream_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    pub fn unregister(&self, stream_id: &str) {
        let mut guard = self.entries.lock().expect("stream registry mutex poisoned");
        guard.remove(stream_id);
    }
}
