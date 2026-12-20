//! A tiny cancellation token (cloneable; `cancel()` from anywhere, e.g. a UI button).

use std::sync::Arc;
use tokio::sync::watch;

#[derive(Debug, Clone)]
pub struct CancelToken {
    tx: Arc<watch::Sender<bool>>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        let (tx, _) = watch::channel(false);
        CancelToken { tx: Arc::new(tx) }
    }

    pub fn cancel(&self) {
        self.tx.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    /// Resolves once `cancel()` was called.
    pub async fn cancelled(&self) {
        let mut rx = self.tx.subscribe();
        // Sender lives as long as self, so this cannot fail.
        let _ = rx.wait_for(|c| *c).await;
    }
}
