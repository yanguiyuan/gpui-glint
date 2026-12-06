use std::sync::OnceLock;
use thiserror::Error;

/// Errors raised when initializing the shared asynchronous runtime.
#[derive(Debug, Clone, Error)]
pub enum RuntimeError {
    #[error("无法启动共享异步运行时：{0}")]
    Init(String),
}

/// Returns the process-wide shared multi-threaded Tokio runtime.
pub fn tokio_runtime() -> Result<&'static tokio::runtime::Runtime, RuntimeError> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            let workers = std::thread::available_parallelism()
                .map(|n| n.get().clamp(2, 4))
                .unwrap_or(2);
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(workers)
                .thread_name("glint-rt-worker")
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| RuntimeError::Init(error.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_runtime_executes_async_tasks_and_returns_same_instance() {
        let rt1 = tokio_runtime().unwrap();
        let rt2 = tokio_runtime().unwrap();
        assert!(std::ptr::eq(rt1, rt2));
        let value = rt1.block_on(async { 40 + 2 });
        assert_eq!(value, 42);
    }
}
