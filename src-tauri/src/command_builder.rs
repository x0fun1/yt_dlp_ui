use serde::{Deserialize, Serialize};
use std::path::Path;

const PROGRESS_TEMPLATE: &str =
    "download:[YTGUI_PROG]%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress._total_bytes_estimate_str)s";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadOptions {
    pub output_dir: String,
    pub format_mode: String,
    pub video_quality: String,
    pub compat_mode: bool,
    pub subtitles: bool,
    pub audio_quality: String,
    pub embed_metadata: bool,
    pub allow_playlist: bool,
    pub proxy_mode: String,
    pub proxy_scheme: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_username: String,
    pub proxy_password: String,
    pub cookies_file: String,
    pub browser: String,
    pub concurrent_fragments: u8,
    pub extra_args: String,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            output_dir: String::new(),
            format_mode: "mp4".into(),
            video_quality: "best".into(),
            compat_mode: true,
            subtitles: false,
            audio_quality: "0".into(),
            embed_metadata: true,
            allow_playlist: false,
            proxy_mode: "direct".into(),
            proxy_scheme: "http".into(),
            proxy_host: String::new(),
            proxy_port: String::new(),
            proxy_username: String::new(),
            proxy_password: String::new(),
            cookies_file: String::new(),
            browser: "none".into(),
            concurrent_fragments: 1,
            extra_args: String::new(),
        }
    }
}

pub fn build_download_args(options: &DownloadOptions, url: &str) -> Result<Vec<String>, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL 不能为空".into());
    }
    let mut args = vec![
        "--newline".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--progress-template".into(),
        PROGRESS_TEMPLATE.into(),
        "--windows-filenames".into(),
        "-o".into(),
        output_template(&options.output_dir),
    ];

    args.push(if options.allow_playlist {
        "--yes-playlist".into()
    } else {
        "--no-playlist".into()
    });
    append_proxy_args(&mut args, options)?;

    if options.format_mode.eq_ignore_ascii_case("mp3") {
        args.extend(["-x".into(), "--audio-format".into(), "mp3".into()]);
        let quality = match options.audio_quality.as_str() {
            "320K" | "192K" | "128K" => options.audio_quality.clone(),
            _ => "0".into(),
        };
        args.extend(["--audio-quality".into(), quality]);
        if options.embed_metadata {
            args.extend(["--embed-thumbnail".into(), "--add-metadata".into()]);
        }
    } else {
        if options.compat_mode {
            let selector = match options.video_quality.as_str() {
                "1080" | "720" | "480" => {
                    format!("res:{},vcodec:h264,acodec:m4a", options.video_quality)
                }
                _ => "vcodec:h264,res,acodec:m4a".into(),
            };
            args.extend(["-S".into(), selector]);
        } else {
            args.extend(["-f".into(), "bv*+ba/b".into()]);
        }
        args.extend(["--merge-output-format".into(), "mp4".into()]);
        if options.subtitles {
            args.extend([
                "--write-subs".into(),
                "--write-auto-subs".into(),
                "--sub-langs".into(),
                "zh-Hans,zh-Hant,en.*".into(),
                "--convert-subs".into(),
                "srt".into(),
            ]);
        }
    }

    if !options.cookies_file.trim().is_empty() {
        args.extend(["--cookies".into(), options.cookies_file.trim().into()]);
    } else if !options.browser.eq_ignore_ascii_case("none") {
        let browser = options.browser.to_ascii_lowercase();
        args.extend(["--cookies-from-browser".into(), browser]);
    }

    let fragments = match options.concurrent_fragments {
        4 | 8 => options.concurrent_fragments,
        _ => 1,
    };
    args.extend(["-N".into(), fragments.to_string()]);
    if !options.extra_args.trim().is_empty() {
        args.extend(split_extra_args(&options.extra_args)?);
    }
    args.push(url.into());
    Ok(args)
}

pub fn build_update_args(channel: &str, options: &DownloadOptions) -> Result<Vec<String>, String> {
    let channel = if channel.eq_ignore_ascii_case("nightly") {
        "nightly"
    } else {
        "stable"
    };
    let mut args = vec!["--update-to".into(), channel.into()];
    append_proxy_args(&mut args, options)?;
    Ok(args)
}

