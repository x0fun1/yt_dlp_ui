import "./styles.css";

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";

type FormatMode = "mp4" | "mp3";
type ProxyMode = "direct" | "system" | "custom";

interface AppConfig {
  proxy_mode: ProxyMode;
  proxy_scheme: string;
  proxy_host: string;
  proxy_port: string;
  proxy_username: string;
  proxy_password: string;
  output_dir: string;
  format_mode: FormatMode;
  video_quality: string;
  compat_mode: boolean;
  subtitles: boolean;
  audio_quality: string;
  embed_metadata: boolean;
  allow_playlist: boolean;
  cookies_file: string;
  browser: string;
  concurrent_fragments: number;
  extra_args: string;
  update_channel: string;
}

interface EnvironmentStatus {
  yt_dlp_version: string | null;
  ffmpeg: boolean;
  ffprobe: boolean;
  deno: boolean;
  bin_dir: string;
}

interface DependencyStatus {
  yt_dlp: boolean;
  ffmpeg: boolean;
  ffprobe: boolean;
  deno: boolean;
  bin_dir: string;
}

interface DependencyProgress {
  job_id: string;
  target: string;
  phase: string;
  downloaded: number;
  total: number | null;
  percent: number | null;
  message: string;
}

interface DependencyLog {
  job_id: string;
  target: string;
  line: string;
  level: string;
}

interface DependencyFinished {
  job_id: string;
  ok: boolean;
  cancelled: boolean;
  message: string;
}

interface DownloadOptions extends AppConfig {
  format_mode: FormatMode;
}

interface QueueItem {
  url: string;
  status: "pending" | "running" | "completed" | "error" | "cancelled";
  message?: string;
}

interface TaskEvent {
  job_id: string;
  index: number;
  url: string;
  status: string;
  message?: string;
}

interface ProgressEvent {
  job_id: string;
  index: number;
  percent: number | null;
  speed: string;
  eta: string;
  total: string;
}

interface LogEvent {
  job_id: string;
  index?: number;
  stream: string;
  line: string;
}

interface FinishedEvent {
  job_id: string;
  ok: boolean;
  cancelled: boolean;
  message: string;
}

interface ProxyTestResult {
  ok: boolean;
  latency_ms: number;
  message: string;
}

const $ = <T extends HTMLElement>(id: string): T => {
  const element = document.getElementById(id);
  if (!element) throw new Error(`缺少界面元素 #${id}`);
  return element as T;
};

const valueOf = (id: string): string =>
  ($(id) as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement).value;
const valueElement = (id: string): HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement =>
  $(id) as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;

const urlInput = $<HTMLTextAreaElement>("url-input");
const queueCount = $("queue-count");
const queueList = $<HTMLUListElement>("queue-list");
const statusMessage = $("status-message");
const activeTaskLabel = $("active-task-label");
const progressBar = $("progress-bar");
const progressPercent = $("progress-percent");
const progressSpeed = $("progress-speed");
const progressEta = $("progress-eta");
const logOutput = $("log-output");
const logCount = $("log-count");
const cancelButton = $<HTMLButtonElement>("cancel-button");
const downloadButton = $<HTMLButtonElement>("start-download-button");
const pasteStartButton = $<HTMLButtonElement>("paste-start-button");
const updateButton = $<HTMLButtonElement>("update-button");

let config: AppConfig;
let queue: QueueItem[] = [];
let activeJobId: string | null = null;
let updateJobId: string | null = null;
let dependencyJobId: string | null = null;
let saveTimer: number | undefined;
let lineCount = 0;

function setDownloadButtonsDisabled(disabled: boolean): void {
  downloadButton.disabled = disabled;
  pasteStartButton.disabled = disabled;
}

function defaultConfig(): AppConfig {
  return {
    proxy_mode: "direct",
    proxy_scheme: "http",
    proxy_host: "",
    proxy_port: "",
    proxy_username: "",
    proxy_password: "",
    output_dir: "",
    format_mode: "mp4",
    video_quality: "best",
    compat_mode: true,
    subtitles: false,
    audio_quality: "0",
    embed_metadata: true,
    allow_playlist: false,
    cookies_file: "",
    browser: "none",
    concurrent_fragments: 1,
    extra_args: "",
    update_channel: "stable"
  };
}

