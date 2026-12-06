# yt-dlp GUI

一个面向 Windows 10/11 x64 的 Tauri v2 便携式 `yt-dlp.exe` 图形客户端。复制网页链接即可下载 MP4 或 MP3，下载、更新、代理和 Cookies 都通过参数数组传递给本地 `yt-dlp.exe`，不经过 Shell。

## 架构与模块职责

```text
yt-ui/
├─ bin/                         # 便携分发依赖（yt-dlp/ffmpeg/ffprobe/deno）
├─ src/
│  ├─ index.html                # 单屏 UI 结构
│  ├─ styles.css                # 极简浅色主题、响应式布局
│  └─ main.ts                   # 表单状态、队列、Tauri 事件、配置防抖
├─ src-tauri/
│  ├─ src/config.rs             # config.json 路径、默认值、原子写入、损坏回退
│  ├─ src/dependencies.rs       # GitHub Releases 元数据、下载、校验、ZIP 解包与安装
│  ├─ src/environment.rs        # bin 探测、版本号、PATH 注入、无窗口进程标志
│  ├─ src/command_builder.rs    # MP4/MP3/代理/Cookies/字幕参数数组与安全拆分
│  ├─ src/process.rs            # 队列执行、UTF-8 实时输出、进度解析、更新、taskkill
│  ├─ src/lib.rs                # Tauri command 边界与插件初始化
│  ├─ src/main.rs               # Windows 入口
│  ├─ capabilities/default.json # Tauri v2 权限
│  └─ tauri.conf.json           # 窗口、打包资源与构建命令
├─ package.json
├─ tsconfig.json
└─ README.md
```

数据流为：前端读取表单 → `DownloadRequest` → `command_builder` 生成 `Vec<String>` → `process` 启动无窗口子进程 → 按行解析 `[YTGUI_PROG]` → Tauri 事件更新进度与日志。下载取消会设置取消标志，并执行 `taskkill /F /T /PID` 清理 `yt-dlp.exe` 及其派生的 `ffmpeg.exe`。

模块边界保持单向依赖：

| 模块 | 职责 |
| --- | --- |
| `config` | 计算可执行文件旁的配置路径，提供默认值、字段归一化、损坏回退和临时文件替换写入 |
| `environment` | 解析 `bin/` 工具路径，探测版本/依赖，设置 `PATH` 与 `PYTHONIOENCODING`，集中封装 `CREATE_NO_WINDOW` |
| `dependencies` | 从 GitHub Releases 获取 Windows x64 资产，按代理下载，校验 Release digest，安全解包并原子替换工具 |
| `command_builder` | 将 UI 状态映射为参数数组，包含代理 URL、画质/音质、Cookies、字幕、并发和无 Shell 的额外参数拆分 |
| `process` | 管理下载队列与更新任务，异步读 stdout/stderr，解析结构化进度，发送 Tauri 事件并清理 Windows 进程树 |
| `lib` / `main` | 暴露最小 Tauri command API、注册权限和运行时状态 |
| `main.ts` | 只处理界面状态与事件展示，配置变化防抖调用 `save_config`，不拼接或执行任何命令 |

## 便携目录

构建后将下列文件放到最终可执行文件同级的 `bin/` 目录：

