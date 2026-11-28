use crate::workspace_paths;
use yoro_core::permissions::{self, PermissionAction, PermissionReport};
use tauri::AppHandle;

#[tauri::command]
pub async fn inspect_permissions(app: AppHandle) -> Result<PermissionReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (home, state) = workspace_paths(&app).map_err(|error| error.message)?;
        Ok(permissions::inspect(&home, &state))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn open_permission_settings(action: PermissionAction) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        open_settings_for_os(action, std::env::consts::OS, launch_macos_settings)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn open_settings_for_os<F>(action: PermissionAction, os: &str, opener: F) -> Result<(), String>
where
    F: FnOnce(&str) -> Result<(), String>,
{
    let url = permissions::settings_url(action, os)?;
    opener(url)
}

fn launch_macos_settings(url: &str) -> Result<(), String> {
    let output = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .output()
        .map_err(|error| format!("无法调用 /usr/bin/open：{error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let detail = if stderr.is_empty() {
        format!("退出状态 {}", output.status)
    } else {
        stderr
    };
    Err(format!("无法打开系统隐私与安全性设置：{detail}"))
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("permissions/tests.rs");
}
