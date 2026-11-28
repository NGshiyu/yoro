//! Workspace onboarding: inspect first, then initialize only the reviewed paths.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fmt,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const EMPTY_YAML: &str = "# yoro workspace configuration\n[]\n";
const REGISTRY_NAME: &str = "workspace.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceMode {
    Create,
    Existing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRequest {
    #[serde(default)]
    pub repository_url: Option<String>,
    pub mode: WorkspaceMode,
    pub parent_path: Option<String>,
    pub remote_path: Option<String>,
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacePreview {
    pub repository_url: Option<String>,
    pub plan_id: String,
    pub mode: WorkspaceMode,
    pub parent_path: Option<String>,
    pub remote_path: String,
    pub local_path: String,
    pub changes: Vec<WorkspaceChange>,
    pub notices: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChange {
    pub path: String,
    pub kind: String,
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveWorkspace {
    #[serde(default)]
    pub repository_url: Option<String>,
    pub workspace_id: String,
    pub mode: WorkspaceMode,
    pub remote_path: String,
    pub local_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceError {
    pub code: String,
    pub message: String,
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for WorkspaceError {}

fn error(code: &str, message: impl Into<String>) -> WorkspaceError {
    WorkspaceError {
        code: code.into(),
        message: message.into(),
    }
}

fn io_error(path: &Path, cause: impl fmt::Display) -> WorkspaceError {
    error(
        "WORKSPACE_IO",
        format!("无法访问 {}：{cause}", path.display()),
    )
}

fn validate_repository_url(value: &str) -> Result<Option<String>, WorkspaceError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let invalid = || {
        error(
            "WORKSPACE_INVALID_REPOSITORY_URL",
            "请输入有效的 HTTPS 或 SSH Git 仓库地址；地址中不能包含密码、令牌、查询参数或空白。",
        )
    };
    if value.len() > 2048
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
        || value.contains(['?', '#', '\\'])
    {
        return Err(invalid());
    }
    let valid_host = |host: &str| {
        !host.is_empty()
            && host.split('.').all(|part| {
                !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
    };
    let valid_user = |user: &str| {
        !user.is_empty()
            && user
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let valid_path = |path: &str| {
        !path.trim_matches('/').is_empty() && !path.contains('@') && !path.contains(':')
    };
    if let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("ssh://"))
    {
        let (authority, path) = rest.split_once('/').ok_or_else(invalid)?;
        let host_port = if let Some((user, host)) = authority.split_once('@') {
            if !value.starts_with("ssh://") || !valid_user(user) {
                return Err(invalid());
            }
            host
        } else {
            authority
        };
        let host = if let Some((host, port)) = host_port.split_once(':') {
            if port.parse::<u16>().ok().filter(|port| *port > 0).is_none() {
                return Err(invalid());
            }
            host
        } else {
            host_port
        };
        if !valid_host(host) || !valid_path(path) {
            return Err(invalid());
        }
    } else {
        let (user, rest) = value.split_once('@').ok_or_else(invalid)?;
        let (host, path) = rest.split_once(':').ok_or_else(invalid)?;
        if !valid_user(user) || !valid_host(host) || !valid_path(path) {
            return Err(invalid());
        }
    }
    Ok(Some(value.to_owned()))
}

/// This function never creates directories or modifies configuration/registry files.
pub fn preview(
    request: &WorkspaceRequest,
    home: &Path,
    state_dir: &Path,
) -> Result<WorkspacePreview, WorkspaceError> {
    let home = normalize(home)?;
    let state_dir = normalize(state_dir)?;
    if state_dir.exists() {
        ensure_private_state_directory(&state_dir)?;
    }
    let parent = match request.mode {
        WorkspaceMode::Create => {
            let path = match request
                .parent_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                Some(value) => expand(value, &home)?,
                None => home.join(".yoro"),
            };
            let path = normalize(&path)?;
            reject_git_ancestor(&path, "新建位置")?;
            Some(path)
        }
        WorkspaceMode::Existing => None,
    };
    let (remote, local) = if let Some(parent) = &parent {
        (parent.join("remote_configs"), parent.join("local_configs"))
    } else {
        (
            existing_directory(request.remote_path.as_deref(), &home, "共享配置目录")?,
            existing_directory(request.local_path.as_deref(), &home, "本机配置目录")?,
        )
    };
    reject_overlap(&remote, &local)?;
    reject_git_ancestor(&local, "本机配置目录")?;
    if state_dir.starts_with(&remote) || state_dir.starts_with(&local) {
        return Err(error(
            "WORKSPACE_PRIVACY_VIOLATION",
            "应用状态目录必须位于两份配置目录之外。",
        ));
    }
    let registry = state_dir.join(REGISTRY_NAME);
    let (previous_registry, recovery_backup) = match load(&state_dir) {
        Ok(active) => (active, None),
        Err(cause) if cause.code == "WORKSPACE_STATE_INVALID" => {
            // A malformed ordinary registry can be recovered, but its bytes must
            // be preserved before any replacement. Never expose them in preview.
            let original = read_regular_registry(&registry)?;
            let backup = invalid_registry_backup_path(&state_dir, &original);
            validate_registry_backup(&backup, &original, true)?;
            (None, Some(backup))
        }
        Err(cause) => return Err(cause),
    };
    let mut changes = Vec::new();
    let mut seen_dirs = BTreeSet::new();
    if let Some(parent) = &parent {
        append_missing_directories(parent, &mut changes, &mut seen_dirs)?;
    }
    for path in [&remote, &local] {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(error(
                        "WORKSPACE_CONFLICT",
                        format!("{} 必须是普通目录，不能是文件或符号链接。", path.display()),
                    ));
                }
                if request.mode == WorkspaceMode::Create
                    && fs::read_dir(path)
                        .map_err(|e| io_error(path, e))?
                        .next()
                        .is_some()
                {
                    return Err(error(
                        "WORKSPACE_CONFLICT",
                        format!(
                            "{} 已有内容，请选择其他新建位置，或改用已有目录。",
                            path.display()
                        ),
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                append_missing_directories(path, &mut changes, &mut seen_dirs)?;
            }
            Err(e) => return Err(io_error(path, e)),
        }
        let config = path.join("install.conf.yaml");
        match fs::symlink_metadata(&config) {
            Ok(meta) => {
                if !meta.is_file() || meta.file_type().is_symlink() {
                    return Err(error(
                        "WORKSPACE_CONFLICT",
                        format!(
                            "{} 必须是普通 YAML 文件，不能是目录或符号链接。",
                            config.display()
                        ),
                    ));
                }
                // Reading captures access failures and binds this exact existing content.
                fs::read(&config).map_err(|e| io_error(&config, e))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => changes.push(WorkspaceChange {
                path: path_string(&config)?,
                kind: "create_file".into(),
                content: Some(EMPTY_YAML.into()),
            }),
            Err(e) => return Err(io_error(&config, e)),
        }
    }
    let repository_url = match request.repository_url.as_deref() {
        Some(value) => validate_repository_url(value)?,
        None => previous_registry
            .as_ref()
            .filter(|active| Path::new(&active.remote_path) == remote)
            .and_then(|active| active.repository_url.clone()),
    };
    let active = active_record(request.mode, &remote, &local, repository_url.clone())?;
    let registration_content = registry_content(&active)?;
    if let Some(backup) = &recovery_backup {
        changes.push(WorkspaceChange {
            path: path_string(backup)?,
            kind: "backup_registration".into(),
            content: None,
        });
    }
    if previous_registry.as_ref() != Some(&active) {
        changes.push(WorkspaceChange {
            path: path_string(&registry)?,
            kind: "save_registration".into(),
            content: Some(registration_content),
        });
    }
    let mut result = WorkspacePreview {
        repository_url,
        plan_id: String::new(),
        mode: request.mode,
        parent_path: parent.as_ref().map(|p| path_string(p)).transpose()?,
        remote_path: path_string(&remote)?,
        local_path: path_string(&local)?,
        changes,
        notices: if request.mode == WorkspaceMode::Existing {
            vec!["现有配置文件保留原内容；缺失的 Dotbot YAML 将初始化为空配置。".into()]
        } else {
            vec!["仅创建配置目录和空 Dotbot YAML；不会安装软件或应用机器配置。".into()]
        },
    };
    let mut snapshots = vec![snapshot(&remote)?, snapshot(&local)?, snapshot(&registry)?];
    if let Some(backup) = &recovery_backup {
        result.notices.push(format!(
            "原工作区登记已损坏；保存前会先校验并保留原记录备份：{}。",
            backup.display()
        ));
        snapshots.push(snapshot(backup)?);
    }
    snapshots.push(snapshot(&remote.join("install.conf.yaml"))?);
    snapshots.push(snapshot(&local.join("install.conf.yaml"))?);
    if let Some(parent) = &parent {
        snapshots.push(snapshot(parent)?);
    }
    let encoded = serde_json::to_vec(&(&result, snapshots))
        .map_err(|e| error("WORKSPACE_STATE_INVALID", e.to_string()))?;
    result.plan_id = digest(&encoded);
    Ok(result)
}

/// Revalidates the preview, creates only missing reviewed files, and remembers the pair.
pub fn save(
    request: &WorkspaceRequest,
    plan_id: &str,
    home: &Path,
    state_dir: &Path,
) -> Result<ActiveWorkspace, WorkspaceError> {
    let reviewed = preview(request, home, state_dir)?;
    if reviewed.plan_id != plan_id {
        return Err(error(
            "WORKSPACE_PLAN_STALE",
            "目录或配置已在预览后变化，请重新预检。",
        ));
    }
    let state_dir = normalize(state_dir)?;
    let registry = state_dir.join(REGISTRY_NAME);
    let registry_before = snapshot(&registry)?;
    let mut created_dirs = Vec::new();
    let mut created_files = Vec::new();
    let operation = (|| {
        for change in &reviewed.changes {
            if change.kind == "backup_registration" {
                preserve_invalid_registry(
                    &state_dir,
                    &registry,
                    Path::new(&change.path),
                    &registry_before,
                )?;
            }
        }
        for change in &reviewed.changes {
            if change.kind == "create_directory" {
                create_directory(Path::new(&change.path), &mut created_dirs)?;
            }
        }
        for change in &reviewed.changes {
            if change.kind != "create_file" {
                continue;
            }
            let path = Path::new(&change.path);
            verify_directory(
                path.parent()
                    .ok_or_else(|| error("WORKSPACE_INVALID_PATH", "配置没有父目录。"))?,
            )?;
            reject_git_ancestor(Path::new(&reviewed.local_path), "本机配置目录")?;
            let mut file = private_file_options()
                .create_new(true)
                .open(path)
                .map_err(|e| io_error(path, e))?;
            // Include this file before writing so a partial write can be cleaned up safely.
            let identity = file_identity(&file.metadata().map_err(|e| io_error(path, e))?);
            created_files.push((path.to_path_buf(), identity));
            file.write_all(change.content.as_deref().unwrap_or_default().as_bytes())
                .map_err(|e| io_error(path, e))?;
            file.sync_all().map_err(|e| io_error(path, e))?;
        }
        let active = active_record(
            reviewed.mode,
            Path::new(&reviewed.remote_path),
            Path::new(&reviewed.local_path),
            reviewed.repository_url.clone(),
        )?;
        if reviewed
            .changes
            .iter()
            .any(|c| c.kind == "save_registration")
        {
            create_directory(&state_dir, &mut created_dirs)?;
            ensure_private_state_directory(&state_dir)?;
            if snapshot(&registry)? != registry_before {
                return Err(error(
                    "WORKSPACE_PLAN_STALE",
                    "工作区登记已被其他操作修改，请重新预检。",
                ));
            }
            for change in &reviewed.changes {
                if change.kind == "backup_registration" {
                    validate_registry_backup(
                        Path::new(&change.path),
                        &read_regular_registry(&registry)?,
                        false,
                    )?;
                }
            }
            write_registry(
                &state_dir,
                &registry,
                &registry_content(&active)?,
                &registry_before,
            )?;
        }
        Ok(active)
    })();
    if operation.is_err() {
        // Never recursively delete: only remove files we just created and empty dirs.
        for (path, identity) in created_files.iter().rev() {
            if fs::symlink_metadata(path).ok().is_some_and(|m| {
                m.is_file() && !m.file_type().is_symlink() && file_identity(&m) == *identity
            }) && fs::read(path)
                .ok()
                .is_some_and(|content| EMPTY_YAML.as_bytes().starts_with(&content))
            {
                let _ = fs::remove_file(path);
            }
        }
        for path in created_dirs.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
    operation
}

/// Adopts the existing pair beneath the selected parent through the normal save checks.
pub fn use_existing_directory_pair(
    parent_path: Option<&str>,
    repository_url: Option<String>,
    home: &Path,
    state_dir: &Path,
) -> Result<ActiveWorkspace, WorkspaceError> {
    let home = normalize(home)?;
    let parent = match parent_path.filter(|path| !path.trim().is_empty()) {
        Some(path) => normalize(&expand(path, &home)?)?,
        None => home.join(".yoro"),
    };
    let request = WorkspaceRequest {
        mode: WorkspaceMode::Existing,
        parent_path: None,
        remote_path: Some(path_string(&parent.join("remote_configs"))?),
        local_path: Some(path_string(&parent.join("local_configs"))?),
        repository_url,
    };
    let reviewed = preview(&request, &home, state_dir)?;
    save(&request, &reviewed.plan_id, &home, state_dir)
}

pub fn load(state_dir: &Path) -> Result<Option<ActiveWorkspace>, WorkspaceError> {
    let path = normalize(state_dir)?.join(REGISTRY_NAME);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(&path, e)),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(error(
            "WORKSPACE_STATE_INVALID",
            "工作区登记必须是普通 JSON 文件。",
        ));
    }
    let bytes = fs::read(&path).map_err(|e| io_error(&path, e))?;
    let active: ActiveWorkspace = serde_json::from_slice(&bytes).map_err(|_| {
        error(
            "WORKSPACE_STATE_INVALID",
            "工作区登记无法读取，请保留原文件并检查其 JSON 内容。",
        )
    })?;
    let remote = Path::new(&active.remote_path);
    let local = Path::new(&active.local_path);
    if !remote.is_absolute()
        || !local.is_absolute()
        || active.workspace_id != digest(active.remote_path.as_bytes())
    {
        return Err(error(
            "WORKSPACE_STATE_INVALID",
            "工作区登记包含无效路径或身份。",
        ));
    }
    reject_overlap(remote, local)?;
    Ok(Some(active))
}

fn active_record(
    mode: WorkspaceMode,
    remote: &Path,
    local: &Path,
    repository_url: Option<String>,
) -> Result<ActiveWorkspace, WorkspaceError> {
    let remote_path = path_string(remote)?;
    Ok(ActiveWorkspace {
        repository_url,
        workspace_id: digest(remote_path.as_bytes()),
        mode,
        remote_path,
        local_path: path_string(local)?,
    })
}

fn registry_content(active: &ActiveWorkspace) -> Result<String, WorkspaceError> {
    serde_json::to_string_pretty(active)
        .map(|s| s + "\n")
        .map_err(|e| error("WORKSPACE_STATE_INVALID", e.to_string()))
}

fn path_string(path: &Path) -> Result<String, WorkspaceError> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        error(
            "WORKSPACE_INVALID_PATH",
            "请选择可用 UTF-8 表示的目录路径。",
        )
    })
}

fn expand(value: &str, home: &Path) -> Result<PathBuf, WorkspaceError> {
    let value = value.trim();
    if value == "~" {
        return Ok(home.to_path_buf());
    }
    if let Some(tail) = value.strip_prefix("~/") {
        return Ok(home.join(tail));
    }
    if value.is_empty() {
        return Err(error("WORKSPACE_INVALID_PATH", "请选择目录。"));
    }
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err(error("WORKSPACE_INVALID_PATH", "请选择绝对目录路径。"));
    }
    Ok(path)
}

/// Canonicalize existing ancestors, retaining a checked suffix for new locations.
fn normalize(path: &Path) -> Result<PathBuf, WorkspaceError> {
    if !path.is_absolute() {
        return Err(error("WORKSPACE_INVALID_PATH", "目录路径必须是绝对路径。"));
    }
    let mut lexical = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                return Err(error(
                    "WORKSPACE_INVALID_PATH",
                    "目录路径不能包含 ..，请直接选择目标目录。",
                ))
            }
            Component::CurDir => {}
            part => lexical.push(part.as_os_str()),
        }
    }
    let mut ancestor = lexical.as_path();
    let mut suffix = Vec::new();
    loop {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                suffix.push(
                    ancestor
                        .file_name()
                        .ok_or_else(|| error("WORKSPACE_INVALID_PATH", "无法解析目录路径。"))?
                        .to_owned(),
                );
                ancestor = ancestor
                    .parent()
                    .ok_or_else(|| error("WORKSPACE_INVALID_PATH", "无法解析目录祖先。"))?;
            }
            Err(e) => return Err(io_error(ancestor, e)),
        }
    }
    let mut result = fs::canonicalize(ancestor).map_err(|e| io_error(ancestor, e))?;
    if !result.is_dir() {
        return Err(error(
            "WORKSPACE_CONFLICT",
            format!("{} 不是目录。", ancestor.display()),
        ));
    }
    for name in suffix.into_iter().rev() {
        result.push(name);
    }
    path_string(&result)?;
    Ok(result)
}

