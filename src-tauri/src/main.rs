#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod permissions;
mod window_geometry;

use yoro_core::workspace::{
    self, ActiveWorkspace, WorkspaceError, WorkspacePreview, WorkspaceRequest,
};
use yoro_core::{
    component_install, components, git_ops, homebrew_manager, mise_manager, ssh_manager,
    Inspection, Plan, Response,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

#[tauri::command]
fn startup_enabled(app: AppHandle) -> Result<bool, String> {
    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_startup_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|error| error.to_string())?;
    manager.is_enabled().map_err(|error| error.to_string())
}

#[tauri::command]
fn open_login_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("无法打开系统登录项设置。".into())
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("请在系统设置中管理登录启动项。".into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceContext {
    home_path: String,
    default_parent_path: String,
    current: Option<ActiveWorkspace>,
    issue: Option<String>,
}

fn workspace_paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), WorkspaceError> {
    let home = app.path().home_dir().map_err(|error| WorkspaceError {
        code: "APP_PATH_UNAVAILABLE".into(),
        message: format!("无法读取用户目录：{error}"),
    })?;
    let state = app.path().app_data_dir().map_err(|error| WorkspaceError {
        code: "APP_PATH_UNAVAILABLE".into(),
        message: format!("无法读取应用数据目录：{error}"),
    })?;
    Ok((home, state))
}

#[tauri::command]
fn workspace_context(app: AppHandle) -> Result<WorkspaceContext, WorkspaceError> {
    let (home, state) = workspace_paths(&app)?;
    let (current, issue) = match workspace::load(&state) {
        Ok(current) => (current, None),
        Err(_) => (
            None,
            Some("无法读取上次使用的工作区，请重新选择目录。".into()),
        ),
    };
    Ok(WorkspaceContext {
        default_parent_path: home.join(".yoro").display().to_string(),
        home_path: home.display().to_string(),
        current,
        issue,
    })
}

#[tauri::command]
fn preview_workspace_setup(
    app: AppHandle,
    request: WorkspaceRequest,
) -> Result<WorkspacePreview, WorkspaceError> {
    let (home, state) = workspace_paths(&app)?;
    workspace::preview(&request, &home, &state)
}

#[tauri::command]
fn save_workspace_setup(
    app: AppHandle,
    request: WorkspaceRequest,
    plan_id: String,
) -> Result<ActiveWorkspace, WorkspaceError> {
    let (home, state) = workspace_paths(&app)?;
    workspace::save(&request, &plan_id, &home, &state)
}

#[tauri::command]
fn use_existing_workspace(
    app: AppHandle,
    parent_path: Option<String>,
    repository_url: Option<String>,
) -> Result<ActiveWorkspace, WorkspaceError> {
    let (home, state) = workspace_paths(&app)?;
    workspace::use_existing_directory_pair(parent_path.as_deref(), repository_url, &home, &state)
}

