use crate::command_builder::{proxy_url, DownloadOptions};
use crate::environment::bin_dir;
use crate::process::RuntimeState;
use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::Proxy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;
use zip::ZipArchive;

const YTDLP_REPOSITORY: &str = "https://api.github.com/repos/yt-dlp/yt-dlp";
const YTDLP_NIGHTLY_REPOSITORY: &str = "https://api.github.com/repos/yt-dlp/yt-dlp-nightly-builds";
const FFMPEG_REPOSITORY: &str = "https://api.github.com/repos/BtbN/FFmpeg-Builds";
const DENO_REPOSITORY: &str = "https://api.github.com/repos/denoland/deno";

#[derive(Debug, Clone, Serialize)]
pub struct DependencyStatus {
    pub yt_dlp: bool,
    pub ffmpeg: bool,
    pub ffprobe: bool,
    pub deno: bool,
    pub bin_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyRequest {
    pub targets: Vec<String>,
    pub channel: String,
    pub options: DownloadOptions,
}

#[derive(Debug, Clone, Serialize)]
struct DependencyProgress {
    job_id: String,
    target: String,
    phase: String,
    downloaded: u64,
    total: Option<u64>,
    percent: Option<f32>,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
struct DependencyLog {
    job_id: String,
    target: String,
    line: String,
    level: String,
}

#[derive(Debug, Clone, Serialize)]
struct DependencyFinished {
    job_id: String,
    ok: bool,
    cancelled: bool,
    message: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug)]
enum DependencyError {
    Cancelled,
    Message(String),
}

impl DependencyError {
    fn message(value: impl Into<String>) -> Self {
        Self::Message(value.into())
    }
}

impl From<reqwest::Error> for DependencyError {
    fn from(error: reqwest::Error) -> Self {
        Self::Message(error.to_string())
    }
}

impl From<io::Error> for DependencyError {
    fn from(error: io::Error) -> Self {
        Self::Message(error.to_string())
    }
}

impl From<zip::result::ZipError> for DependencyError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Message(error.to_string())
    }
}

pub fn status() -> DependencyStatus {
    DependencyStatus {
        // Dependency management reports the portable bin/ directory itself.
        // The environment probe still has a development fallback for a
        // repository-root yt-dlp.exe.
        yt_dlp: bin_dir().join("yt-dlp.exe").is_file(),
        ffmpeg: bin_dir().join("ffmpeg.exe").is_file(),
        ffprobe: bin_dir().join("ffprobe.exe").is_file(),
        deno: bin_dir().join("deno.exe").is_file(),
        bin_dir: bin_dir().to_string_lossy().into_owned(),
    }
}

pub fn start_download(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    request: DependencyRequest,
) -> Result<String, String> {
    let targets = normalize_targets(&request.targets)?;
    let job_id = format!("dependencies-{}", Uuid::new_v4());
    let cancel = Arc::new(AtomicBool::new(false));
    state.inner().register_job(job_id.clone(), cancel.clone());
    let runtime = state.inner().clone();
    let thread_job_id = job_id.clone();
    thread::spawn(move || run_downloads(app, runtime, thread_job_id, targets, request, cancel));
    Ok(job_id)
}

pub fn cancel_download(state: State<'_, RuntimeState>, job_id: String) -> Result<(), String> {
    state.inner().cancel_job(&job_id)
}

fn normalize_targets(targets: &[String]) -> Result<Vec<String>, String> {
    let mut result = Vec::new();
    for target in targets {
        let target = target.trim().to_ascii_lowercase();
        let expanded = if target == "all" {
            vec!["yt-dlp", "ffmpeg", "deno"]
        } else if ["yt-dlp", "ffmpeg", "deno"].contains(&target.as_str()) {
            vec![target.as_str()]
        } else {
            return Err(format!("不支持的依赖类型：{target}"));
        };
        for item in expanded {
            if !result.iter().any(|current| current == item) {
                result.push(item.to_string());
            }
        }
    }
    if result.is_empty() {
        return Err("请选择至少一个依赖".into());
    }
    Ok(result)
}