fn existing_directory(
    value: Option<&str>,
    home: &Path,
    label: &str,
) -> Result<PathBuf, WorkspaceError> {
    let raw = expand(value.unwrap_or_default(), home)?;
    // Remove trailing separators before checking the selected entry itself.
    let raw: PathBuf = raw.components().collect();
    let meta = fs::symlink_metadata(&raw).map_err(|e| io_error(&raw, e))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(error(
            "WORKSPACE_CONFLICT",
            format!("{label}必须是已存在的普通目录，不能是文件或符号链接。"),
        ));
    }
    normalize(&raw)
}

fn reject_overlap(remote: &Path, local: &Path) -> Result<(), WorkspaceError> {
    if remote.starts_with(local) || local.starts_with(remote) {
        return Err(error(
            "WORKSPACE_PRIVACY_VIOLATION",
            "共享配置和本机配置目录不能相同或相互包含。",
        ));
    }
    Ok(())
}

fn reject_git_ancestor(path: &Path, label: &str) -> Result<(), WorkspaceError> {
    for ancestor in path.ancestors() {
        let marker = ancestor.join(".git");
        match fs::symlink_metadata(&marker) {
            Ok(_) => {
                return Err(error(
                    "WORKSPACE_PRIVACY_VIOLATION",
                    format!(
                        "{label}位于 Git 工作区 {} 内，请选择 Git 工作区外的位置。",
                        ancestor.display()
                    ),
                ))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(&marker, e)),
        }
    }
    Ok(())
}

