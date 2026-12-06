use crate::command_builder::{build_download_args, build_update_args, proxy_url, DownloadOptions};
use crate::environment::{configure_windows, prepend_path, tool_path};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct RuntimeState {
    jobs: Arc<Mutex<HashMap<String, JobControl>>>,
}

impl RuntimeState {
    pub(crate) fn register_job(&self, job_id: String, cancel: Arc<AtomicBool>) {
        self.jobs
            .lock()
            .unwrap()
            .insert(job_id, JobControl { cancel, pid: None });
    }

    pub(crate) fn remove_job(&self, job_id: &str) {
        self.jobs.lock().unwrap().remove(job_id);
    }

    pub(crate) fn cancel_job(&self, job_id: &str) -> Result<(), String> {
        let control = self
            .jobs
            .lock()
            .unwrap()
            .get(job_id)
            .cloned()
            .ok_or_else(|| "任务不存在或已经结束".to_string())?;
        control.cancel.store(true, Ordering::SeqCst);
        if let Some(pid) = control.pid {
            kill_process_tree(pid);
        }
        Ok(())
    }
}

#[derive(Clone)]
struct JobControl {
    cancel: Arc<AtomicBool>,
    pid: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub urls: Vec<String>,
    pub options: DownloadOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateRequest {
    pub channel: String,
    pub options: DownloadOptions,
}

#[derive(Debug, Clone, Serialize)]
struct TaskEvent {
    job_id: String,
    index: usize,
    url: String,
    status: String,
    message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct LogEvent {
    job_id: String,
    index: Option<usize>,
    stream: String,
    line: String,
}

#[derive(Debug, Clone, Serialize)]
struct ProgressEvent {
    job_id: String,
    index: usize,
    percent: Option<f32>,
    speed: String,
    eta: String,
    total: String,
}

#[derive(Debug, Clone, Serialize)]
struct FinishedEvent {
    job_id: String,
    ok: bool,
    cancelled: bool,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProxyTestResult {
    pub ok: bool,
    pub latency_ms: u128,
    pub message: String,
}

pub fn start_download(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    request: DownloadRequest,
) -> Result<String, String> {
    let urls = request
        .urls
        .iter()
        .map(|u| u.trim())
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    if urls.is_empty() {
        return Err("请至少输入一个 URL".into());
    }
    let job_id = Uuid::new_v4().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    state.inner().register_job(job_id.clone(), cancel.clone());
    let runtime = state.inner().clone();
    let job_for_thread = job_id.clone();
    thread::spawn(move || {
        run_download_queue(app, runtime, job_for_thread, urls, request.options, cancel)
    });
    Ok(job_id)
}

pub fn cancel_download(state: State<'_, RuntimeState>, job_id: String) -> Result<(), String> {
    state.inner().cancel_job(&job_id)
}

pub fn start_update(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    request: UpdateRequest,
) -> Result<String, String> {
    let job_id = format!("update-{}", Uuid::new_v4());
    let cancel = Arc::new(AtomicBool::new(false));
    state.inner().register_job(job_id.clone(), cancel.clone());
    let runtime = state.inner().clone();
    let job_for_thread = job_id.clone();
    thread::spawn(move || run_update(app, runtime, job_for_thread, request, cancel));
    Ok(job_id)
}

pub fn test_proxy(options: DownloadOptions) -> Result<ProxyTestResult, String> {
    let start = Instant::now();
    let mut args = vec![
        "--simulate".to_string(),
        "--skip-download".to_string(),
        "--no-warnings".to_string(),
        "--quiet".to_string(),
        "--print".to_string(),
        "webpage_url".to_string(),
    ];
    if let Some(proxy) = proxy_url(&options)? {
        args.extend(["--proxy".into(), proxy]);
    }
    // example.com is intentionally used here: it is a tiny generic page and
    // avoids a full media extraction while still exercising the proxy path.
    args.push("https://example.com/".into());
    let output = run_capture(&args)?;
    let latency_ms = start.elapsed().as_millis();
    if output.status.success() {
        Ok(ProxyTestResult {
            ok: true,
            latency_ms,
            message: format!("连接成功，延迟约 {} ms", latency_ms),
        })
    } else {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Ok(ProxyTestResult {
            ok: false,
            latency_ms,
            message: if detail.is_empty() {
                "连接失败，请检查代理地址和网络".into()
            } else {
                detail
            },
        })
    }
}

pub fn open_output_folder(path: String) -> Result<(), String> {
    let path = Path::new(path.trim());
    if path.as_os_str().is_empty() {
        return Err("保存目录为空".into());
    }
    std::fs::create_dir_all(path).map_err(|e| format!("无法创建保存目录: {e}"))?;
    let mut command = if cfg!(windows) {
        let mut c = Command::new("explorer.exe");
        c.arg(path);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(path);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    configure_windows(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开保存目录: {e}"))
}

fn run_download_queue(
    app: AppHandle,
    runtime: RuntimeState,
    job_id: String,
    urls: Vec<String>,
    options: DownloadOptions,
    cancel: Arc<AtomicBool>,
) {
    let mut overall_ok = true;
    let mut final_message = String::from("队列完成");
    for (index, url) in urls.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            final_message = "已取消".into();
            break;
        }
        emit_task(
            &app,
            TaskEvent {
                job_id: job_id.clone(),
                index,
                url: url.clone(),
                status: "starting".into(),
                message: None,
            },
        );
        let args = match build_download_args(&options, url) {
            Ok(args) => args,
            Err(error) => {
                overall_ok = false;
                final_message = error.clone();
                emit_task(
                    &app,
                    TaskEvent {
                        job_id: job_id.clone(),
                        index,
                        url: url.clone(),
                        status: "error".into(),
                        message: Some(error),
                    },
                );
                continue;
            }
        };
        let status = run_child_with_events(&app, &runtime, &job_id, index, &args, &cancel);
        if status.cancelled {
            final_message = "已取消".into();
            emit_task(
                &app,
                TaskEvent {
                    job_id: job_id.clone(),
                    index,
                    url: url.clone(),
                    status: "cancelled".into(),
                    message: None,
                },
            );
            break;
        }
        if status.success {
            emit_task(
                &app,
                TaskEvent {
                    job_id: job_id.clone(),
                    index,
                    url: url.clone(),
                    status: "completed".into(),
                    message: None,
                },
            );
        } else {
            overall_ok = false;
            final_message = status.message.clone();
            emit_task(
                &app,
                TaskEvent {
                    job_id: job_id.clone(),
                    index,
                    url: url.clone(),
                    status: "error".into(),
                    message: Some(status.message),
                },
            );
        }
    }
    runtime.jobs.lock().unwrap().remove(&job_id);
    emit_finished(
        &app,
        FinishedEvent {
            job_id,
            ok: overall_ok && !cancel.load(Ordering::SeqCst),
            cancelled: cancel.load(Ordering::SeqCst),
            message: final_message,
        },
    );
}

fn run_update(
    app: AppHandle,
    runtime: RuntimeState,
    job_id: String,
    request: UpdateRequest,
    cancel: Arc<AtomicBool>,
) {
    let args = match build_update_args(&request.channel, &request.options) {
        Ok(args) => args,
        Err(error) => {
            emit_finished(
                &app,
                FinishedEvent {
                    job_id: job_id.clone(),
                    ok: false,
                    cancelled: false,
                    message: error,
                },
            );
            runtime.jobs.lock().unwrap().remove(&job_id);
            return;
        }
    };
    let status = run_child_with_events(&app, &runtime, &job_id, 0, &args, &cancel);
    runtime.jobs.lock().unwrap().remove(&job_id);
    emit_finished(
        &app,
        FinishedEvent {
            job_id,
            ok: status.success,
            cancelled: status.cancelled,
            message: status.message,
        },
    );
}

struct ChildStatus {
    success: bool,
    cancelled: bool,
    message: String,
}

fn run_child_with_events(
    app: &AppHandle,
    runtime: &RuntimeState,
    job_id: &str,
    index: usize,
    args: &[String],
    cancel: &Arc<AtomicBool>,
) -> ChildStatus {
    let path = tool_path("yt-dlp.exe");
    let mut command = Command::new(path);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    prepend_path(&mut command);
    configure_windows(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return ChildStatus {
                success: false,
                cancelled: false,
                message: format!("无法启动 yt-dlp.exe: {error}"),
            }
        }
    };
    let pid = child.id();
    if let Ok(mut jobs) = runtime.jobs.lock() {
        if let Some(control) = jobs.get_mut(job_id) {
            control.pid = Some(pid);
        }
    }

