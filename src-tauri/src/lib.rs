#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod command_builder;
mod config;
mod dependencies;
mod environment;
mod process;

use command_builder::DownloadOptions;
use config::AppConfig;
use process::{DownloadRequest, RuntimeState, UpdateRequest};
use tauri::State;

#[tauri::command]
fn load_config() -> AppConfig {
    config::load_from_disk()
}

#[tauri::command]
fn save_config(value: AppConfig) -> Result<(), String> {
    config::save_to_disk(&value).map_err(|error| format!("保存配置失败: {error}"))
}

#[tauri::command]
fn environment_status() -> environment::EnvironmentStatus {
    environment::detect()
}

#[tauri::command]
fn dependency_status() -> dependencies::DependencyStatus {
    dependencies::status()
}

#[tauri::command]
fn start_download(
    app: tauri::AppHandle,
    state: State<'_, RuntimeState>,
    request: DownloadRequest,
) -> Result<String, String> {
    process::start_download(app, state, request)
}

#[tauri::command]
fn cancel_download(state: State<'_, RuntimeState>, job_id: String) -> Result<(), String> {
    process::cancel_download(state, job_id)
}

#[tauri::command]
fn start_update(
    app: tauri::AppHandle,
    state: State<'_, RuntimeState>,
    request: UpdateRequest,
) -> Result<String, String> {
    process::start_update(app, state, request)
}

#[tauri::command]
fn start_dependency_download(
    app: tauri::AppHandle,
    state: State<'_, RuntimeState>,
    request: dependencies::DependencyRequest,
) -> Result<String, String> {
    dependencies::start_download(app, state, request)
}

#[tauri::command]
fn cancel_dependency_download(
    state: State<'_, RuntimeState>,
    job_id: String,
) -> Result<(), String> {
    dependencies::cancel_download(state, job_id)
}

#[tauri::command]
fn test_proxy(options: DownloadOptions) -> Result<process::ProxyTestResult, String> {
    process::test_proxy(options)
}

#[tauri::command]
fn open_output_folder(path: String) -> Result<(), String> {
    process::open_output_folder(path)
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(RuntimeState::default())
        .invoke_handler(tauri::generate_handler![
            load_config,
            save_config,
            environment_status,
            dependency_status,
            start_download,
            cancel_download,
            start_update,
            start_dependency_download,
            cancel_dependency_download,
            test_proxy,
            open_output_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running yt-dlp GUI");
}