| 文件 | 用途 | 官方下载 |
| --- | --- | --- |
| `yt-dlp.exe` | 下载与更新 | [yt-dlp Releases](https://github.com/yt-dlp/yt-dlp/releases/latest) |
| `ffmpeg.exe` | 合并视频、转码 MP3 | [FFmpeg Windows builds](https://www.gyan.dev/ffmpeg/builds/) |
| `ffprobe.exe` | 环境探测与媒体信息 | 与 FFmpeg 同一压缩包 |
| `deno.exe` | yt-dlp JavaScript runtime（可选） | [Deno Releases](https://github.com/denoland/deno/releases/latest) |

`config.json` 会在应用启动后写在可执行文件同级目录。首次运行若不存在，会使用系统 Downloads 目录和直连模式；JSON 损坏时会安全回退到默认值。开发目录中如果 `bin/yt-dlp.exe` 不存在，程序也会兼容读取项目根目录的 `yt-dlp.exe`，便于快速测试。

应用内的“依赖管理”面板提供 GitHub Releases 下载：

- Stable yt-dlp：`yt-dlp/yt-dlp` 的 latest release；Nightly：官方 `yt-dlp/yt-dlp-nightly-builds` latest release。
- ffmpeg 和 ffprobe：`BtbN/FFmpeg-Builds` 的 `ffmpeg-master-latest-win64-gpl.zip`，只提取其中的 `ffmpeg.exe` 与 `ffprobe.exe`。
- deno：`denoland/deno` 的 `deno-x86_64-pc-windows-msvc.zip`。

下载会使用当前代理设置，显示实时字节进度。文件先保存为带随机任务 ID 的临时文件，GitHub 资产提供 SHA-256 digest 时执行校验，ZIP 解包限制在目标文件名并通过路径安全检查，成功后才替换 `bin/` 中的文件。

## Windows 本地构建

需要 Node.js 20+、Rust stable、Visual Studio 2022 Build Tools（Desktop development with C++）和 WebView2 Runtime。

```powershell
npm install
npm run build
npm run tauri build
```

开发运行：

```powershell
npm run tauri dev
```

生成绿色便携目录（会运行一次 release 构建，并复制现有 `bin/` 文件）：

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-portable.ps1
```

脚本默认输出 `portable\yt-dlp-gui.exe` 与 `portable\bin\`，也可以通过 `-Output D:\somewhere\yt-gui` 指定目录。

## GitHub Actions 便携包

`.github/workflows/build-windows-portable.yml` 会在推送到 `main`、推送 `v*` 标签或手动运行时执行 Windows x64 构建。工作流会安装 Node.js/Rust、运行 `npm ci`，构建 Tauri release，并从 GitHub Releases 下载 Stable yt-dlp、ffmpeg、ffprobe 和 deno，最终生成：

```text
yt-dlp-gui-portable-win-x64.zip
├─ yt-dlp-gui.exe
├─ README.md
└─ bin/
   ├─ yt-dlp.exe
   ├─ ffmpeg.exe
   ├─ ffprobe.exe
   └─ deno.exe
```

每次运行都会上传名为 `yt-dlp-gui-portable-win-x64` 的 Actions artifact。推送 `v1.0.0` 这样的标签时，工作流会同时把 ZIP 附加到对应的 GitHub Release。便携目录中的 `config.json` 会在首次启动时自动创建。

安装器和绿色版文件位于 `src-tauri/target/release/bundle/`。便携版只需复制生成的可执行文件，并补齐上面的 `bin/` 文件；也可以直接把仓库根目录的 `bin/` 与 `config.json` 放在可执行文件旁边。

## 已实现的参数映射

- MP4：兼容模式使用 `-S vcodec:h264,res,acodec:m4a`（指定分辨率时改用 `res:1080/720/480`），原生模式使用 `-f bv*+ba/b`，并固定 `--merge-output-format mp4`。
- MP3：`-x --audio-format mp3 --audio-quality 0|320K|192K|128K`，可追加 `--embed-thumbnail --add-metadata`。
- 字幕：`--write-subs --write-auto-subs --sub-langs zh-Hans,zh-Hant,en.* --convert-subs srt`。
- 每次下载都带 `--newline --encoding utf-8 --progress-template ...`、`--windows-filenames`、`-o "%(title)s [%(id)s].%(ext)s"`、`--no-playlist`（或勾选后的 `--yes-playlist`）。
- 直连会显式传递 `--proxy ""`，系统代理模式省略该参数，自定义代理支持 HTTP/HTTPS/SOCKS5/SOCKS5h 与鉴权。
- 更新执行 `--update-to stable|nightly`，自定义代理会被同时传入更新命令。

## 验证

参数构造器包含单元测试，覆盖画质、MP3、字幕/元数据、代理鉴权、额外参数安全拆分和错误引号。运行：

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
npm run build
```

所有子进程使用 `Command::args([...])`，Windows 下设置 `CREATE_NO_WINDOW (0x08000000)`，并优先将同级 `bin/` 注入 `PATH`。日志面板只展示子进程输出，额外参数不会经过 `cmd /c` 或其他 Shell。