fn append_missing_directories(
    path: &Path,
    changes: &mut Vec<WorkspaceChange>,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<(), WorkspaceError> {
    let mut missing = Vec::new();
    let mut current = path;
    loop {
        match fs::symlink_metadata(current) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => break,
            Ok(_) => {
                return Err(error(
                    "WORKSPACE_CONFLICT",
                    format!("{} 不是普通目录。", current.display()),
                ))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(current.to_path_buf());
                current = current
                    .parent()
                    .ok_or_else(|| error("WORKSPACE_INVALID_PATH", "无法解析目录祖先。"))?;
            }
            Err(e) => return Err(io_error(current, e)),
        }
    }
    for path in missing.into_iter().rev() {
        if seen.insert(path.clone()) {
            changes.push(WorkspaceChange {
                path: path_string(&path)?,
                kind: "create_directory".into(),
                content: None,
            });
        }
    }
    Ok(())
}

fn verify_directory(path: &Path) -> Result<(), WorkspaceError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
    if meta.file_type().is_symlink()
        || !meta.is_dir()
        || fs::canonicalize(path).map_err(|e| io_error(path, e))? != path
    {
        return Err(error(
            "WORKSPACE_PLAN_STALE",
            format!("{} 的目录路径已经变化，请重新预检。", path.display()),
        ));
    }
    Ok(())
}