function setStatus(message: string): void {
  statusMessage.textContent = message;
}

function normaliseUrls(): string[] {
  return urlInput.value
    .split(/\r?\n/)
    .map((url) => url.trim())
    .filter(Boolean);
}

function readForm(): AppConfig {
  const proxyMode = document.querySelector<HTMLInputElement>('input[name="proxy-mode"]:checked')?.value ?? "direct";
  const formatMode = document.querySelector<HTMLButtonElement>(".segment.active")?.dataset.mode === "mp3" ? "mp3" : "mp4";
  return {
    proxy_mode: proxyMode as ProxyMode,
    proxy_scheme: valueOf("proxy-scheme"),
    proxy_host: valueOf("proxy-host").trim(),
    proxy_port: valueOf("proxy-port").trim(),
    proxy_username: valueOf("proxy-username"),
    proxy_password: valueOf("proxy-password"),
    output_dir: valueOf("output-dir").trim(),
    format_mode: formatMode,
    video_quality: valueOf("video-quality"),
    compat_mode: $<HTMLInputElement>("compat-mode").checked,
    subtitles: $<HTMLInputElement>("subtitles").checked,
    audio_quality: valueOf("audio-quality"),
    embed_metadata: $<HTMLInputElement>("embed-metadata").checked,
    allow_playlist: $<HTMLInputElement>("allow-playlist").checked,
    cookies_file: valueOf("cookies-file").trim(),
    browser: valueOf("browser-source"),
    concurrent_fragments: Number(valueOf("concurrent-fragments")),
    extra_args: valueOf("extra-args"),
    update_channel: $<HTMLSelectElement>("update-channel").value
  };
}

function readDownloadOptions(): DownloadOptions {
  return readForm();
}

function scheduleSave(): void {
  config = readForm();
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(async () => {
    try {
      await invoke("save_config", { value: config });
    } catch (error) {
      appendLog(`保存配置失败：${String(error)}`, "stderr");
    }
  }, 450);
}

function applyConfig(value: AppConfig): void {
  config = { ...defaultConfig(), ...value };
  urlInput.value = "";
  valueElement("output-dir").value = config.output_dir;
  valueElement("video-quality").value = config.video_quality;
  valueElement("audio-quality").value = config.audio_quality;
  $<HTMLInputElement>("compat-mode").checked = config.compat_mode;
  $<HTMLInputElement>("subtitles").checked = config.subtitles;
  $<HTMLInputElement>("embed-metadata").checked = config.embed_metadata;
  $<HTMLInputElement>("allow-playlist").checked = config.allow_playlist;
  valueElement("proxy-scheme").value = config.proxy_scheme;
  valueElement("proxy-host").value = config.proxy_host;
  valueElement("proxy-port").value = config.proxy_port;
  valueElement("proxy-username").value = config.proxy_username;
  valueElement("proxy-password").value = config.proxy_password;
  valueElement("cookies-file").value = config.cookies_file;
  valueElement("browser-source").value = config.browser;
  valueElement("concurrent-fragments").value = String(config.concurrent_fragments);
  valueElement("extra-args").value = config.extra_args;
  valueElement("update-channel").value = config.update_channel;
  document.querySelectorAll<HTMLInputElement>('input[name="proxy-mode"]').forEach((input) => {
    input.checked = input.value === config.proxy_mode;
  });
  document.querySelectorAll<HTMLButtonElement>(".segment").forEach((button) => {
    button.classList.toggle("active", button.dataset.mode === config.format_mode);
  });
  updateFormatVisibility();
  updateProxyVisibility();
  updateOutputLabel();
}

function updateOutputLabel(): void {
  const path = valueOf("output-dir").trim();
  $("output-dir-label").textContent = path || "系统 Downloads 目录";
}

function updateFormatVisibility(): void {
  const mode = document.querySelector<HTMLButtonElement>(".segment.active")?.dataset.mode;
  $("mp4-options").classList.toggle("hidden", mode !== "mp4");
  $("mp3-options").classList.toggle("hidden", mode !== "mp3");
}