#[tauri::command]
async fn inspect_workspace(
    remote: String,
    local: Option<String>,
) -> Result<Response<Inspection>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        yoro_core::inspect(Path::new(&remote), local.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_plan(remote: String, local: Option<String>) -> Result<Response<Plan>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        yoro_core::plan(Path::new(&remote), local.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn check_git_status(
    path: String,
    repository_url: Option<String>,
) -> Result<git_ops::GitStatus, git_ops::GitError> {
    tauri::async_runtime::spawn_blocking(move || {
        git_ops::check_git_status(Path::new(&path), repository_url.as_deref())
    })
    .await
    .map_err(|_| git_ops::GitError {
        code: "CHECK_FAILED",
        message: "Git 状态检查任务失败。".into(),
    })?
}

#[tauri::command]
async fn pull_git_repository(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || git_ops::pull_repository(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn inspect_platform() -> yoro_core::Platform {
    yoro_core::platform().data
}

#[tauri::command]
async fn inspect_components() -> Result<Vec<components::ToolState>, String> {
    tauri::async_runtime::spawn_blocking(components::inspect_tools)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn install_component(
    app: AppHandle,
    component: components::Component,
    method: components::InstallMethod,
) -> Result<component_install::InstallJob, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state_lock = app.state::<Mutex<()>>();
        let _guard = state_lock.lock().map_err(|e| e.to_string())?;
        let (home, state) = workspace_paths(&app).map_err(|e| e.message)?;
        component_install::start_with_origin(component, method, &home, &state, component_install::InstallOrigin::Desktop)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn component_install_status(
    app: AppHandle,
) -> Result<Option<component_install::InstallJob>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state_lock = app.state::<Mutex<()>>();
        let _guard = state_lock.lock().map_err(|e| e.to_string())?;
        let (_, state) = workspace_paths(&app).map_err(|e| e.message)?;
        component_install::current(&state)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn active_workspace(app: &AppHandle) -> Result<(PathBuf, PathBuf, ActiveWorkspace), String> {
    let (home, state) = workspace_paths(app).map_err(|error| error.message)?;
    let workspace = workspace::load(&state)
        .map_err(|error| error.message)?
        .ok_or_else(|| "请先设置工作区，再配置 SSH 密钥。".to_string())?;
    Ok((home, PathBuf::from(&workspace.local_path), workspace))
}

#[tauri::command]
async fn list_ssh_hosts(app: AppHandle) -> Result<Vec<String>, ssh_manager::SshError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, local, workspace) =
            active_workspace(&app).map_err(|message| ssh_manager::SshError {
                code: "SSH_WORKSPACE_REQUIRED".into(),
                message,
            })?;
        ssh_manager::configured_hosts(&local, workspace.repository_url.as_deref())
    })
    .await
    .map_err(|error| ssh_manager::SshError {
        code: "SSH_CHECK_FAILED".into(),
        message: format!("SSH 主机检查任务失败：{error}"),
    })?
}

#[tauri::command]
async fn import_ssh_files(
    app: AppHandle,
    paths: Vec<String>,
) -> Result<ssh_manager::SshImportResult, ssh_manager::SshError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (home, local, _) = active_workspace(&app).map_err(|message| ssh_manager::SshError {
            code: "SSH_WORKSPACE_REQUIRED".into(),
            message,
        })?;
        let selected = paths.into_iter().map(PathBuf::from).collect::<Vec<_>>();
        if selected.iter().any(|path| !path.is_absolute()) {
            return Err(ssh_manager::SshError {
                code: "SSH_INVALID_PATH".into(),
                message: "SSH 文件选择器必须返回绝对路径。".into(),
            });
        }
        ssh_manager::import_files(&local, &home, &selected)
    })
    .await
    .map_err(|error| ssh_manager::SshError {
        code: "SSH_IMPORT_FAILED".into(),
        message: format!("SSH 导入任务失败：{error}"),
    })?
}

#[tauri::command]
async fn check_ssh_connectivity(
    app: AppHandle,
    host: String,
) -> Result<ssh_manager::SshConnectivity, ssh_manager::SshError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (home, local, workspace) =
            active_workspace(&app).map_err(|message| ssh_manager::SshError {
                code: "SSH_WORKSPACE_REQUIRED".into(),
                message,
            })?;
        ssh_manager::check_connectivity(&local, &home, workspace.repository_url.as_deref(), &host)
    })
    .await
    .map_err(|error| ssh_manager::SshError {
        code: "SSH_CHECK_FAILED".into(),
        message: format!("SSH \u{8fde}\u{901a}\u{6027}检查任务失败：{error}"),
    })?
}

#[tauri::command]
async fn inspect_ssh_connection(
    app: AppHandle,
    host: String,
) -> Result<ssh_manager::SshConnectionInfo, ssh_manager::SshError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (home, local, workspace) =
            active_workspace(&app).map_err(|message| ssh_manager::SshError {
                code: "SSH_WORKSPACE_REQUIRED".into(),
                message,
            })?;
        ssh_manager::inspect_connection(&local, &home, workspace.repository_url.as_deref(), &host)
    })
    .await
    .map_err(|error| ssh_manager::SshError {
        code: "SSH_CHECK_FAILED".into(),
        message: format!("SSH 配置检查任务失败：{error}"),
    })?
}

#[tauri::command]
fn build_info() -> yoro_core::build_info::BuildInfo {
    yoro_core::build_info::current()
}

#[tauri::command]
async fn inspect_homebrew(
    remote: String,
) -> Result<homebrew_manager::HomebrewOverview, homebrew_manager::HomebrewError> {
    tauri::async_runtime::spawn_blocking(move || homebrew_manager::inspect(Path::new(&remote)))
        .await
        .map_err(|error| homebrew_manager::HomebrewError {
            code: "HOMEBREW_TASK_FAILED".into(),
            message: format!("Homebrew 清单检查任务失败：{error}"),
        })?
}