fn run_downloads(
    app: AppHandle,
    runtime: RuntimeState,
    job_id: String,
    targets: Vec<String>,
    request: DependencyRequest,
    cancel: Arc<AtomicBool>,
) {
    let client = match build_client(&request.options) {
        Ok(client) => client,
        Err(error) => {
            emit_finished(
                &app,
                DependencyFinished {
                    job_id: job_id.clone(),
                    ok: false,
                    cancelled: false,
                    message: error,
                },
            );
            runtime.remove_job(&job_id);
            return;
        }
    };
    let mut all_ok = true;
    let mut message = String::from("依赖下载完成");
    for target in targets {
        if cancel.load(Ordering::SeqCst) {
            message = "已取消".into();
            break;
        }
        emit_progress(
            &app,
            &job_id,
            &target,
            "starting",
            0,
            None,
            None,
            "正在读取 GitHub Release…",
        );
        let result = match target.as_str() {
            "yt-dlp" => install_yt_dlp(&client, &app, &job_id, &request.channel, &cancel),
            "ffmpeg" => install_ffmpeg(&client, &app, &job_id, &cancel),
            "deno" => install_deno(&client, &app, &job_id, &cancel),
            _ => Err(DependencyError::message("未知依赖")),
        };
        match result {
            Ok(()) => {
                emit_progress(
                    &app,
                    &job_id,
                    &target,
                    "completed",
                    1,
                    Some(1),
                    Some(100.0),
                    "安装完成",
                );
            }
            Err(DependencyError::Cancelled) => {
                message = "已取消".into();
                break;
            }
            Err(DependencyError::Message(error)) => {
                all_ok = false;
                message = error.clone();
                emit_log(&app, &job_id, &target, &error, "error");
                emit_progress(&app, &job_id, &target, "error", 0, None, None, &error);
            }
        }
    }
    let cancelled = cancel.load(Ordering::SeqCst);
    runtime.remove_job(&job_id);
    emit_finished(
        &app,
        DependencyFinished {
            job_id,
            ok: all_ok && !cancelled,
            cancelled,
            message,
        },
    );
}

fn build_client(options: &DownloadOptions) -> Result<Client, String> {
    let mut builder = Client::builder()
        .user_agent("yt-dlp-gui/0.1.0")
        .timeout(Duration::from_secs(1800))
        .connect_timeout(Duration::from_secs(20));
    match proxy_url(options).map_err(|error| error.to_string())? {
        Some(proxy) if !proxy.is_empty() => {
            builder = builder.proxy(Proxy::all(proxy).map_err(|error| error.to_string())?);
        }
        Some(_) => {
            // Direct mode must not inherit HTTP(S)_PROXY from the host.
            builder = builder.no_proxy();
        }
        None => {}
    }
    builder
        .build()
        .map_err(|error| format!("创建网络客户端失败：{error}"))
}

