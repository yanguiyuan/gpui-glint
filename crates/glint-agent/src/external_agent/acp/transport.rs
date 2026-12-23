use super::*;

pub(super) struct ProcessGroupGuard {
    pid: u32,
}

impl ProcessGroupGuard {
    pub(super) fn terminate(&self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.pid as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            let _ = crate::child_process::command("taskkill")
                .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                .output();
        }
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        self.terminate();
    }
}

pub(super) struct IncomingRequest {
    pub(super) id: Value,
    pub(super) method: String,
    pub(super) params: Value,
}

pub(super) struct IncomingNotification {
    pub(super) method: String,
    pub(super) params: Value,
}

#[derive(Clone)]
pub(super) struct AcpTransport {
    outgoing: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    next_id: Arc<AtomicU64>,
    stderr_tail: Arc<Mutex<String>>,
}

impl AcpTransport {
    pub(super) fn spawn<R, W>(
        reader: R,
        mut writer: W,
        stderr_tail: Arc<Mutex<String>>,
    ) -> (
        Self,
        mpsc::UnboundedReceiver<IncomingRequest>,
        mpsc::UnboundedReceiver<IncomingNotification>,
        tokio::task::JoinHandle<()>,
        tokio::task::JoinHandle<()>,
    )
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (req_tx, req_rx) = mpsc::unbounded_channel::<IncomingRequest>();
        let (notif_tx, notif_rx) = mpsc::unbounded_channel::<IncomingNotification>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> =
            Default::default();

        let writer_task = tokio::spawn(async move {
            while let Some(line) = out_rx.recv().await {
                if writer.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if writer.write_all(b"\n").await.is_err() {
                    break;
                }
                if writer.flush().await.is_err() {
                    break;
                }
            }
        });

        let pending_reader = pending.clone();
        let stderr_reader = stderr_tail.clone();
        let reader_task = tokio::spawn(async move {
            let mut buffered = BufReader::new(reader);
            let mut line_bytes = Vec::with_capacity(4096);
            let close_reason = loop {
                line_bytes.clear();
                match read_bounded_line(&mut buffered, &mut line_bytes, MAX_LINE_BYTES).await {
                    Ok(0) => break "外部代理进程已关闭输出流".to_owned(),
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&line_bytes);
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                            append_tail(&stderr_reader, trimmed);
                            continue;
                        };
                        let method = message.get("method").and_then(Value::as_str);
                        let id = message.get("id").filter(|v| !v.is_null()).cloned();
                        match (id, method) {
                            (Some(id), None) => {
                                if let Some(numeric_id) = json_rpc_numeric_id(&id) {
                                    let sender = pending_reader
                                        .lock()
                                        .ok()
                                        .and_then(|mut map| map.remove(&numeric_id));
                                    if let Some(sender) = sender {
                                        let outcome = if let Some(error) = message.get("error") {
                                            Err(format_rpc_error(error))
                                        } else {
                                            Ok(message
                                                .get("result")
                                                .cloned()
                                                .unwrap_or(Value::Null))
                                        };
                                        let _ = sender.send(outcome);
                                    }
                                }
                            }
                            (Some(id), Some(method)) => {
                                let params =
                                    message.get("params").cloned().unwrap_or_else(|| json!({}));
                                let _ = req_tx.send(IncomingRequest {
                                    id,
                                    method: method.to_owned(),
                                    params,
                                });
                            }
                            (None, Some(method)) => {
                                let params =
                                    message.get("params").cloned().unwrap_or_else(|| json!({}));
                                let _ = notif_tx.send(IncomingNotification {
                                    method: method.to_owned(),
                                    params,
                                });
                            }
                            (None, None) => {}
                        }
                    }
                    Err(error) => break error,
                }
            };
            let suffix = stderr_reader
                .lock()
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .map(|s| format!("（stderr: {s}）"))
                .unwrap_or_default();
            let reason = format!("{close_reason}{suffix}");
            if let Ok(mut map) = pending_reader.lock() {
                for (_, sender) in map.drain() {
                    let _ = sender.send(Err(reason.clone()));
                }
            }
        });

        (
            Self {
                outgoing: out_tx,
                pending,
                next_id: Arc::new(AtomicU64::new(1)),
                stderr_tail,
            },
            req_rx,
            notif_rx,
            reader_task,
            writer_task,
        )
    }

    pub(super) async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| "ACP 请求状态锁定失败")?
            .insert(id, tx);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        if self.outgoing.send(encoded).is_err() {
            let _ = self.pending.lock().map(|mut map| map.remove(&id));
            return Err(self.eof_error("无法写入 ACP 请求"));
        }
        rx.await.map_err(|_| self.eof_error("ACP 连接已中断"))?
    }

    pub(super) fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        self.outgoing
            .send(encoded)
            .map_err(|_| self.eof_error("无法发送 ACP 通知"))
    }

    pub(super) fn respond_result(&self, id: Value, result: Value) {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        });
        if let Ok(encoded) = serde_json::to_string(&payload) {
            let _ = self.outgoing.send(encoded);
        }
    }

    pub(super) fn respond_error(&self, id: Value, code: i64, message: &str) {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message,
            },
        });
        if let Ok(encoded) = serde_json::to_string(&payload) {
            let _ = self.outgoing.send(encoded);
        }
    }

    pub(super) fn eof_error(&self, prefix: &str) -> String {
        let tail = self
            .stderr_tail
            .lock()
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        match tail {
            Some(tail) => format!("{prefix}（stderr: {tail}）"),
            None => prefix.to_owned(),
        }
    }
}

