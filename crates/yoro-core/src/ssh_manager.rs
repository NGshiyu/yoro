//! Import SSH material into a workspace and link it into the user's `~/.ssh`.
//!
//! The operation is intentionally non-destructive: conflicts are rejected
//! during preflight instead of replacing files or links owned by the user.
use crate::components::command_output;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fmt,
    fs::{self, DirBuilder, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshError {
    pub code: String,
    pub message: String,
}

impl fmt::Display for SshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SshError {}

fn error(code: &str, message: impl Into<String>) -> SshError {
    SshError {
        code: code.into(),
        message: message.into(),
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SshFileKind {
    PrivateKey,
    PublicKey,
    Config,
    KnownHosts,
    AuthorizedKeys,
}

impl SshFileKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::PrivateKey => "privateKey",
            Self::PublicKey => "publicKey",
            Self::Config => "config",
            Self::KnownHosts => "knownHosts",
            Self::AuthorizedKeys => "authorizedKeys",
        }
    }

    fn mode(self) -> u32 {
        match self {
            Self::PublicKey | Self::AuthorizedKeys => 0o644,
            _ => 0o600,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedSshFile {
    pub name: String,
    pub kind: &'static str,
    pub source: String,
    pub destination: String,
    pub copied: bool,
    pub linked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshImportResult {
    pub files: Vec<ImportedSshFile>,
    pub hosts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SshConnectivity {
    pub host: String,
    pub status: &'static str,
    pub message: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConnectionInfo {
    pub host: String,
    pub hostname: String,
    pub user: String,
    pub port: String,
    pub command: String,
    pub key_status: &'static str,
    pub key_message: String,
}

const GIT_HOSTS: &[&str] = &["github.com", "gitlab.com", "gitee.com", "bitbucket.org"];

fn uses_git_login(host: &str) -> bool {
    GIT_HOSTS.contains(&host)
        || matches!(
            host,
            "ssh.github.com" | "altssh.gitlab.com" | "altssh.bitbucket.org"
        )
}

/// Maps a web-domain host to its official SSH clone endpoint.
/// Bitbucket is the primary case: the web/API domain is `bitbucket.org`,
/// but SSH clones go through `ssh.bitbucket.org`.
const SSH_ENDPOINT_OVERRIDES: &[(&str, &str)] = &[("bitbucket.org", "ssh.bitbucket.org")];

fn ssh_endpoint_host(host: &str) -> &str {
    SSH_ENDPOINT_OVERRIDES
        .iter()
        .find(|(web, _)| web.eq_ignore_ascii_case(host))
        .map(|(_, ssh)| *ssh)
        .unwrap_or(host)
}

struct PreparedFile {
    source: PathBuf,
    name: String,
    kind: SshFileKind,
    contents: Vec<u8>,
    destination: PathBuf,
    copy_needed: bool,
    link_needed: bool,
}

pub fn import_files(
    local_dir: &Path,
    home: &Path,
    selected: &[PathBuf],
) -> Result<SshImportResult, SshError> {
    #[cfg(not(unix))]
    {
        return Err(error(
            "SSH_UNSUPPORTED_PLATFORM",
            "当前系统尚不支持 SSH 符号链接配置。",
        ));
    }

    if selected.is_empty() {
        return Err(error(
            "SSH_SELECTION_EMPTY",
            "请选择至少一个 SSH 配置文件或密钥。",
        ));
    }
    if selected.len() > 32 {
        return Err(error(
            "SSH_SELECTION_TOO_LARGE",
            "一次最多导入 32 个 SSH 文件。",
        ));
    }
    validate_absolute_directory(local_dir, "本机配置目录")?;
    validate_absolute_directory(home, "用户目录")?;

    let ssh_source_dir = local_dir.join("ssh");
    validate_optional_directory(&ssh_source_dir, "本机 SSH 配置目录")?;
    let ssh_target_dir = home.join(".ssh");
    validate_optional_directory(&ssh_target_dir, "用户 SSH 目录")?;

    let mut names = BTreeSet::new();
    let mut prepared = Vec::with_capacity(selected.len());
    let mut total_bytes = 0_u64;
    for source in selected {
        let metadata = fs::symlink_metadata(source)
            .map_err(|_| error("SSH_SOURCE_INVALID", "选择的 SSH 文件无法读取。"))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(error(
                "SSH_SOURCE_INVALID",
                "选择的 SSH 配置必须是普通文件，不能是目录或符号链接。",
            ));
        }
        if metadata.len() > 4 * 1024 * 1024 {
            return Err(error(
                "SSH_SOURCE_TOO_LARGE",
                "单个 SSH 文件不能超过 4 MiB。",
            ));
        }
        total_bytes = total_bytes.saturating_add(metadata.len());
        if total_bytes > 16 * 1024 * 1024 {
            return Err(error(
                "SSH_SELECTION_TOO_LARGE",
                "本次选择的 SSH 文件总大小不能超过 16 MiB。",
            ));
        }
        let name = safe_file_name(source)?;
        if !names.insert(name.clone()) {
            return Err(error(
                "SSH_DUPLICATE_NAME",
                format!("选择的文件中有重名项：{name}。请只保留一个。"),
            ));
        }
        let contents = fs::read(source).map_err(|_| {
            error(
                "SSH_SOURCE_INVALID",
                format!("无法读取选择的 SSH 文件：{name}。"),
            )
        })?;
        let kind = classify(&name, &contents)?;
        let destination = ssh_source_dir.join(&name);
        let copy_needed = destination_state(&destination, &contents)?;
        let target = ssh_target_dir.join(&name);
        let link_needed = link_state(&target, &destination)?;
        prepared.push(PreparedFile {
            source: source.clone(),
            name,
            kind,
            contents,
            destination,
            copy_needed,
            link_needed,
        });
    }

    // Apply only after every source, destination and link has passed preflight.
    let mut created_dirs = Vec::new();
    let mut created_files = Vec::new();
    let mut created_links = Vec::new();
    let operation = (|| {
        create_private_directory(&ssh_source_dir, &mut created_dirs)?;
        create_private_directory(&ssh_target_dir, &mut created_dirs)?;
        for item in &prepared {
            if item.copy_needed {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(item.kind.mode());
                }
                let mut file = options.open(&item.destination).map_err(|_| {
                    error(
                        "SSH_COPY_FAILED",
                        format!("无法将 {} 复制到本机 SSH 配置目录。", item.name),
                    )
                })?;
                created_files.push(item.destination.clone());
                file.write_all(&item.contents).map_err(|_| {
                    error("SSH_COPY_FAILED", format!("写入 {} 时失败。", item.name))
                })?;
                file.sync_all().map_err(|_| {
                    error("SSH_COPY_FAILED", format!("同步 {} 时失败。", item.name))
                })?;
            }
            set_mode(&item.destination, item.kind.mode())?;
            if item.link_needed {
                let target = ssh_target_dir.join(&item.name);
                if fs::symlink_metadata(&target).is_ok() {
                    return Err(error(
                        "SSH_TARGET_CONFLICT",
                        format!("{} 在导入期间被其他程序修改。", target.display()),
                    ));
                }
                #[cfg(unix)]
                std::os::unix::fs::symlink(&item.destination, &target).map_err(|_| {
                    error(
                        "SSH_LINK_FAILED",
                        format!("无法在 ~/.ssh 中创建 {} 的符号链接。", item.name),
                    )
                })?;
                created_links.push(target);
            }
        }
        Ok(())
    })();
    if let Err(cause) = operation {
        for path in created_links.iter().rev() {
            let _ = fs::remove_file(path);
        }
        for path in created_files.iter().rev() {
            let _ = fs::remove_file(path);
        }
        for path in created_dirs.iter().rev() {
            let _ = fs::remove_dir(path);
        }
        return Err(cause);
    }

    let files = prepared
        .into_iter()
        .map(|item| ImportedSshFile {
            name: item.name,
            kind: item.kind.as_str(),
            source: item.source.display().to_string(),
            destination: item.destination.display().to_string(),
            copied: item.copy_needed,
            linked: item.link_needed,
        })
        .collect();
    let hosts = configured_hosts(local_dir, None)?;
    Ok(SshImportResult { files, hosts })
}

fn validate_absolute_directory(path: &Path, label: &str) -> Result<(), SshError> {
    if !path.is_absolute() {
        return Err(error(
            "SSH_INVALID_PATH",
            format!("{label}必须是绝对路径。"),
        ));
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| error("SSH_INVALID_PATH", format!("{label}不存在。")))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(error(
            "SSH_INVALID_PATH",
            format!("{label}必须是普通目录，不能是文件或符号链接。"),
        ));
    }
    Ok(())
}

fn validate_optional_directory(path: &Path, label: &str) -> Result<(), SshError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(error(
            "SSH_INVALID_PATH",
            format!("{label}必须是普通目录，不能是文件或符号链接。"),
        )),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(error("SSH_INVALID_PATH", format!("无法检查{label}。"))),
    }
}

fn safe_file_name(path: &Path) -> Result<String, SshError> {
    let raw = path
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| error("SSH_INVALID_NAME", "SSH 文件名必须使用 UTF-8。"))?;
    if raw == "."
        || raw == ".."
        || raw.len() > 255
        || raw
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\'))
    {
        return Err(error("SSH_INVALID_NAME", "SSH 文件名不安全。"));
    }
    Ok(raw.to_owned())
}

