use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// All values that are safe to restore into the form on the next launch.
/// Strings are intentionally used for enum-like fields so a future UI can add
/// a value without making an old config file impossible to read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub proxy_mode: String,
    pub proxy_scheme: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_username: String,
    pub proxy_password: String,
    pub output_dir: String,
    pub format_mode: String,
    pub video_quality: String,
    pub compat_mode: bool,
    pub subtitles: bool,
    pub audio_quality: String,
    pub embed_metadata: bool,
    pub allow_playlist: bool,
    pub cookies_file: String,
    pub browser: String,
    pub concurrent_fragments: u8,
    pub extra_args: String,
    pub update_channel: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            proxy_mode: "direct".into(),
            proxy_scheme: "http".into(),
            proxy_host: String::new(),
            proxy_port: String::new(),
            proxy_username: String::new(),
            proxy_password: String::new(),
            output_dir: default_output_dir().to_string_lossy().into_owned(),
            format_mode: "mp4".into(),
            video_quality: "best".into(),
            compat_mode: true,
            subtitles: false,
            audio_quality: "0".into(),
            embed_metadata: true,
            allow_playlist: false,
            cookies_file: String::new(),
            browser: "none".into(),
            concurrent_fragments: 1,
            extra_args: String::new(),
            update_channel: "stable".into(),
        }
    }
}

impl AppConfig {
    pub fn normalized(mut self) -> Self {
        self.proxy_mode = match self.proxy_mode.as_str() {
            "direct" | "system" | "custom" => self.proxy_mode,
            _ => "direct".into(),
        };
        self.proxy_scheme = match self.proxy_scheme.as_str() {
            "http" | "https" | "socks5" | "socks5h" => self.proxy_scheme,
            _ => "http".into(),
        };
        self.format_mode = if self.format_mode == "mp3" {
            "mp3".into()
        } else {
            "mp4".into()
        };
        self.video_quality = match self.video_quality.as_str() {
            "best" | "1080" | "720" | "480" => self.video_quality,
            _ => "best".into(),
        };
        self.audio_quality = match self.audio_quality.as_str() {
            "0" | "320K" | "192K" | "128K" => self.audio_quality,
            _ => "0".into(),
        };
        self.browser = match self.browser.as_str() {
            "none" | "firefox" | "edge" | "chrome" => self.browser,
            _ => "none".into(),
        };
        self.concurrent_fragments = match self.concurrent_fragments {
            4 | 8 => self.concurrent_fragments,
            _ => 1,
        };
        self.update_channel = if self.update_channel.eq_ignore_ascii_case("nightly") {
            "nightly".into()
        } else {
            "stable".into()
        };
        if self.output_dir.trim().is_empty() {
            self.output_dir = default_output_dir().to_string_lossy().into_owned();
        }
        self
    }
}

pub fn default_output_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|p| p.join("Downloads")))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn config_path() -> PathBuf {
    executable_dir().join("config.json")
}

pub fn executable_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn load_from_disk() -> AppConfig {
    let path = config_path();
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<AppConfig>(&raw)
            .map(AppConfig::normalized)
            .unwrap_or_default(),
        Err(_) => AppConfig::default(),
    }
}

/// Write through a sibling temporary file, then replace the old file. This
/// prevents a power loss while saving from leaving a half-written JSON file.
pub fn save_to_disk(config: &AppConfig) -> io::Result<()> {
    let config = config.clone().normalized();
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(&config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    fs::write(&temp, data)?;
    if path.exists() {
        fs::remove_file(&path)?;
    }
    fs::rename(temp, path)
}