fn install_yt_dlp(
    client: &Client,
    app: &AppHandle,
    job_id: &str,
    channel: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<(), DependencyError> {
    let release_url = if channel.eq_ignore_ascii_case("nightly") {
        format!("{YTDLP_NIGHTLY_REPOSITORY}/releases/latest")
    } else {
        format!("{YTDLP_REPOSITORY}/releases/latest")
    };
    let release = fetch_release(client, &release_url)?;
    emit_log(
        app,
        job_id,
        "yt-dlp",
        &format!("GitHub Release {}", release.tag_name),
        "info",
    );
    let asset = find_asset(&release, |name| name.eq_ignore_ascii_case("yt-dlp.exe"))?;
    let temp = temporary_path("yt-dlp.exe", job_id);
    download_asset(client, app, job_id, "yt-dlp", asset, &temp, cancel)?;
    let result = replace_file(&temp, &bin_dir().join("yt-dlp.exe"));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn install_ffmpeg(
    client: &Client,
    app: &AppHandle,
    job_id: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<(), DependencyError> {
    let release = fetch_release(client, &format!("{FFMPEG_REPOSITORY}/releases/latest"))?;
    emit_log(
        app,
        job_id,
        "ffmpeg",
        &format!("GitHub Release {}", release.tag_name),
        "info",
    );
    let asset = find_asset(&release, |name| {
        name.eq_ignore_ascii_case("ffmpeg-master-latest-win64-gpl.zip")
            || (name.to_ascii_lowercase().contains("win64-gpl")
                && name.to_ascii_lowercase().ends_with(".zip")
                && !name.to_ascii_lowercase().contains("shared"))
    })?;
    let temp = temporary_path("ffmpeg.zip", job_id);
    download_asset(client, app, job_id, "ffmpeg", asset, &temp, cancel)?;
    let result = extract_zip_tools(&temp, &bin_dir(), &["ffmpeg.exe", "ffprobe.exe"], cancel);
    let _ = fs::remove_file(temp);
    result
}

fn install_deno(
    client: &Client,
    app: &AppHandle,
    job_id: &str,
    cancel: &Arc<AtomicBool>,
) -> Result<(), DependencyError> {
    let release = fetch_release(client, &format!("{DENO_REPOSITORY}/releases/latest"))?;
    emit_log(
        app,
        job_id,
        "deno",
        &format!("GitHub Release {}", release.tag_name),
        "info",
    );
    let asset = find_asset(&release, |name| {
        let lower = name.to_ascii_lowercase();
        lower.ends_with("x86_64-pc-windows-msvc.zip") || lower == "deno-x86_64-pc-windows-msvc.zip"
    })?;
    let temp = temporary_path("deno.zip", job_id);
    download_asset(client, app, job_id, "deno", asset, &temp, cancel)?;
    let result = extract_zip_tools(&temp, &bin_dir(), &["deno.exe"], cancel);
    let _ = fs::remove_file(temp);
    result
}

fn fetch_release(client: &Client, url: &str) -> Result<GithubRelease, DependencyError> {
    let response = client
        .get(url)
        .header(ACCEPT, "application/vnd.github+json")
        .header(USER_AGENT, "yt-dlp-gui/0.1.0")
        .send()?
        .error_for_status()?;
    response
        .json::<GithubRelease>()
        .map_err(DependencyError::from)
}

fn find_asset(
    release: &GithubRelease,
    predicate: impl Fn(&str) -> bool,
) -> Result<&GithubAsset, DependencyError> {
    release
        .assets
        .iter()
        .find(|asset| predicate(&asset.name))
        .ok_or_else(|| {
            DependencyError::message(format!(
                "Release {} 中没有匹配的 Windows x64 文件",
                release.tag_name
            ))
        })
}

fn download_asset(
    client: &Client,
    app: &AppHandle,
    job_id: &str,
    target: &str,
    asset: &GithubAsset,
    destination: &Path,
    cancel: &Arc<AtomicBool>,
) -> Result<(), DependencyError> {
    emit_log(
        app,
        job_id,
        target,
        &format!("开始下载 {}（约 {}）", asset.name, format_bytes(asset.size)),
        "info",
    );
    let response = client
        .get(&asset.browser_download_url)
        .header(ACCEPT, "application/octet-stream")
        .header(USER_AGENT, "yt-dlp-gui/0.1.0")
        .send()?
        .error_for_status()?;
    let result = stream_to_file(response, app, job_id, target, asset, destination, cancel);
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

fn stream_to_file(
    mut response: Response,
    app: &AppHandle,
    job_id: &str,
    target: &str,
    asset: &GithubAsset,
    destination: &Path,
    cancel: &Arc<AtomicBool>,
) -> Result<(), DependencyError> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(destination)?;
    let mut hasher = Sha256::new();
    let total = response
        .content_length()
        .or(Some(asset.size))
        .filter(|size| *size > 0);
    let mut downloaded = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = fs::remove_file(destination);
            return Err(DependencyError::Cancelled);
        }
        let count = response.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        hasher.update(&buffer[..count]);
        downloaded += count as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            let percent = total.map(|size| (downloaded as f32 / size as f32) * 100.0);
            emit_progress(
                app,
                job_id,
                target,
                "downloading",
                downloaded,
                total,
                percent,
                &format!(
                    "{} / {}",
                    format_bytes(downloaded),
                    total.map_or_else(|| "未知".into(), format_bytes)
                ),
            );
            last_emit = Instant::now();
        }
    }
    file.flush()?;
    if let Some(expected) = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
    {
        let actual = hex_digest(hasher.finalize().as_slice());
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(destination);
            return Err(DependencyError::message(format!(
                "SHA-256 校验失败：期望 {expected}，实际 {actual}"
            )));
        }
    }
    emit_progress(
        app,
        job_id,
        target,
        "downloaded",
        downloaded,
        total,
        Some(100.0),
        "下载完成，正在安装…",
    );
    Ok(())
}