function updateProxyVisibility(): void {
  const mode = document.querySelector<HTMLInputElement>('input[name="proxy-mode"]:checked')?.value;
  $("custom-proxy-fields").classList.toggle("hidden", mode !== "custom");
}

function renderQueue(): void {
  queueCount.textContent = `${queue.length} 个任务`;
  if (queue.length === 0) {
    queueList.innerHTML = '<li class="empty-state">粘贴链接后，任务会显示在这里</li>';
    return;
  }
  queueList.innerHTML = queue
    .map((item, index) => {
      const status = statusLabel(item.status);
      return `<li class="queue-item"><span class="queue-index">${index + 1}</span><span class="queue-url" title="${escapeHtml(item.url)}">${escapeHtml(item.url)}</span><span class="queue-status ${item.status}">${status}</span></li>`;
    })
    .join("");
}

function statusLabel(status: QueueItem["status"]): string {
  return { pending: "等待中", running: "下载中", completed: "已完成", error: "失败", cancelled: "已取消" }[status];
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>'"]/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "'": "&#39;", '"': "&quot;" })[char] ?? char);
}

function appendLog(line: string, stream = "stdout", jobId?: string): void {
  if (jobId && activeJobId && jobId !== activeJobId && jobId !== updateJobId) return;
  lineCount += 1;
  logCount.textContent = `${lineCount} 行`;
  const row = document.createElement("div");
  row.className = `log-line ${stream === "stderr" ? "error" : "stdout"}`;
  row.textContent = line;
  logOutput.appendChild(row);
  logOutput.scrollTop = logOutput.scrollHeight;
}

function resetProgress(): void {
  progressBar.style.width = "0%";
  progressPercent.textContent = "0%";
  progressSpeed.textContent = "—";
  progressEta.textContent = "—";
}

async function beginDownload(): Promise<void> {
  if (activeJobId || updateJobId || dependencyJobId) return;
  const urls = normaliseUrls();
  if (urls.length === 0) {
    setStatus("请先粘贴至少一个 URL");
    urlInput.focus();
    return;
  }
  config = readForm();
  queue = urls.map((url) => ({ url, status: "pending" }));
  renderQueue();
  resetProgress();
  logOutput.innerHTML = "";
  lineCount = 0;
  logCount.textContent = "0 行";
  setDownloadButtonsDisabled(true);
  updateButton.disabled = true;
  cancelButton.disabled = false;
  activeTaskLabel.textContent = "正在启动 yt-dlp…";
  setStatus("任务已加入队列");
  try {
    await invoke("save_config", { value: config });
    activeJobId = await invoke<string>("start_download", { request: { urls, options: readDownloadOptions() } });
  } catch (error) {
    activeJobId = null;
    setDownloadButtonsDisabled(false);
    updateButton.disabled = false;
    cancelButton.disabled = true;
    setStatus(`启动失败：${String(error)}`);
    appendLog(String(error), "stderr");
  }
}

async function pasteAndStart(): Promise<void> {
  try {
    const text = await navigator.clipboard.readText();
    if (text.trim()) urlInput.value = text;
  } catch {
    setStatus("无法读取剪贴板，请手动粘贴链接");
  }
  await beginDownload();
}

async function cancelDownload(): Promise<void> {
  if (!activeJobId) return;
  try {
    await invoke("cancel_download", { jobId: activeJobId });
    setStatus("正在终止进程树…");
  } catch (error) {
    setStatus(`取消失败：${String(error)}`);
  }
}

async function updateYtDlp(): Promise<void> {
  if (updateJobId || activeJobId || dependencyJobId) return;
  config = readForm();
  updateButton.disabled = true;
  setDownloadButtonsDisabled(true);
  setStatus(`正在更新 yt-dlp（${config.update_channel}）…`);
  appendLog(`开始更新通道：${config.update_channel}`);
  try {
    updateJobId = await invoke<string>("start_update", {
      request: { channel: config.update_channel, options: readDownloadOptions() }
    });
  } catch (error) {
    updateJobId = null;
    updateButton.disabled = false;
    setDownloadButtonsDisabled(false);
    setStatus(`更新启动失败：${String(error)}`);
    appendLog(String(error), "stderr");
  }
}