fn create_directory(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), WorkspaceError> {
    let mut missing = Vec::new();
    let mut current = path;
    loop {
        match fs::symlink_metadata(current) {
            Ok(_) => {
                verify_directory(current)?;
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(current.to_path_buf());
                current = current
                    .parent()
                    .ok_or_else(|| error("WORKSPACE_INVALID_PATH", "无法解析目录祖先。"))?;
            }
            Err(e) => return Err(io_error(current, e)),
        }
    }
    for path in missing.into_iter().rev() {
        verify_directory(path.parent().unwrap())?;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path).map_err(|e| io_error(&path, e))?;
        created.push(path);
    }
    Ok(())
}

fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn ensure_private_state_directory(path: &Path) -> Result<(), WorkspaceError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path)
            .map_err(|e| io_error(path, e))?
            .permissions()
            .mode()
            & 0o022
            != 0
        {
            return Err(error(
                "WORKSPACE_STATE_PERMISSIONS",
                "应用状态目录不能允许组或其他用户写入，请选择安全的状态目录。",
            ));
        }
    }
    Ok(())
}

fn read_regular_registry(path: &Path) -> Result<Vec<u8>, WorkspaceError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(error(
            "WORKSPACE_STATE_INVALID",
            "工作区登记必须是普通 JSON 文件，无法自动恢复目录或符号链接。",
        ));
    }
    fs::read(path).map_err(|e| io_error(path, e))
}