fn classify(name: &str, contents: &[u8]) -> Result<SshFileKind, SshError> {
    if name == "config" {
        return Ok(SshFileKind::Config);
    }
    if name == "known_hosts" || name.starts_with("known_hosts.") {
        return Ok(SshFileKind::KnownHosts);
    }
    if name == "authorized_keys" {
        return Ok(SshFileKind::AuthorizedKeys);
    }
    let text = String::from_utf8_lossy(contents);
    if name.ends_with(".pub")
        || text.starts_with("ssh-")
        || text.starts_with("ecdsa-")
        || text.starts_with("sk-")
    {
        return Ok(SshFileKind::PublicKey);
    }
    if [
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "-----BEGIN DSA PRIVATE KEY-----",
        "-----BEGIN PRIVATE KEY-----",
    ]
    .iter()
    .any(|header| text.starts_with(header))
    {
        return Ok(SshFileKind::PrivateKey);
    }
    Err(error(
        "SSH_UNSUPPORTED_FILE",
        format!(
            "无法识别 {name}；仅支持 OpenSSH 私钥、公钥、config、known_hosts 和 authorized_keys。"
        ),
    ))
}

fn destination_state(path: &Path, expected: &[u8]) -> Result<bool, SshError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
            if fs::read(path).ok().as_deref() == Some(expected) {
                Ok(false)
            } else {
                Err(error(
                    "SSH_DESTINATION_CONFLICT",
                    format!(
                        "{} 已存在且内容不同。为避免覆盖，请先手动处理该文件。",
                        path.display()
                    ),
                ))
            }
        }
        Ok(_) => Err(error(
            "SSH_DESTINATION_CONFLICT",
            format!("{} 已存在，但不是普通文件。", path.display()),
        )),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(_) => Err(error(
            "SSH_DESTINATION_CONFLICT",
            format!("无法检查 {}。", path.display()),
        )),
    }
}