async fn read_bounded_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    buf: &mut Vec<u8>,
    limit: usize,
) -> Result<usize, String> {
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|e| format!("读取 ACP 输出失败：{e}"))?;
        if available.is_empty() {
            return Ok(buf.len());
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len().saturating_add(take) > limit {
                return Err("ACP 单行消息超过 16 MiB 限制".into());
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(buf.len());
        }
        let len = available.len();
        if buf.len().saturating_add(len) > limit {
            return Err("ACP 单行消息超过 16 MiB 限制".into());
        }
        buf.extend_from_slice(available);
        reader.consume(len);
    }
}

pub(super) fn json_rpc_numeric_id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<u64>().ok()))
}

pub(super) fn format_rpc_error(error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_i64);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("ACP 返回错误");
    match code {
        Some(code) => format!("ACP 错误 ({code}): {message}"),
        None => format!("ACP 错误: {message}"),
    }
}

pub(super) fn append_tail(tail: &Arc<Mutex<String>>, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if let Ok(mut guard) = tail.lock() {
        if !guard.is_empty() {
            guard.push('\n');
        }
        guard.push_str(text);
        if guard.len() > MAX_STDERR_TAIL_BYTES {
            let mut cut = guard.len() - MAX_STDERR_TAIL_BYTES;
            while cut < guard.len() && !guard.is_char_boundary(cut) {
                cut += 1;
            }
            guard.drain(..cut);
        }
    }
}

pub(super) fn strip_windows_verbatim_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
            format!(r"\\{}", &rest[4..])
        } else {
            rest.to_owned()
        }
    } else {
        raw.to_owned()
    }
}

pub(super) fn normalize_cwd(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(strip_windows_verbatim_prefix(&path.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

pub(super) fn spawn_child(
    config: &ExternalAgentConfig,
    cwd: Option<&Path>,
) -> Result<
    (
        tokio::process::Child,
        Option<ProcessGroupGuard>,
        tokio::process::ChildStdout,
        tokio::process::ChildStdin,
        Arc<Mutex<String>>,
    ),
    String,
> {
    let mut command = crate::child_process::async_command(&config.command);
    command
        .args(&config.args)
        .envs(&config.env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    if let Some(dir) = cwd
        .map(normalize_cwd)
        .filter(|p| !crate::ssh_project::is_remote(p) && p.is_dir())
    {
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动外部代理 `{}`：{e}", config.command))?;
    let guard = child.id().map(|pid| ProcessGroupGuard { pid });
    let stdout = child.stdout.take().ok_or("外部代理缺少 stdout 管道")?;
    let stdin = child.stdin.take().ok_or("外部代理缺少 stdin 管道")?;
    let stderr = child.stderr.take();
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = stderr {
        let tail = stderr_tail.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            while let Ok(n) = read_bounded_line(&mut reader, &mut buf, 64 * 1024).await {
                if n == 0 {
                    break;
                }
                let line = String::from_utf8_lossy(&buf);
                append_tail(&tail, line.trim_end());
                buf.clear();
            }
        });
    }
    Ok((child, guard, stdout, stdin, stderr_tail))
}
