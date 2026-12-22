//! Shared background async job handle backed by `glint_runtime::tokio_runtime`.

/// Returns the shared Tokio runtime for background IDE and host I/O jobs.
pub fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    glint_runtime::tokio_runtime().map_err(|error| format!("无法启动后台异步执行器：{error}"))
}

/// Abort-on-drop handle to a background Tokio task yielding `Result<T, String>`.
pub struct Job<T> {
    handle: tokio::task::JoinHandle<()>,
    receiver: async_channel::Receiver<Result<T, String>>,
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
        let (sender, receiver) = async_channel::bounded(1);
        let handle = runtime()?.spawn(async move {
            let _ = sender.send(future.await).await;
        });
        Ok(Self { handle, receiver })
    }

    pub async fn result(self) -> Result<T, String> {
        self.receiver
            .recv()
            .await
            .unwrap_or_else(|_| Err("后台操作已中断".to_owned()))
    }
}