    let (tx, rx) = mpsc::channel::<(String, String)>();
    spawn_reader(child.stdout.take(), "stdout", tx.clone());
    spawn_reader(child.stderr.take(), "stderr", tx);
    let mut disconnected = false;
    while !disconnected {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok((stream, line)) => handle_line(app, job_id, index, &stream, &line),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::SeqCst) {
                    kill_process_tree(pid);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => disconnected = true,
        }
    }
    let status = child.wait();
    if cancel.load(Ordering::SeqCst) {
        kill_process_tree(pid);
    }
    if let Ok(mut jobs) = runtime.jobs.lock() {
        if let Some(control) = jobs.get_mut(job_id) {
            control.pid = None;
        }
    }
    let cancelled = cancel.load(Ordering::SeqCst);
    match status {
        Ok(exit) if exit.success() && !cancelled => ChildStatus {
            success: true,
            cancelled: false,
            message: "完成".into(),
        },
        Ok(_exit) if cancelled => ChildStatus {
            success: false,
            cancelled: true,
            message: "已取消".into(),
        },
        Ok(exit) => ChildStatus {
            success: false,
            cancelled: false,
            message: format!(
                "yt-dlp 退出码 {}",
                exit.code()
                    .map_or_else(|| "unknown".into(), |v| v.to_string())
            ),
        },
        Err(error) => ChildStatus {
            success: false,
            cancelled,
            message: format!("等待 yt-dlp 结束失败: {error}"),
        },
    }
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: Option<R>,
    stream: &str,
    tx: mpsc::Sender<(String, String)>,
) {
    if let Some(reader) = reader {
        let stream = stream.to_string();
        thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                match line {
                    Ok(line) => {
                        if tx.send((stream.clone(), line)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = tx.send((stream.clone(), format!("读取输出失败: {error}")));
                        break;
                    }
                }
            }
        });
    }
}