fn invalid_registry_backup_path(state_dir: &Path, original: &[u8]) -> PathBuf {
    state_dir.join(format!("workspace.invalid-{}.json", digest(original)))
}

fn validate_registry_backup(
    path: &Path,
    original: &[u8],
    allow_missing: bool,
) -> Result<(), WorkspaceError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && allow_missing => return Ok(()),
        Err(e) => return Err(io_error(path, e)),
    };
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(error(
            "WORKSPACE_BACKUP_CONFLICT",
            format!(
                "原登记备份位置 {} 已被其他类型的文件占用，未替换工作区登记。",
                path.display()
            ),
        ));
    }
    if fs::read(path).map_err(|e| io_error(path, e))? != original {
        return Err(error(
            "WORKSPACE_BACKUP_CONFLICT",
            format!(
                "原登记备份 {} 的内容不匹配，未替换工作区登记。",
                path.display()
            ),
        ));
    }
    Ok(())
}

fn preserve_invalid_registry(
    state_dir: &Path,
    registry: &Path,
    backup: &Path,
    registry_before: &str,
) -> Result<(), WorkspaceError> {
    verify_directory(state_dir)?;
    ensure_private_state_directory(state_dir)?;
    let original = read_regular_registry(registry)?;
    if invalid_registry_backup_path(state_dir, &original) != backup
        || snapshot(registry)? != registry_before
    {
        return Err(error(
            "WORKSPACE_PLAN_STALE",
            "原工作区登记已变化，请重新预检。",
        ));
    }
    match private_file_options().create_new(true).open(backup) {
        Ok(mut file) => {
            let identity = file_identity(&file.metadata().map_err(|e| io_error(backup, e))?);
            let written = file.write_all(&original).and_then(|()| file.sync_all());
            if let Err(cause) = written {
                // Only discard our incomplete new backup; never change registry.
                if fs::symlink_metadata(backup).ok().is_some_and(|meta| {
                    meta.is_file()
                        && !meta.file_type().is_symlink()
                        && file_identity(&meta) == identity
                }) && fs::read(backup)
                    .ok()
                    .is_some_and(|bytes| original.starts_with(&bytes))
                {
                    let _ = fs::remove_file(backup);
                }
                return Err(io_error(backup, cause));
            }
        }
        Err(cause) if cause.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(cause) => return Err(io_error(backup, cause)),
    }
    validate_registry_backup(backup, &original, false)?;
    if snapshot(registry)? != registry_before {
        return Err(error(
            "WORKSPACE_PLAN_STALE",
            "原工作区登记已变化，请重新预检。",
        ));
    }
    Ok(())
}

