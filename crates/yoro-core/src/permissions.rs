use crate::workspace::{self, ActiveWorkspace, WorkspaceError};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

const SUDO_PATHS: &[&str] = &["/usr/bin/sudo", "/bin/sudo"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionReport {
    pub os: String,
    pub items: Vec<PermissionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionItem {
    pub id: String,
    pub title: String,
    pub status: PermissionStatus,
    pub detail: String,
    pub action: Option<PermissionAction>,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionStatus {
    Granted,
    Denied,
    ManualCheck,
    OnDemand,
    NotRequired,
    Unavailable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionAction {
    AppManagement,
    FullDiskAccess,
}

pub fn inspect(_home: &Path, state: &Path) -> PermissionReport {
    build_report(std::env::consts::OS, sudo_exists(SUDO_PATHS), workspace::load(state))
}

pub fn settings_url(action: PermissionAction, os: &str) -> Result<&'static str, String> {
    if os != "macos" {
        return Err("仅 macOS 支持打开系统隐私与安全性设置。".into());
    }
    Ok(match action {
        PermissionAction::AppManagement => "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles",
        PermissionAction::FullDiskAccess => "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles",
    })
}

fn build_report(os: &str, sudo_present: bool, workspace_state: Result<Option<ActiveWorkspace>, WorkspaceError>) -> PermissionReport {
    let mac = os == "macos";
    let mut items = Vec::new();
    if mac {
        items.push(item("appManagement", "应用管理", PermissionStatus::ManualCheck,
            "macOS 无公开可验证的应用管理授权查询接口；仅更新或删除其他应用（如当前 Homebrew Cask 恢复）时可能触发，请在“隐私与安全性 > 应用管理”中手动核对。",
            Some(PermissionAction::AppManagement), false));
    }
    items.push(item("administrator", "管理员授权（sudo）",
        if sudo_present { PermissionStatus::OnDemand } else { PermissionStatus::Unavailable },
        if sudo_present { "已检测到系统固定路径 sudo 可执行文件；是否允许提权取决于系统策略，仅在 Homebrew 安装或部分 Cask 恢复等操作中按需在终端认证，不预先验证或缓存凭证。" }
        else { "未在系统固定路径检测到可执行 sudo；需要管理员权限的安装或恢复操作将无法启动。" },
        None, false));
    items.push(workspace_item("workspaceRemote", "共享配置目录读取", &workspace_state, true));
    items.push(workspace_item("workspaceLocal", "本机配置目录读取", &workspace_state, false));
    if mac {
        items.push(item("fullDiskAccess", "完全磁盘访问权限", PermissionStatus::ManualCheck,
            "macOS 无公开可验证的完全磁盘访问查询接口；yoro 常规工作不需要全盘访问，仅将工作区或导入文件放在受系统保护目录时才可能按需涉及。",
            Some(PermissionAction::FullDiskAccess), false));
    }
    items.push(item("auxiliaryPermissions", "辅助功能、屏幕录制与通知", PermissionStatus::NotRequired,
        "当前版本无需辅助功能、屏幕录制、系统通知或自动化控制权限；不会为配置迁移和软件恢复请求这些授权。",
        None, false));
    PermissionReport { os: os.into(), items }
}

fn workspace_item(id: &str, title: &str, state: &Result<Option<ActiveWorkspace>, WorkspaceError>, remote: bool) -> PermissionItem {
    let (status, detail, required) = match state {
        Ok(None) => (PermissionStatus::NotRequired, "尚未设置工作区目录，完成工作区设置后再检查目录读取权限。", false),
        Err(_) => (PermissionStatus::Unknown, "工作区登记当前无法读取，请检查工作区设置后再核对目录权限。", false),
        Ok(Some(active)) => {
            let path = if remote { &active.remote_path } else { &active.local_path };
            let (status, detail) = probe_directory(Path::new(path));
            (status, detail, true)
        }
    };
    item(id, title, status, detail, None, required)
}

fn probe_directory(path: &Path) -> (PermissionStatus, &'static str) {
    directory_result(fs::read_dir(path).and_then(|mut entries| entries.next().transpose().map(|_| ())))
}

fn directory_result(result: io::Result<()>) -> (PermissionStatus, &'static str) {
    match result {
        Ok(()) => (PermissionStatus::Granted, "已通过目录项有限读取探测（仅检查目录句柄，不打开或导出文件内容）。"),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => (PermissionStatus::Denied, "当前进程无权读取已登记的工作区目录，请检查目录权限或系统文件夹访问设置。"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (PermissionStatus::Unknown, "已登记的工作区目录不存在，当前无法判断目录读取权限。"),
        Err(_) => (PermissionStatus::Unknown, "无法完成已登记工作区目录的读取探测，请检查目录状态。"),
    }
}

fn sudo_exists(paths: &[&str]) -> bool {
    paths.iter().map(Path::new).any(is_executable)
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        extern "C" { fn access(pathname: *const std::ffi::c_char, mode: std::ffi::c_int) -> std::ffi::c_int; }
        meta.is_file() && CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe { access(path.as_ptr(), 1) } == 0)
    }
    #[cfg(not(unix))]
    { meta.is_file() }
}

fn item(id: &str, title: &str, status: PermissionStatus, detail: &str, action: Option<PermissionAction>, required: bool) -> PermissionItem {
    PermissionItem { id: id.into(), title: title.into(), status, detail: detail.into(), action, required }
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("permissions/tests.rs");
}