fn link_state(target: &Path, destination: &Path) -> Result<bool, SshError> {
    match fs::symlink_metadata(target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let link = fs::read_link(target).map_err(|_| {
                error(
                    "SSH_TARGET_CONFLICT",
                    format!("无法读取现有符号链接 {}。", target.display()),
                )
            })?;
            let link = if link.is_absolute() {
                link
            } else {
                target.parent().unwrap_or(Path::new("/")).join(link)
            };
            if same_lexical_path(&link, destination) {
                Ok(false)
            } else {
                Err(error(
                    "SSH_TARGET_CONFLICT",
                    format!(
                        "{} 已指向其他文件。为避免覆盖现有 SSH 配置，请先手动处理。",
                        target.display()
                    ),
                ))
            }
        }
        Ok(_) => Err(error(
            "SSH_TARGET_CONFLICT",
            format!(
                "{} 已存在。为避免覆盖现有 SSH 配置，请先手动处理该文件。",
                target.display()
            ),
        )),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(_) => Err(error(
            "SSH_TARGET_CONFLICT",
            format!("无法检查 {}", target.display()),
        )),
    }
}

fn same_lexical_path(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| {
        let mut result = PathBuf::new();
        for component in path.components() {
            match component {
                std::path::Component::ParentDir => {
                    result.pop();
                }
                std::path::Component::CurDir => {}
                other => result.push(other.as_os_str()),
            }
        }
        result
    };
    normalize(left) == normalize(right)
}