fn write_registry(
    state_dir: &Path,
    registry: &Path,
    content: &str,
    before: &str,
) -> Result<(), WorkspaceError> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = state_dir.join(format!(".workspace-{}-{nonce}.tmp", std::process::id()));
    let operation = (|| {
        let mut file = private_file_options()
            .create_new(true)
            .open(&temp)
            .map_err(|e| io_error(&temp, e))?;
        file.write_all(content.as_bytes())
            .map_err(|e| io_error(&temp, e))?;
        file.sync_all().map_err(|e| io_error(&temp, e))?;
        verify_directory(state_dir)?;
        if snapshot(registry)? != before {
            return Err(error(
                "WORKSPACE_PLAN_STALE",
                "工作区登记已被修改，请重新预检。",
            ));
        }
        fs::rename(&temp, registry).map_err(|e| io_error(registry, e))?;
        // The atomic rename is the commit point. Some filesystems do not support
        // directory fsync; do not report a post-commit failure and roll back the
        // configuration directories after the registry already points at them.
        let _ = File::open(state_dir).and_then(|d| d.sync_all());
        Ok(())
    })();
    if operation.is_err() {
        let _ = fs::remove_file(&temp);
    }
    operation
}

fn file_identity(meta: &fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        format!("{:?}:{}", meta.created().ok(), meta.len())
    }
}

