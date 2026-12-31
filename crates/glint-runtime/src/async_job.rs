//! Shared background async job handle backed by [`crate::tokio_runtime`].

/// Returns the shared Tokio runtime for background host I/O jobs.
pub fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    crate::tokio_runtime().map_err(|error| format!("无法启动后台异步执行器：{error}"))
}

/// Abort-on-drop handle to a background Tokio task yielding `Result<T, String>`.
pub struct Job<T> {
    handle: tokio::task::JoinHandle<()>,
    receiver: tokio::sync::oneshot::Receiver<Result<T, String>>,
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    pub fn start(
        future: impl std::future::Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<Self, String> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let handle = runtime()?.spawn(async move {
            let _ = sender.send(future.await);
        });
        Ok(Self { handle, receiver })
    }

    pub async fn result(mut self) -> Result<T, String> {
        (&mut self.receiver)
            .await
            .unwrap_or_else(|_| Err("后台操作已中断".to_owned()))
    }
}