fn create_private_directory(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), SshError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            set_mode(path, 0o700)
        }
        Ok(_) => Err(error(
            "SSH_INVALID_PATH",
            format!("{} 必须是普通目录。", path.display()),
        )),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(path).map_err(|_| {
                error(
                    "SSH_DIRECTORY_FAILED",
                    format!("无法创建目录 {}。", path.display()),
                )
            })?;
            created.push(path.to_path_buf());
            Ok(())
        }
        Err(_) => Err(error(
            "SSH_INVALID_PATH",
            format!("无法检查目录 {}。", path.display()),
        )),
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<(), SshError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|_| {
            error(
                "SSH_PERMISSION_FAILED",
                format!("无法将 {} 的权限设置为 {mode:o}。", path.display()),
            )
        })?;
    }
    Ok(())
}

pub fn configured_hosts(
    local_dir: &Path,
    repository_url: Option<&str>,
) -> Result<Vec<String>, SshError> {
    let mut hosts: BTreeSet<String> = GIT_HOSTS.iter().map(|host| (*host).into()).collect();
    if let Some(host) = repository_url.and_then(repository_host) {
        hosts.insert(host);
    }
    let config = local_dir.join("ssh/config");
    let contents = match fs::read_to_string(&config) {
        Ok(contents) => contents,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => {
            return Err(error(
                "SSH_CONFIG_INVALID",
                "本机 SSH 配置中的 config 文件无法读取。",
            ))
        }
    };
    if contents.len() > 4 * 1024 * 1024 {
        return Err(error("SSH_CONFIG_INVALID", "SSH config 不能超过 4 MiB。"));
    }
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        if !tokens
            .next()
            .is_some_and(|keyword| keyword.eq_ignore_ascii_case("host"))
        {
            continue;
        }
        for host in tokens {
            if valid_host(host) && !host.contains(['*', '?', '[', ']', '!']) {
                hosts.insert(host.to_ascii_lowercase());
            }
        }
    }
    Ok(hosts.into_iter().collect())
}

fn repository_host(value: &str) -> Option<String> {
    repository_target(value).map(|target| target.host)
}

struct RepositoryTarget {
    host: String,
    user: Option<String>,
    port: Option<String>,
}

fn repository_target(value: &str) -> Option<RepositoryTarget> {
    let (authority, port_allowed) = if let Some(rest) = value.strip_prefix("ssh://") {
        (rest.split('/').next()?, true)
    } else {
        if value.contains("://") {
            return None;
        }
        (value.split_once(':')?.0, false)
    };
    let (user, address) = match authority.rsplit_once('@') {
        Some((user, address)) => {
            if user.is_empty()
                || !user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return None;
            }
            (Some(user.to_owned()), address)
        }
        None => (None, authority),
    };
    let (host, port) = if port_allowed {
        match address.split_once(':') {
            Some((host, port)) if port.parse::<u16>().ok().is_some_and(|port| port != 0) => {
                (host, Some(port.to_owned()))
            }
            Some(_) => return None,
            None => (address, None),
        }
    } else {
        (address, None)
    };
    valid_host(host).then(|| RepositoryTarget {
        host: host.to_ascii_lowercase(),
        user,
        port,
    })
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
        })
}

pub fn check_connectivity(
    local_dir: &Path,
    home: &Path,
    repository_url: Option<&str>,
    host: &str,
) -> Result<SshConnectivity, SshError> {
    check_connectivity_with(
        local_dir,
        home,
        repository_url,
        host,
        Path::new("/usr/bin/ssh"),
    )
}