#[tauri::command]
async fn plan_homebrew(
    remote: String,
) -> Result<homebrew_manager::HomebrewPlan, homebrew_manager::HomebrewError> {
    tauri::async_runtime::spawn_blocking(move || homebrew_manager::plan(Path::new(&remote)))
        .await
        .map_err(|error| homebrew_manager::HomebrewError {
            code: "HOMEBREW_TASK_FAILED".into(),
            message: format!("Homebrew 恢复计划生成失败：{error}"),
        })?
}

#[tauri::command]
async fn restore_homebrew(
    app: AppHandle,
    remote: String,
    plan_id: String,
    only_ids: Option<Vec<String>>,
) -> Result<homebrew_manager::HomebrewRestoreResult, homebrew_manager::HomebrewError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, state) = workspace_paths(&app).map_err(|e| homebrew_manager::HomebrewError {
            code: e.code,
            message: e.message,
        })?;
        homebrew_manager::restore(
            Path::new(&remote),
            &plan_id,
            only_ids.as_deref(),
            &state,
        )
    })
    .await
    .map_err(|error| homebrew_manager::HomebrewError {
        code: "HOMEBREW_TASK_FAILED".into(),
        message: format!("Homebrew 包恢复任务失败：{error}"),
    })?
}

#[tauri::command]
async fn inspect_mise(
    remote: String,
) -> Result<mise_manager::MiseOverview, mise_manager::MiseError> {
    tauri::async_runtime::spawn_blocking(move || mise_manager::inspect(Path::new(&remote)))
        .await
        .map_err(|error| mise_manager::MiseError {
            code: "MISE_TASK_FAILED".into(),
            message: format!("mise 清单检查任务失败：{error}"),
        })?
}

#[tauri::command]
async fn plan_mise(remote: String) -> Result<mise_manager::MisePlan, mise_manager::MiseError> {
    tauri::async_runtime::spawn_blocking(move || mise_manager::plan(Path::new(&remote)))
        .await
        .map_err(|error| mise_manager::MiseError {
            code: "MISE_TASK_FAILED".into(),
            message: format!("mise 恢复计划生成失败：{error}"),
        })?
}

#[tauri::command]
async fn restore_mise(
    app: AppHandle,
    remote: String,
    plan_id: String,
    only_ids: Option<Vec<String>>,
) -> Result<mise_manager::MiseRestoreResult, mise_manager::MiseError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, state) = workspace_paths(&app).map_err(|e| mise_manager::MiseError {
            code: e.code,
            message: e.message,
        })?;
        mise_manager::restore(
            Path::new(&remote),
            &plan_id,
            only_ids.as_deref(),
            &state,
        )
    })
    .await
    .map_err(|error| mise_manager::MiseError {
        code: "MISE_TASK_FAILED".into(),
        message: format!("mise 工具恢复任务失败：{error}"),
    })?
}

fn main() {
    tauri::Builder::default()
        .manage(Mutex::new(()))
        .setup(|app| {
            let window = app
                .get_webview_window("main")
                .ok_or("Missing main window")?;
            window_geometry::initialize(&window)?;
            let build = build_info();
            window.set_title(&format!("yoro {} ({})", build.version, build.build_id))?;
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::AppleScript,
            None,
        ))
        .invoke_handler(tauri::generate_handler![
            build_info,
            workspace_context,
            preview_workspace_setup,
            save_workspace_setup,
            use_existing_workspace,
            inspect_workspace,
            preview_plan,
            check_git_status,
            pull_git_repository,
            inspect_components,
            inspect_platform,
            permissions::inspect_permissions,
            permissions::open_permission_settings,
            install_component,
            component_install_status,
            list_ssh_hosts,
            import_ssh_files,
            check_ssh_connectivity,
            inspect_ssh_connection,
            inspect_homebrew,
            plan_homebrew,
            restore_homebrew,
            inspect_mise,
            plan_mise,
            restore_mise,
            startup_enabled,
            set_startup_enabled,
            open_login_settings
        ])
        .run(tauri::generate_context!())
        .expect("error while running yoro");
}