async function testProxy(): Promise<void> {
  const button = $<HTMLButtonElement>("test-proxy-button");
  const result = $("proxy-result");
  button.disabled = true;
  result.className = "inline-result";
  result.textContent = "测试中…";
  try {
    const response = await invoke<ProxyTestResult>("test_proxy", { options: readDownloadOptions() });
    result.className = `inline-result ${response.ok ? "good" : "bad"}`;
    result.textContent = response.message;
  } catch (error) {
    result.className = "inline-result bad";
    result.textContent = String(error);
  } finally {
    button.disabled = false;
  }
}

async function chooseOutput(): Promise<void> {
  try {
    const selected = await open({ directory: true, multiple: false, title: "选择保存文件夹" });
    if (typeof selected === "string") {
      valueElement("output-dir").value = selected;
      updateOutputLabel();
      scheduleSave();
    }
  } catch (error) {
    setStatus(`打开文件夹选择器失败：${String(error)}`);
  }
}

async function chooseCookies(): Promise<void> {
  try {
    const selected = await open({ directory: false, multiple: false, title: "选择 cookies.txt", filters: [{ name: "Cookies", extensions: ["txt"] }] });
    if (typeof selected === "string") {
      valueElement("cookies-file").value = selected;
      scheduleSave();
    }
  } catch (error) {
    setStatus(`打开文件选择器失败：${String(error)}`);
  }
}

async function openOutput(): Promise<void> {
  const path = valueOf("output-dir").trim();
  if (!path) {
    setStatus("请先选择保存文件夹");
    return;
  }
  try {
    await invoke("open_output_folder", { path });
  } catch (error) {
    setStatus(String(error));
  }
}

let dependencyStatusCache: DependencyStatus | null = null;

function dependencyStateElement(target: string): HTMLElement | null {
  return document.getElementById(`dependency-${target}`);
}

function applyDependencyStatus(value: DependencyStatus): void {
  dependencyStatusCache = value;
  const states: Array<[string, boolean]> = [
    ["yt-dlp", value.yt_dlp],
    ["ffmpeg", value.ffmpeg && value.ffprobe],
    ["deno", value.deno]
  ];
  for (const [target, ready] of states) {
    const element = dependencyStateElement(target);
    if (!element) continue;
    element.className = `dependency-state ${ready ? "ready" : "missing"}`;
    element.textContent = ready ? "已就绪" : "缺失";
  }
  const missing = states.filter(([, ready]) => !ready).length;
  $("dependency-progress-label").textContent = missing === 0 ? "全部依赖已就绪" : `${missing} 项依赖缺失`;
}

async function loadDependencyStatus(): Promise<void> {
  try {
    const value = await invoke<DependencyStatus>("dependency_status");
    applyDependencyStatus(value);
  } catch (error) {
    $("dependency-progress-label").textContent = "检测失败";
    $("dependency-message").textContent = String(error);
  }
}

function setDependencyButtonsDisabled(disabled: boolean): void {
  document.querySelectorAll<HTMLButtonElement>(".dependency-download").forEach((button) => {
    button.disabled = disabled;
  });
  $<HTMLButtonElement>("download-all-dependencies").disabled = disabled;
  $<HTMLButtonElement>("cancel-dependency-download").disabled = !disabled;
}

async function startDependencyDownload(targets: string[]): Promise<void> {
  if (dependencyJobId || activeJobId || updateJobId || targets.length === 0) return;
  config = readForm();
  const message = $("dependency-message");
  message.className = "inline-result";
  message.textContent = "正在连接 GitHub Releases…";
  setDependencyButtonsDisabled(true);
  setDownloadButtonsDisabled(true);
  updateButton.disabled = true;
  try {
    dependencyJobId = await invoke<string>("start_dependency_download", {
      request: {
        targets,
        channel: config.update_channel,
        options: readDownloadOptions()
      }
    });
  } catch (error) {
    dependencyJobId = null;
    setDependencyButtonsDisabled(false);
    setDownloadButtonsDisabled(false);
    updateButton.disabled = false;
    message.className = "inline-result bad";
    message.textContent = String(error);
  }
}