pub fn inspect_connection(
    local_dir: &Path,
    home: &Path,
    repository_url: Option<&str>,
    host: &str,
) -> Result<SshConnectionInfo, SshError> {
    prepare_connection(
        local_dir,
        home,
        repository_url,
        host,
        Path::new("/usr/bin/ssh"),
    )
    .map(|prepared| prepared.info)
}

struct PreparedConnection {
    info: SshConnectionInfo,
    arguments: Vec<String>,
}

fn ssh_options(local_dir: &Path) -> Vec<String> {
    let mut options = [
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=10",
        "-o",
        "StrictHostKeyChecking=accept-new",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let config = local_dir.join("ssh/config");
    if config.is_file() {
        options.extend(["-F".into(), config.to_string_lossy().into_owned()]);
    }
    options
}

fn resolved_config(
    ssh: &Path,
    home: &Path,
    host: &str,
    options: &[String],
) -> Result<Vec<(String, String)>, SshError> {
    let mut command = Command::new(ssh);
    command
        .arg("-G")
        .args(options)
        .arg(host)
        .env("HOME", home)
        .current_dir(home);
    let output = command_output(&mut command, Duration::from_secs(5)).map_err(|_| {
        error(
            "SSH_CONFIG_CHECK_FAILED",
            "无法读取 SSH 配置，请确认 SSH 客户端可运行。",
        )
    })?;
    if !output.success {
        return Err(error(
            "SSH_CONFIG_INVALID",
            format!("SSH 配置无法解析：{}", sanitize_detail(&output.stderr)),
        ));
    }
    Ok(output
        .stdout
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(char::is_whitespace)?;
            Some((key.to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect())
}

fn config_value<'a>(settings: &'a [(String, String)], key: &str) -> Option<&'a str> {
    settings
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn prepare_connection(
    local_dir: &Path,
    home: &Path,
    repository_url: Option<&str>,
    host: &str,
    ssh: &Path,
) -> Result<PreparedConnection, SshError> {
    validate_absolute_directory(local_dir, "本机配置目录")?;
    let host = host.trim().to_ascii_lowercase();
    if !valid_host(&host) {
        return Err(error("SSH_INVALID_HOST", "SSH 主机名格式无效。"));
    }
    if !configured_hosts(local_dir, repository_url)?.contains(&host) {
        return Err(error(
            "SSH_HOST_NOT_CONFIGURED",
            "请选择常见 Git 平台，或先在 SSH config 或远程仓库地址中配置该主机。",
        ));
    }
    // For platforms whose SSH clone endpoint differs from the web domain
    // (e.g. Bitbucket uses ssh.bitbucket.org), resolve the SSH config
    // alias so IdentityFile/HostName match correctly.
    let ssh_alias = ssh_endpoint_host(&host);
    let target = repository_url
        .and_then(repository_target)
        .filter(|target| target.host == host);
    let mut options = ssh_options(local_dir);
    if let Some(port) = target.as_ref().and_then(|target| target.port.as_ref()) {
        options.extend(["-p".into(), port.clone()]);
    }
    let user = if uses_git_login(&host) {
        Some("git".to_owned())
    } else {
        target.as_ref().and_then(|target| target.user.clone())
    };
    if let Some(user) = &user {
        options.extend(["-l".into(), user.clone()]);
    }
    let mut settings = resolved_config(ssh, home, ssh_alias, &options)?;
    // Resolve aliases with OpenSSH so Include, Match, IdentityFile and Port keep
    // their normal semantics. Public Git services always authenticate as git.
    if !uses_git_login(&host)
        && uses_git_login(
            &config_value(&settings, "hostname")
                .unwrap_or(&host)
                .to_ascii_lowercase(),
        )
    {
        if user.is_some() {
            options.truncate(options.len() - 2);
        }
        options.extend(["-l".into(), "git".into()]);
        settings = resolved_config(ssh, home, ssh_alias, &options)?;
    }
    let hostname = config_value(&settings, "hostname")
        .unwrap_or(ssh_alias)
        .to_owned();
    let user = config_value(&settings, "user")
        .ok_or_else(|| error("SSH_CONFIG_INVALID", "SSH 未返回有效的登录用户。"))?
        .to_owned();
    let port = config_value(&settings, "port").unwrap_or("22").to_owned();
    let (key_status, key_message) = key_readiness(home, &host, &settings);
    let mut arguments = vec!["-T".into()];
    arguments.extend(options);
    arguments.push(ssh_alias.to_owned());
    let display = arguments
        .iter()
        .map(|arg| {
            if arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./@=:".contains(c))
            {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Ok(PreparedConnection {
        info: SshConnectionInfo {
            host,
            hostname,
            user,
            port,
            command: format!("ssh {display}"),
            key_status,
            key_message,
        },
        arguments,
    })
}

fn identity_path(
    home: &Path,
    host: &str,
    settings: &[(String, String)],
    value: &str,
) -> Option<PathBuf> {
    let mut path = String::new();
    let mut chars = value.chars();
    while let Some(character) = chars.next() {
        if character == '%' {
            match chars.next()? {
                '%' => path.push('%'),
                'd' => path.push_str(home.to_str()?),
                'n' => path.push_str(host),
                'h' => path.push_str(config_value(settings, "hostname").unwrap_or(host)),
                'r' => path.push_str(config_value(settings, "user")?),
                'p' => path.push_str(config_value(settings, "port").unwrap_or("22")),
                _ => return None,
            }
        } else {
            path.push(character);
        }
    }
    if path.contains("${") || (path.starts_with('~') && !path.starts_with("~/")) {
        return None;
    }
    Some(if let Some(relative) = path.strip_prefix("~/") {
        home.join(relative)
    } else {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            path
        } else {
            home.join(path)
        }
    })
}

fn key_readiness(home: &Path, host: &str, settings: &[(String, String)]) -> (&'static str, String) {
    let mut public_identity = false;
    let mut uncertain = false;
    for (_, identity) in settings.iter().filter(|(name, _)| name == "identityfile") {
        if identity == "none" {
            continue;
        }
        let Some(path) = identity_path(home, host, settings, identity) else {
            uncertain = true;
            continue;
        };
        match fs::File::open(&path) {
            Ok(file) => {
                let mut header = Vec::new();
                if file.take(256).read_to_end(&mut header).is_err() {
                    uncertain = true;
                    continue;
                }
                let header = String::from_utf8_lossy(&header);
                if header.starts_with("-----BEGIN ") && header.contains("PRIVATE KEY-----") {
                    return (
                        "available",
                        "已检测到 SSH 私钥。加密私钥需要先在 SSH agent 中解锁。".into(),
                    );
                }
                if header.starts_with("ssh-")
                    || header.starts_with("ecdsa-")
                    || header.starts_with("sk-")
                {
                    public_identity = true;
                } else if !header.is_empty() {
                    uncertain = true;
                }
            }
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => {
                public_identity |= path
                    .with_file_name(format!(
                        "{}.pub",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ))
                    .is_file();
            }
            Err(_) => uncertain = true,
        }
    }
    if config_value(settings, "pkcs11provider").is_some_and(|value| value != "none") {
        uncertain = true;
    }
    if config_value(settings, "identitiesonly") != Some("yes") || public_identity {
        let mut agent = Command::new("/usr/bin/ssh-add");
        agent.arg("-l").env("HOME", home);
        let socket = config_value(settings, "identityagent");
        if socket != Some("none") {
            if let Some(socket) = socket.filter(|socket| *socket != "SSH_AUTH_SOCK") {
                if let Some(variable) = socket.strip_prefix('$') {
                    if let Some(value) = std::env::var_os(variable) {
                        agent.env("SSH_AUTH_SOCK", value);
                    } else {
                        agent.env_remove("SSH_AUTH_SOCK");
                    }
                } else if let Some(path) = identity_path(home, host, settings, socket) {
                    agent.env("SSH_AUTH_SOCK", path);
                } else {
                    uncertain = true;
                    agent.env_remove("SSH_AUTH_SOCK");
                }
            }
            match command_output(&mut agent, Duration::from_secs(3)) {
                Ok(output) if output.success && !output.stdout.trim().is_empty() => {
                    return ("available", "已检测到 SSH agent 中的密钥。".into());
                }
                Err(_) => uncertain = true,
                _ => {}
            }
        }
    }
    if uncertain {
        (
            "unknown",
            "暂时无法确认密钥是否可用，可以继续检测；请检查 IdentityFile、密钥权限或 SSH agent。"
                .into(),
        )
    } else {
        ("missing", "未检测到该主机可用的 SSH 密钥。请通过“SSH配置导入”导入私钥和 config，或将密钥加载到 SSH agent；仅导入 config、known_hosts 或公钥不能完成认证。".into())
    }
}

fn check_connectivity_with(
    local_dir: &Path,
    home: &Path,
    repository_url: Option<&str>,
    host: &str,
    ssh: &Path,
) -> Result<SshConnectivity, SshError> {
    let prepared = prepare_connection(local_dir, home, repository_url, host, ssh)?;
    if prepared.info.key_status == "missing" {
        return Ok(SshConnectivity {
            host: prepared.info.host,
            status: "keyMissing",
            message: "未配置可用于此主机的 SSH 密钥。".into(),
            detail: prepared.info.key_message,
        });
    }
    let mut command = Command::new(ssh);
    command
        .args(&prepared.arguments)
        .env("HOME", home)
        .current_dir(home);
    let output = command_output(&mut command, Duration::from_secs(15));
    let (code, success, stdout, stderr) = match output {
        Ok(output) => (0, output.success, output.stdout, output.stderr),
        Err(message) => (124, false, String::new(), message),
    };
    Ok(classify_connectivity(
        prepared.info.host,
        code,
        success,
        &stdout,
        &stderr,
    ))
}

fn classify_connectivity(
    host: String,
    code: i32,
    success: bool,
    stdout: &str,
    stderr: &str,
) -> SshConnectivity {
    let detail = sanitize_detail(&format!("{stdout}\n{stderr}"));
    let lower = detail.to_ascii_lowercase();
    let authenticated = lower.contains("successfully authenticated")
        || lower.contains("you've successfully authenticated")
        || lower.contains("you've successfully logged in")
        || lower.contains("welcome to gitlab,")
        || lower.contains("authenticated via ssh key");
    if success || authenticated {
        return SshConnectivity {
            host,
            status: "connected",
            message: "SSH 连通且认证成功。".into(),
            detail,
        };
    }
    let (status, message) = if lower.contains("permission denied") {
        (
            "authFailed",
            "SSH 网络可达，但密钥认证未通过。请确认公钥已添加到该平台，config 选中了对应私钥，且加密私钥已在 SSH agent 中解锁。",
        )
    } else if lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
    {
        (
            "hostKeyFailed",
            "SSH 主机密钥校验失败，请检查 known_hosts。",
        )
    } else if lower.contains("could not resolve hostname") {
        ("dnsFailed", "无法解析 SSH 主机名，请检查网络或 DNS。")
    } else if lower.contains("timed out") || code == 124 {
        ("timeout", "SSH 连接超时，请检查网络或防火墙。")
    } else if lower.contains("connection refused") {
        ("refused", "SSH 连接被拒绝，请检查端口和服务状态。")
    } else {
        ("failed", "SSH 连接未成功，请查看检查详情。")
    };
    SshConnectivity {
        host,
        status,
        message: message.into(),
        detail,
    }
}

fn sanitize_detail(value: &str) -> String {
    let normalized = strip_ansi_sequences(value).replace("\r\n", "\n");
    normalized
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(20)
        .map(|line| line.chars().take(500).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_ansi_sequences(value: &str) -> String {
    let mut characters = value.chars().peekable();
    let mut cleaned = String::with_capacity(value.len());
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            cleaned.push(character);
            continue;
        }
        match characters.peek() {
            Some('[') => {
                characters.next();
                for c in characters.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                characters.next();
                let mut previous_was_escape = false;
                for c in characters.by_ref() {
                    if c == '\u{07}' {
                        break;
                    }
                    if previous_was_escape && c == '\\' {
                        break;
                    }
                    previous_was_escape = c == '\u{1b}';
                }
            }
            _ => {}
        }
    }
    cleaned
}

#[cfg(all(test, yoro_internal_tests, unix))]
mod tests {
    include!("ssh_manager_tests.rs");
}