pub fn proxy_url(options: &DownloadOptions) -> Result<Option<String>, String> {
    match options.proxy_mode.as_str() {
        "system" => Ok(None),
        "direct" | "" => Ok(Some(String::new())),
        "custom" => {
            let host = options.proxy_host.trim();
            let port = options.proxy_port.trim();
            if host.is_empty() || port.is_empty() {
                return Err("自定义代理需要填写 Host 和 Port".into());
            }
            let port_number: u16 = port.parse().map_err(|_| "代理端口必须是 1-65535 的数字")?;
            if port_number == 0 {
                return Err("代理端口必须是 1-65535 的数字".into());
            }
            let scheme = match options.proxy_scheme.as_str() {
                "https" | "socks5" | "socks5h" => options.proxy_scheme.as_str(),
                _ => "http",
            };
            let mut auth = String::new();
            if !options.proxy_username.is_empty() {
                auth.push_str(&urlencoding::encode(&options.proxy_username));
                if !options.proxy_password.is_empty() {
                    auth.push(':');
                    auth.push_str(&urlencoding::encode(&options.proxy_password));
                }
                auth.push('@');
            }
            Ok(Some(format!(
                "{}://{}{}:{}",
                scheme, auth, host, port_number
            )))
        }
        _ => Err("未知的代理模式".into()),
    }
}

fn append_proxy_args(args: &mut Vec<String>, options: &DownloadOptions) -> Result<(), String> {
    if let Some(proxy) = proxy_url(options)? {
        args.extend(["--proxy".into(), proxy]);
    }
    Ok(())
}

fn output_template(output_dir: &str) -> String {
    let base = if output_dir.trim().is_empty() {
        "."
    } else {
        output_dir.trim()
    };
    Path::new(base)
        .join("%(title)s [%(id)s].%(ext)s")
        .to_string_lossy()
        .into_owned()
}

/// Split an advanced argument field without invoking a shell. Double and
/// single quotes group whitespace; a backslash escapes the following byte.
pub fn split_extra_args(input: &str) -> Result<Vec<String>, String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut started = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            started = true;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            started = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            started = true;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                started = true;
            }
            c if c.is_whitespace() => {
                if started {
                    result.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            _ => {
                current.push(ch);
                started = true;
            }
        }
    }
    if escaped {
        return Err("额外参数末尾有未完成的转义符".into());
    }
    if quote.is_some() {
        return Err("额外参数包含未闭合的引号".into());
    }
    if started {
        result.push(current);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> DownloadOptions {
        DownloadOptions {
            output_dir: r"C:\Downloads".into(),
            ..Default::default()
        }
    }

    #[test]
    fn builds_compatible_1080p_mp4_args() {
        let mut opts = options();
        opts.video_quality = "1080".into();
        let args = build_download_args(&opts, "https://example.com/v?id=1").unwrap();
        assert!(args
            .windows(2)
            .any(|w| w == ["-S", "res:1080,vcodec:h264,acodec:m4a"]));
        assert!(args.contains(&"--no-playlist".into()));
        assert!(args.contains(&"--proxy".into()));
        assert!(args.contains(&String::new()));
        assert_eq!(args.last().unwrap(), "https://example.com/v?id=1");
    }

    #[test]
    fn builds_mp3_and_extra_arguments() {
        let mut opts = options();
        opts.format_mode = "mp3".into();
        opts.audio_quality = "320K".into();
        opts.embed_metadata = false;
        opts.extra_args = "--limit-rate \"2M\" --retries 4".into();
        let args = build_download_args(&opts, "https://example.com/a").unwrap();
        assert!(args.windows(2).any(|w| w == ["--audio-quality", "320K"]));
        assert!(args.windows(2).any(|w| w == ["--limit-rate", "2M"]));
        assert!(!args.contains(&"--embed-thumbnail".into()));
    }

    #[test]
    fn rejects_unclosed_quotes() {
        assert!(split_extra_args("--foo \"bar").is_err());
    }

    #[test]
    fn encodes_proxy_credentials() {
        let mut opts = options();
        opts.proxy_mode = "custom".into();
        opts.proxy_host = "127.0.0.1".into();
        opts.proxy_port = "1080".into();
        opts.proxy_scheme = "socks5h".into();
        opts.proxy_username = "a user".into();
        opts.proxy_password = "p@ss".into();
        let proxy = proxy_url(&opts).unwrap().unwrap();
        let expected_user = urlencoding::encode("a user");
        let expected_password = urlencoding::encode("p@ss");
        assert_eq!(
            proxy,
            format!(
                "socks5h://{}:{}@127.0.0.1:1080",
                expected_user, expected_password
            )
        );
    }
}