async function downloadMissingDependencies(): Promise<void> {
  const status = dependencyStatusCache;
  if (!status) {
    await loadDependencyStatus();
  }
  const current = dependencyStatusCache;
  if (!current) return;
  const targets: string[] = [];
  if (!current.yt_dlp) targets.push("yt-dlp");
  if (!(current.ffmpeg && current.ffprobe)) targets.push("ffmpeg");
  if (!current.deno) targets.push("deno");
  if (targets.length === 0) {
    $("dependency-message").textContent = "所有依赖已经是最新可用文件。";
    return;
  }
  await startDependencyDownload(targets);
}

async function cancelDependencyDownload(): Promise<void> {
  if (!dependencyJobId) return;
  try {
    await invoke("cancel_dependency_download", { jobId: dependencyJobId });
    $("dependency-message").textContent = "正在停止下载并清理临时文件…";
  } catch (error) {
    $("dependency-message").textContent = String(error);
  }
}

async function loadEnvironment(): Promise<void> {
  try {
    const value = await invoke<EnvironmentStatus>("environment_status");
    const version = $("version-status");
    version.className = `status-chip ${value.yt_dlp_version ? "ready" : "warn"}`;
    version.textContent = value.yt_dlp_version ? `yt-dlp ${value.yt_dlp_version}` : "yt-dlp 缺失";
    const ffmpeg = $("ffmpeg-status");
    ffmpeg.className = `status-chip ${value.ffmpeg && value.ffprobe ? "ready" : "warn"}`;
    ffmpeg.textContent = value.ffmpeg && value.ffprobe ? "ffmpeg 就绪" : "ffmpeg / ffprobe 缺失";
    const deno = $("deno-status");
    deno.className = `status-chip ${value.deno ? "ready" : "warn"}`;
    deno.textContent = value.deno ? "deno 就绪" : "deno 缺失";
    if (!value.yt_dlp_version) setStatus(`未找到 yt-dlp.exe，请检查 bin 目录（${value.bin_dir}）`);
  } catch (error) {
    setStatus(`环境检测失败：${String(error)}`);
  }
}

function bindEvents(): void {
  $("clear-button").addEventListener("click", () => {
    urlInput.value = "";
    queue = [];
    renderQueue();
    resetProgress();
    setStatus("已清空");
  });
  downloadButton.addEventListener("click", () => void beginDownload());
  pasteStartButton.addEventListener("click", () => void pasteAndStart());
  cancelButton.addEventListener("click", () => void cancelDownload());
  updateButton.addEventListener("click", () => void updateYtDlp());
  $("test-proxy-button").addEventListener("click", () => void testProxy());
  $("choose-output-button").addEventListener("click", () => void chooseOutput());
  $("choose-cookies-button").addEventListener("click", () => void chooseCookies());
  $("open-output-button").addEventListener("click", () => void openOutput());
  $("download-all-dependencies").addEventListener("click", () => void downloadMissingDependencies());
  $("cancel-dependency-download").addEventListener("click", () => void cancelDependencyDownload());
  document.querySelectorAll<HTMLButtonElement>(".dependency-download").forEach((button) => {
    button.addEventListener("click", () => {
      const target = button.dataset.dependencyTarget;
      if (target) void startDependencyDownload([target]);
    });
  });
  $("output-dir").addEventListener("input", () => {
    updateOutputLabel();
    scheduleSave();
  });
  document.querySelectorAll<HTMLButtonElement>(".segment").forEach((button) => {
    button.addEventListener("click", () => {
      document.querySelectorAll<HTMLButtonElement>(".segment").forEach((item) => item.classList.remove("active"));
      button.classList.add("active");
      updateFormatVisibility();
      scheduleSave();
    });
  });
  document.querySelectorAll<HTMLInputElement>('input[name="proxy-mode"]').forEach((input) => {
    input.addEventListener("change", () => {
      updateProxyVisibility();
      scheduleSave();
    });
  });
  document.querySelectorAll<HTMLInputElement | HTMLSelectElement>("input, select").forEach((input) => {
    if (input.id === "url-input") return;
    input.addEventListener("change", scheduleSave);
  });
  $("extra-args").addEventListener("input", scheduleSave);
}

