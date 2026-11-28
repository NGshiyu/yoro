use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub const SHELL_BLOCK_START: &str = "# >>> yoro terminal path >>>";
pub const SHELL_BLOCK_END: &str = "# <<< yoro terminal path <<<";
pub const SHELL_BLOCK: &str = r#"# >>> yoro terminal path >>>
# Managed by yoro. Keep user-specific shell setup outside this block.
if [ -d "/home/linuxbrew/.linuxbrew/bin" ]; then
  case ":$PATH:" in
    *":/home/linuxbrew/.linuxbrew/bin:"*) ;;
    *) export PATH="/home/linuxbrew/.linuxbrew/bin:/home/linuxbrew/.linuxbrew/sbin:$PATH" ;;
  esac
fi
case ":$PATH:" in
  *":$HOME/.yoro/bin:"*) ;;
  *) export PATH="$HOME/.yoro/bin:$PATH" ;;
esac
# <<< yoro terminal path <<<"#;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalPathState {
    pub ready: bool,
    pub managed_executable: Option<String>,
    pub issue: Option<String>,
}

pub fn managed_bin(home: &Path) -> PathBuf {
    home.join(".yoro/bin")
}

pub fn managed_command(home: &Path, command_name: &str) -> PathBuf {
    managed_bin(home).join(command_name)
}

#[cfg(unix)]
extern "C" { fn geteuid() -> u32; }

pub fn inspect(home: &Path, command_name: &str, executable: &Path) -> TerminalPathState {
    inspect_for_os(home, command_name, executable, std::env::consts::OS)
}

pub(crate) fn inspect_for_os(
    home: &Path,
    command_name: &str,
    executable: &Path,
    os: &str,
) -> TerminalPathState {
    if is_standard_terminal_directory(executable) && !matches!(command_name, "brew" | "mise") {
        return TerminalPathState {
            ready: true,
            managed_executable: None,
            issue: None,
        };
    }

    probe_in_shell(home, command_name, executable, os, &std::env::var("SHELL").unwrap_or_default())
}