fn extract_zip_tools(
    archive_path: &Path,
    output_dir: &Path,
    names: &[&str],
    cancel: &Arc<AtomicBool>,
) -> Result<(), DependencyError> {
    fs::create_dir_all(output_dir)?;
    let archive = File::open(archive_path)?;
    let mut zip = ZipArchive::new(archive)?;
    let mut found = Vec::new();
    for index in 0..zip.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err(DependencyError::Cancelled);
        }
        let mut entry = zip.by_index(index)?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let Some(file_name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let Some(target_name) = names
            .iter()
            .find(|name| file_name.eq_ignore_ascii_case(name))
        else {
            continue;
        };
        let temp = output_dir.join(format!("{target_name}.extract.part"));
        let mut file = File::create(&temp)?;
        io::copy(&mut entry, &mut file)?;
        file.flush()?;
        replace_file(&temp, &output_dir.join(target_name))?;
        found.push(*target_name);
    }
    let missing = names
        .iter()
        .filter(|name| !found.iter().any(|item| item.eq_ignore_ascii_case(name)))
        .copied()
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(DependencyError::message(format!(
            "压缩包缺少：{}",
            missing.join(", ")
        )))
    }
}

fn replace_file(source: &Path, destination: &Path) -> Result<(), DependencyError> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    if destination.exists() {
        fs::remove_file(destination)?;
    }
    fs::rename(source, destination)?;
    Ok(())
}

fn temporary_path(name: &str, job_id: &str) -> PathBuf {
    bin_dir().join(format!(".{name}.{job_id}.part"))
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    app: &AppHandle,
    job_id: &str,
    target: &str,
    phase: &str,
    downloaded: u64,
    total: Option<u64>,
    percent: Option<f32>,
    message: &str,
) {
    let _ = app.emit(
        "dependency-progress",
        DependencyProgress {
            job_id: job_id.into(),
            target: target.into(),
            phase: phase.into(),
            downloaded,
            total,
            percent,
            message: message.into(),
        },
    );
}

fn emit_log(app: &AppHandle, job_id: &str, target: &str, line: &str, level: &str) {
    let _ = app.emit(
        "dependency-log",
        DependencyLog {
            job_id: job_id.into(),
            target: target.into(),
            line: line.into(),
            level: level.into(),
        },
    );
}

fn emit_finished(app: &AppHandle, event: DependencyFinished) {
    let _ = app.emit("dependency-finished", event);
}

fn format_bytes(value: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = value as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", value, UNITS[unit])
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_all_and_deduplicates_targets() {
        let targets = normalize_targets(&["all".into(), "ffmpeg".into()]).unwrap();
        assert_eq!(targets, vec!["yt-dlp", "ffmpeg", "deno"]);
    }

    #[test]
    fn rejects_unknown_target() {
        assert!(normalize_targets(&["vlc".into()]).is_err());
    }

    #[test]
    fn formats_download_sizes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    }
}