async function bindBackendEvents(): Promise<void> {
  await listen<TaskEvent>("download-task", ({ payload }) => {
    if (payload.job_id !== activeJobId) return;
    const item = queue[payload.index];
    if (!item) return;
    item.status = payload.status === "starting" ? "running" : (payload.status as QueueItem["status"]);
    item.message = payload.message;
    activeTaskLabel.textContent = item.status === "running" ? `正在下载 ${payload.index + 1}/${queue.length}` : statusLabel(item.status);
    renderQueue();
  });
  await listen<ProgressEvent>("download-progress", ({ payload }) => {
    if (payload.job_id !== activeJobId) return;
    const percent = payload.percent ?? 0;
    progressBar.style.width = `${Math.max(0, Math.min(100, percent))}%`;
    progressPercent.textContent = payload.percent === null ? "—" : `${Math.round(percent)}%`;
    progressSpeed.textContent = payload.speed || "—";
    progressEta.textContent = payload.eta ? `剩余 ${payload.eta}` : "—";
  });
  await listen<LogEvent>("download-log", ({ payload }) => appendLog(payload.line, payload.stream, payload.job_id));
  await listen<DependencyProgress>("dependency-progress", ({ payload }) => {
    if (payload.job_id !== dependencyJobId) return;
    const state = dependencyStateElement(payload.target);
    if (state && payload.phase !== "completed" && payload.phase !== "error") {
      state.className = "dependency-state downloading";
      state.textContent = payload.percent === null ? "下载中" : `${Math.round(payload.percent)}%`;
    }
    $("dependency-progress-label").textContent = `${payload.target}：${payload.message}`;
  });
  await listen<DependencyLog>("dependency-log", ({ payload }) => {
    if (payload.job_id !== dependencyJobId) return;
    appendLog(`[${payload.target}] ${payload.line}`, payload.level === "error" ? "stderr" : "stdout", payload.job_id);
  });
  await listen<DependencyFinished>("dependency-finished", ({ payload }) => {
    if (payload.job_id !== dependencyJobId) return;
    dependencyJobId = null;
    setDependencyButtonsDisabled(false);
    setDownloadButtonsDisabled(false);
    updateButton.disabled = false;
    const message = $("dependency-message");
    message.className = `inline-result ${payload.ok ? "good" : "bad"}`;
    message.textContent = payload.cancelled ? "已取消依赖下载" : payload.message;
    $("dependency-progress-label").textContent = payload.cancelled ? "已取消" : payload.ok ? "依赖已更新" : "下载失败";
    setStatus(payload.cancelled ? "已取消依赖下载" : payload.ok ? "依赖下载完成" : `依赖下载失败：${payload.message}`);
    void loadDependencyStatus();
    void loadEnvironment();
  });
  await listen<FinishedEvent>("job-finished", ({ payload }) => {
    if (payload.job_id === updateJobId) {
      updateJobId = null;
      updateButton.disabled = false;
      setDownloadButtonsDisabled(false);
      setStatus(payload.ok ? "yt-dlp 更新完成，正在刷新版本…" : `更新失败：${payload.message}`);
      appendLog(`更新结果：${payload.message}`, payload.ok ? "stdout" : "stderr");
      void loadEnvironment();
      return;
    }
    if (payload.job_id !== activeJobId) return;
    activeJobId = null;
    setDownloadButtonsDisabled(false);
    cancelButton.disabled = true;
    activeTaskLabel.textContent = payload.cancelled ? "已取消" : payload.ok ? "队列完成" : "队列中有失败任务";
    setStatus(payload.cancelled ? "已取消下载" : payload.ok ? "下载完成" : payload.message);
    if (payload.ok) $("open-output-button").focus();
  });
}

async function bootstrap(): Promise<void> {
  bindEvents();
  await bindBackendEvents();
  try {
    const saved = await invoke<AppConfig>("load_config");
    applyConfig({ ...defaultConfig(), ...saved });
  } catch (error) {
    applyConfig(defaultConfig());
    appendLog(`读取配置失败，已使用默认值：${String(error)}`, "stderr");
  }
  renderQueue();
  await loadEnvironment();
  await loadDependencyStatus();
}

void bootstrap();