fn snapshot(path: &Path) -> Result<String, WorkspaceError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(format!("{}:missing", path.display()))
        }
        Err(e) => return Err(io_error(path, e)),
    };
    if meta.file_type().is_symlink() {
        return Err(error(
            "WORKSPACE_CONFLICT",
            format!("{} 不能是符号链接。", path.display()),
        ));
    }
    let mut description = format!(
        "{}:{:?}:{}:{}:{:?}:{:?}",
        path.display(),
        meta.file_type(),
        file_identity(&meta),
        meta.len(),
        meta.modified().ok(),
        meta.permissions()
    );
    if meta.is_file() {
        description.push_str(&digest(&fs::read(path).map_err(|e| io_error(path, e))?));
    } else if meta.is_dir() {
        let mut children = fs::read_dir(path)
            .map_err(|e| io_error(path, e))?
            .map(|entry| {
                let entry = entry.map_err(|e| io_error(path, e))?;
                Ok(format!(
                    "{:?}:{:?}",
                    entry.file_name(),
                    entry.file_type().map_err(|e| io_error(&entry.path(), e))?
                ))
            })
            .collect::<Result<Vec<_>, WorkspaceError>>()?;
        children.sort();
        description.push_str(&children.join("|"));
    } else {
        return Err(error(
            "WORKSPACE_CONFLICT",
            format!("{} 不是普通文件或目录。", path.display()),
        ));
    }
    Ok(digest(description.as_bytes()))
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("workspace_tests.rs");
}
