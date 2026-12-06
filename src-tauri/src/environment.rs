use crate::config::executable_dir;
use serde::Serialize;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize)]
pub struct EnvironmentStatus {
    pub yt_dlp_version: Option<String>,
    pub ffmpeg: bool,
    pub ffprobe: bool,
    pub deno: bool,
    pub bin_dir: String,
}

pub fn bin_dir() -> PathBuf {
    executable_dir().join("bin")
}

/// During development the repository may contain yt-dlp.exe beside the
/// project instead of inside bin/. Packaged builds always prefer bin/.
pub fn tool_path(name: &str) -> PathBuf {
    let bin_path = bin_dir().join(name);
    if bin_path.is_file() {
        return bin_path;
    }
    let sibling = executable_dir().join(name);
    if sibling.is_file() {
        return sibling;
    }
    // `tauri dev` runs the Rust binary from target/debug while the checked
    // out portable files live in the repository root. Keep this fallback
    // development-only path after the executable-relative locations.
    if let Ok(cwd) = std::env::current_dir() {
        let cwd_bin = cwd.join("bin").join(name);
        if cwd_bin.is_file() {
            return cwd_bin;
        }
        let cwd_sibling = cwd.join(name);
        if cwd_sibling.is_file() {
            return cwd_sibling;
        }
    }
    bin_path
}

pub fn detect() -> EnvironmentStatus {
    let version = run_version().ok().filter(|v| !v.is_empty());
    EnvironmentStatus {
        yt_dlp_version: version,
        ffmpeg: tool_path("ffmpeg.exe").is_file(),
        ffprobe: tool_path("ffprobe.exe").is_file(),
        deno: tool_path("deno.exe").is_file(),
        bin_dir: bin_dir().to_string_lossy().into_owned(),
    }
}

fn run_version() -> io::Result<String> {
    let path = tool_path("yt-dlp.exe");
    let mut cmd = Command::new(path);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_windows(&mut cmd);
    prepend_path(&mut cmd);
    let mut child = cmd.spawn()?;
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_string(&mut output)?;
    }
    let _ = child.wait();
    Ok(output.trim().to_string())
}

pub fn prepend_path(cmd: &mut Command) {
    let bin = bin_dir();
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = std::env::split_paths(&existing).collect::<Vec<_>>();
    paths.insert(0, bin);
    if let Ok(cwd) = std::env::current_dir() {
        let cwd_bin = cwd.join("bin");
        if !paths.iter().any(|path| path == &cwd_bin) {
            paths.insert(0, cwd_bin);
        }
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        cmd.env("PATH", joined);
    }
    cmd.env("PYTHONIOENCODING", "utf-8");
}

pub fn configure_windows(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
}