fn handle_line(app: &AppHandle, job_id: &str, index: usize, stream: &str, line: &str) {
    let progress_payload = line
        .strip_prefix("[YTGUI_PROG]")
        .or_else(|| line.strip_prefix("download:[YTGUI_PROG]"));
    if let Some(progress) = progress_payload {
        let mut parts = progress.split('|');
        let percent = parts
            .next()
            .unwrap_or_default()
            .trim()
            .trim_end_matches('%')
            .parse::<f32>()
            .ok();
        let speed = parts.next().unwrap_or_default().trim().into();
        let eta = parts.next().unwrap_or_default().trim().into();
        let total = parts.next().unwrap_or_default().trim().into();
        let _ = app.emit(
            "download-progress",
            ProgressEvent {
                job_id: job_id.into(),
                index,
                percent,
                speed,
                eta,
                total,
            },
        );
    } else {
        let _ = app.emit(
            "download-log",
            LogEvent {
                job_id: job_id.into(),
                index: Some(index),
                stream: stream.into(),
                line: line.into(),
            },
        );
    }
}

fn emit_task(app: &AppHandle, event: TaskEvent) {
    let _ = app.emit("download-task", event);
}

fn emit_finished(app: &AppHandle, event: FinishedEvent) {
    let _ = app.emit("job-finished", event);
}

fn run_capture(args: &[String]) -> Result<std::process::Output, String> {
    let mut command = Command::new(tool_path("yt-dlp.exe"));
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    prepend_path(&mut command);
    configure_windows(&mut command);
    command
        .output()
        .map_err(|error| format!("无法启动 yt-dlp.exe: {error}"))
}

fn kill_process_tree(pid: u32) {
    if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/F", "/T", "/PID", &pid.to_string()]);
        configure_windows(&mut command);
        let _ = command.output();
    } else {
        // A portable fallback for development on non-Windows hosts.
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .output();
    }
}

#[allow(dead_code)]
fn _child_is_send(_: &Child) {}