fn probe_in_shell(home: &Path, command_name: &str, executable: &Path, os: &str, shell: &str) -> TerminalPathState {
    let unknown = || TerminalPathState { ready: false, managed_executable: None, issue: Some(format!("未能验证当前用户终端中的 {command_name}。")) };
    // Never load a login profile with elevated privileges.
    #[cfg(unix)]
    if unsafe { geteuid() } == 0 { return unknown(); }
    let managed = managed_command(home, command_name);
    let shell = match shell {
        "/bin/bash" | "/usr/bin/bash" | "/bin/zsh" | "/usr/bin/zsh" => shell,
        "" if os == "macos" => "/bin/zsh",
        "" => "/bin/bash",
        _ => return TerminalPathState { ready: false, managed_executable: None, issue: Some(format!("未验证当前 shell 中的 {command_name}。")) },
    };
    let mut probe = std::process::Command::new(shell);
    probe.args([if os == "macos" { "-lic" } else { "-ic" }, r#"command -v "$1" >/dev/null && "$1" --version >/dev/null && printf '\nyoro-path-ok\n'"#, "yoro-path-check", command_name])
        .env("HOME", home).env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").current_dir(home);
    let checked = crate::components::command_output(&mut probe, std::time::Duration::from_secs(4));
    let ready = checked.as_ref().is_ok_and(|out| out.success && out.stdout.lines().any(|line| line == "yoro-path-ok"));
    TerminalPathState {
        ready,
        managed_executable: symlink_targets(&managed, executable).then(|| managed.display().to_string()),
        issue: (!ready).then(|| format!("未能在新终端运行 {command_name} --version。")),
    }
}

pub fn configure(home: &Path, command_name: &str, executable: &Path) -> Result<PathBuf, String> {
    configure_for_os(home, command_name, executable, std::env::consts::OS)
}

pub(crate) fn configure_for_os(
    home: &Path,
    command_name: &str,
    executable: &Path,
    os: &str,
) -> Result<PathBuf, String> {
    validate_command_name(command_name)?;
    let executable = fs::canonicalize(executable)
        .map_err(|error| format!("无法读取已安装的命令 {}：{error}", executable.display()))?;
    let metadata =
        fs::metadata(&executable).map_err(|error| format!("无法检查已安装的命令：{error}"))?;
    if !metadata.is_file() || !is_executable(&metadata) {
        return Err(format!(
            "{} 不是可执行文件，无法配置终端命令。",
            executable.display()
        ));
    }

    // brew derives its repository from its invocation path, not the resolved symlink.
    let native_brew = Path::new("/home/linuxbrew/.linuxbrew/bin/brew");
    if os == "linux" && command_name == "brew" && fs::canonicalize(native_brew).ok().as_ref() == Some(&executable) {
        for profile in shell_profiles_for(home, os) {
            ensure_shell_profile(&profile)?;
        }
        let old = managed_command(home, command_name);
        if fs::read_link(&old).ok().as_deref() == Some(native_brew) {
            fs::remove_file(&old).map_err(|error| format!("无法移除旧 brew 链接：{error}"))?;
        }
        return Ok(native_brew.to_path_buf());
    }
    let directory = managed_bin(home);
    create_private_directory(&directory)?;
    let target = directory.join(command_name);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let current = fs::canonicalize(&target)
                .map_err(|error| format!("无法读取现有命令链接：{error}"))?;
            if current != executable {
                return Err(format!(
                    "{} 已指向其他程序。为避免覆盖，yoro 未修改该链接。",
                    target.display()
                ));
            }
        }
        Ok(metadata) if metadata.is_file() && is_executable(&metadata) => {
            // Preserve an existing executable, but still expose the managed
            // directory in new shells.
        }
        Ok(_) => {
            return Err(format!(
                "{} 已存在且不是 yoro 可安全复用的命令；为避免覆盖，配置已停止。",
                target.display()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            create_symlink(&executable, &target)?;
        }
        Err(error) => return Err(format!("无法检查终端命令目标：{error}")),
    }

    for profile in shell_profiles_for(home, os) {
        ensure_shell_profile(&profile)?;
    }
    Ok(target)
}

fn validate_command_name(command_name: &str) -> Result<(), String> {
    if command_name.is_empty()
        || !command_name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("终端命令名包含不支持的字符。".into());
    }
    Ok(())
}

pub(crate) fn shell_profiles_for(home: &Path, os: &str) -> Vec<PathBuf> {
    if os == "macos" {
        return vec![home.join(".zprofile"), home.join(".zshrc")];
    }
    let mut profiles = vec![
        home.join(".profile"),
        home.join(".bashrc"),
        home.join(".zprofile"),
        home.join(".zshrc"),
    ];
    let bash_profile = home.join(".bash_profile");
    if bash_profile.exists() {
        profiles.push(bash_profile);
    }
    profiles
}

fn is_standard_terminal_directory(executable: &Path) -> bool {
    let Some(parent) = executable.parent() else {
        return false;
    };
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin", "/usr/local/bin"]
        .iter()
        .any(|directory| parent == Path::new(directory))
}

fn symlink_targets(link: &Path, executable: &Path) -> bool {
    fs::symlink_metadata(link).is_ok_and(|metadata| metadata.file_type().is_symlink())
        && fs::canonicalize(link).is_ok_and(|current| current == executable)
}


fn ensure_shell_profile(path: &Path) -> Result<(), String> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("无法读取 {}：{error}", path.display())),
    };
    let replacement = match content.find(SHELL_BLOCK_START) {
        Some(start) => {
            let relative_end = content[start..].find(SHELL_BLOCK_END).ok_or_else(|| {
                format!(
                    "{} 中 yoro PATH 标记不完整；为避免破坏原配置，未写入。",
                    path.display()
                )
            })?;
            let end = start + relative_end + SHELL_BLOCK_END.len();
            format!("{}{}{}", &content[..start], SHELL_BLOCK, &content[end..])
        }
        None if content.contains(SHELL_BLOCK_END) => {
            return Err(format!(
                "{} 中 yoro PATH 标记不完整；为避免破坏原配置，未写入。",
                path.display()
            ));
        }
        None => {
            let separator = if content.is_empty() || content.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            format!("{content}{separator}{SHELL_BLOCK}\n")
        }
    };
    if replacement == content {
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        create_private_directory(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("无法写入 {}：{error}", path.display()))?;
    file.write_all(replacement.as_bytes())
        .map_err(|error| format!("无法写入 {}：{error}", path.display()))
}

fn create_private_directory(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|error| format!("无法创建 {}：{error}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("无法设置 {} 的权限：{error}", path.display()))?;
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    true
}

#[cfg(unix)]
fn create_symlink(source: &Path, target: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(source, target)
        .map_err(|error| format!("无法创建终端命令链接：{error}"))
}

#[cfg(not(unix))]
fn create_symlink(_source: &Path, _target: &Path) -> Result<(), String> {
    Err("当前系统暂不支持自动配置终端命令。".into())
}

#[cfg(all(test, yoro_internal_tests, unix))]
mod tests {
    include!("terminal_path_tests.rs");
}
