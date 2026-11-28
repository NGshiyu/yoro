use crate::{
    components::{self, command_output, Component, InstallMethod, ToolState},
    terminal_path,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn install_dependency(
    requested: Component,
    method: InstallMethod,
    state: &ToolState,
) -> Option<Component> {
    if cfg!(target_os = "macos") {
        let needs_developer_tools = match (requested, method) {
            (Component::Brew | Component::Mise | Component::Python3, InstallMethod::Homebrew) => {
                true
            }
            _ => false,
        };
        if needs_developer_tools
            && components::inspect_tool(Component::CommandLineTools).status != "ready"
        {
            return Some(Component::CommandLineTools);
        }
    }
    // Python.org's signed macOS package is independent of Apple's developer
    // tools. Do not redirect that option merely because /usr/bin/python3 is a stub.
    if requested == Component::Python3 && method == InstallMethod::Official {
        return Some(Component::Python3);
    }
    state.prerequisite.or(Some(requested))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallJob {
    pub id: String,
    pub component: Component,
    #[serde(default)]
    pub method: InstallMethod,
    pub status: String,
    pub message: String,
    pub log_path: String,
    pub log_tail: String,
    pub started_at: u64,
    pub exit_code: Option<i32>,
}

impl InstallJob {
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "running" | "waiting")
    }
}

fn root(state: &Path) -> PathBuf {
    state.join("component-installs")
}

fn persist(state: &Path, job: &InstallJob) -> Result<(), String> {
    let directory = root(state);
    let staging = directory.join("current.tmp");
    let mut file = private_file(&staging, false)?;
    file.write_all(&serde_json::to_vec(job).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(staging, directory.join("current.json")).map_err(|e| e.to_string())
}

fn private_file(path: &Path, create_new: bool) -> Result<fs::File, String> {
    let mut options = OpenOptions::new();
    options.write(true);
    if create_new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|error| error.to_string())
}

pub fn current(state: &Path) -> Result<Option<InstallJob>, String> {
    let file = root(state).join("current.json");
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("无法读取安装记录：{error}")),
    };
    let mut job: InstallJob =
        serde_json::from_slice(&bytes).map_err(|e| format!("安装记录无效：{e}"))?;
    if job.id.is_empty()
        || !job
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("安装记录中的任务编号无效".into());
    }
    let directory = root(state).join(&job.id);
    if job.active() {
        let result = fs::read_to_string(directory.join("exit-code"))
            .ok()
            .and_then(|value| value.trim().parse::<i32>().ok());
        if let Some(code) = result {
            job.exit_code = Some(code);
            if code != 0 {
                job.status = "failed".into();
                job.message = match fs::read_to_string(directory.join("prefix-error")).as_deref().map(str::trim) {
                    Ok("69") => "无法打开系统认证终端，请在图形会话中重试。".into(),
                    Ok("77") => "未获得管理员授权，请检查 sudo 权限后重试。".into(),
                    Ok("78") => "缺少可用的 /usr/bin/setpriv，请安装 util-linux 后重试。".into(),
                    Ok("130") => "认证已取消，可重新点击安装。".into(),
                    Ok("73") => "无法安全创建 Homebrew 目录，请检查路径及属主。".into(),
                    _ => format!("安装命令失败（退出码 {code}）。请查看安装日志后重试。"),
                };
            } else {
                let detected = components::inspect_tool(job.component);
                if detected.status == "ready" {
                    job.status = "succeeded".into();
                    job.message = format!("{} 已安装并通过运行检查。", job.component.name());
                } else if cfg!(target_os = "macos")
                    && matches!(job.component, Component::Git | Component::CommandLineTools)
                {
                    job.status = "waiting".into();
                    job.message = "已打开 Apple 安装窗口，等待系统安装完成。".into();
                } else {
                    job.status = "failed".into();
                    job.message = format!(
                        "安装命令已结束，但 {} 仍无法运行。请查看日志。",
                        job.component.name()
                    );
                }
            }
        } else if let Ok(pid) = fs::read_to_string(directory.join("pid")) {
            if let Ok(pid) = pid.trim().parse::<u32>() {
                let alive = Command::new("/bin/kill")
                    .args(["-0", &pid.to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !alive {
                    job.status = "failed".into();
                    job.message = "安装进程已退出，尚未确认安装成功。请检查组件状态后重试。".into();
                }
            }
        } else if now().saturating_sub(job.started_at) > 90 {
            job.status = "failed".into();
            job.message = "终端安装任务未启动，请重新点击安装。".into();
        }
        // Apple owns its installation UI; closing it must not permanently block other tools.
        if job.status == "waiting" && now().saturating_sub(job.started_at) > 3600 {
            job.status = "failed".into();
            job.message = "未检测到 Apple 命令行工具安装完成。可重新发起安装。".into();
        }
        persist(state, &job)?;
    }
    job.log_tail = read_tail(&directory.join("install.log"));
    Ok(Some(job))
}

pub fn start(
    component: Component,
    method: InstallMethod,
    home: &Path,
    state: &Path,
) -> Result<InstallJob, String> {
    start_with_origin(component, method, home, state, InstallOrigin::Cli)
}

pub enum InstallOrigin {
    Cli,
    Desktop,
}

pub fn start_with_origin(
    component: Component,
    method: InstallMethod,
    home: &Path,
    state: &Path,
    origin: InstallOrigin,
) -> Result<InstallJob, String> {
    let requested = component;
    if !requested.install_methods().contains(&method) {
        return Err(format!(
            "{} 不支持所选的安装方式，请重新选择。",
            requested.name()
        ));
    }
    let requested_tool = components::inspect_tool(requested);
    let component =
        install_dependency(requested, method, &requested_tool).ok_or("无法确定要安装的组件。")?;
    let directory = root(state);
    components::private_directory(&directory)?;
    let lock_path = directory.join("start.lock");
    let _lock_file = private_file(&lock_path, true)
        .map_err(|_| "另一个安装请求正在启动，请稍后重试。".to_string())?;
    struct Lock(PathBuf);
    impl Drop for Lock {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _lock = Lock(lock_path);
    if current(state)?.is_some_and(|job| job.status == "running") {
        return Err("已有组件正在安装，请先完成当前安装。".into());
    }
    let tool = components::inspect_tool(component);
    if !tool.install_supported {
        return Err("当前系统尚不支持此组件的一键安装，请使用组件官网的安装说明。".into());
    }
    let terminal_repaired = if tool.status == "ready"
        && matches!(
            component,
            Component::Git | Component::Brew | Component::Mise | Component::Python3
        ) {
        let executable = tool
            .executable
            .as_deref()
            .ok_or("组件已运行，但 yoro 无法读取其可执行文件路径。")?;
        let terminal = terminal_path::inspect(home, component.name(), Path::new(executable));
        if terminal.ready {
            false
        } else {
            terminal_path::configure(home, component.name(), Path::new(executable))?;
            true
        }
    } else {
        false
    };
    let effective_method = if component != requested {
        component.default_install_method_for(std::env::consts::OS)
    } else {
        method
    };
    let started_at = now();
    let id = format!(
        "{}-{}",
        component.name(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
    );
    let job_dir = directory.join(&id);
    components::private_directory(&job_dir)?;
    let mut job = InstallJob {
        id,
        component,
        method: effective_method,
        status: if tool.status == "ready" {
            "succeeded"
        } else {
            "running"
        }
        .into(),
        message: if tool.status == "ready" {
            if terminal_repaired {
                "组件已可用；yoro 已将它加入新终端的 PATH。".into()
            } else {
                "组件已可用，无需重复安装。".into()
            }
        } else if component != requested {
            format!(
                "{} 需要 Apple 命令行工具，先完成前置工具安装。{}",
                requested.name(),
                component.install_hint(InstallMethod::Official)
            )
        } else {
            component.install_hint(effective_method).into()
        },
        log_path: job_dir.join("install.log").display().to_string(),
        log_tail: String::new(),
        started_at,
        exit_code: None,
    };
    if tool.status == "ready" {
        persist(state, &job)?;
        return Ok(job);
    }
    let script_path = job_dir.join("install.command");
    let script = installation_script(component, effective_method, home, &job_dir)?;
    private_file(&script_path, true)?
        .write_all(script.as_bytes())
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script_path, fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    persist(state, &job)?;
    let use_macos_terminal = cfg!(target_os = "macos")
        && !(component == Component::Git
            || (component == Component::CommandLineTools && tool.install_label != "修复路径"));
    let launched = if !use_macos_terminal {
        Command::new("/bin/bash")
            .arg(&script_path)
            .env("YORO_INSTALL_ORIGIN", match origin {
                InstallOrigin::Cli => "cli",
                InstallOrigin::Desktop => "desktop",
            })
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|mut child| {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            })
            .map_err(|e| e.to_string())
    } else {
        let mut command = Command::new("/usr/bin/open");
        command.args(["-a", "Terminal"]).arg(&script_path);
        command_output(&mut command, Duration::from_secs(10)).and_then(|output| {
            if output.success {
                Ok(())
            } else {
                Err(output.stderr)
            }
        })
    };
    if let Err(error) = launched {
        job.status = "failed".into();
        job.message = format!("无法启动官方安装程序：{error}");
        persist(state, &job)?;
    }
    Ok(job)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn quote(path: &Path) -> Result<String, String> {
    let value = path.to_str().ok_or("安装路径必须为有效的 UTF-8")?;
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}

const BREW_INSTALL: &str = r#"
run_homebrew_installer
"#;

const SHELL_HELPERS: &str = concat!(include_str!("linux_homebrew.sh"), r#"
YORO_BIN_DIR="${YORO_BIN_DIR:-$HOME/.yoro/bin}"

find_homebrew() {
  for candidate in /home/linuxbrew/.linuxbrew/bin/brew /opt/homebrew/bin/brew /usr/local/bin/brew; do
    if [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

check_linux_homebrew_prereqs() {
  if [ "$(uname -s)" != "Linux" ]; then
    return 0
  fi
  missing=""
  for req in curl git file ps make; do
    if ! command -v "$req" >/dev/null 2>&1; then
      missing="${missing:+$missing }$req"
    fi
  done
  if ! command -v cc >/dev/null 2>&1 && ! command -v gcc >/dev/null 2>&1 && ! command -v clang >/dev/null 2>&1; then
    missing="${missing:+$missing }cc/gcc"
  fi
  if [ -n "$missing" ]; then
    printf 'yoro: 缺少 Homebrew on Linux 前置命令：%s\n' "$missing" >&2
    printf 'yoro: Debian/Ubuntu 请先在终端执行：sudo apt-get install build-essential procps curl file git\n' >&2
    printf 'yoro: Fedora/RHEL 请先在终端执行：sudo dnf group install development-tools && sudo dnf install procps-ng curl file git\n' >&2
    exit 1
  fi

}

run_homebrew_installer() {
  check_linux_homebrew_prereqs || return $?
  if [ "$(uname -s)" = Linux ]; then
    if [[ ! -x /usr/bin/setpriv ]] || ! /usr/bin/setpriv --no-new-privs /bin/true; then
      printf '%s\n' '缺少可用的 /usr/bin/setpriv，请安装 util-linux 后重试。' >&2
      printf '%s\n' 78 > "$YORO_INSTALL_DIR/prefix-error"
      return 78
    fi
    prepare_linuxbrew || { status=$?; printf '%s\n' "$status" > "$YORO_INSTALL_DIR/prefix-error"; return "$status"; }
  fi
  curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --max-time 180 \
    https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh \
    -o "$YORO_INSTALL_DIR/homebrew-install.sh" || return $?
  if [ "$(uname -s)" = "Linux" ]; then
    unset INTERACTIVE
    HOMEBREW_NO_SUDO=1 NONINTERACTIVE=1 /usr/bin/setpriv --no-new-privs /bin/bash "$YORO_INSTALL_DIR/homebrew-install.sh"
  else
    /bin/bash "$YORO_INSTALL_DIR/homebrew-install.sh"
  fi
}

ensure_homebrew() {
  if brew_bin="$(find_homebrew)"; then
    printf '%s\n' "$brew_bin"
    return 0
  fi
  printf '%s\n' '未找到 Homebrew，开始运行 Homebrew 官方安装脚本。' >&2
  run_homebrew_installer >&2 || return $?
  find_homebrew
}

ensure_yoro_shell_path() {
  if ! /bin/mkdir -p "$YORO_BIN_DIR"; then
    printf 'yoro: 无法创建终端命令目录 %s。\n' "$YORO_BIN_DIR" >&2
    exit 1
  fi
  /bin/chmod 700 "$YORO_BIN_DIR"
  if [ "$(uname -s)" = "Darwin" ]; then
    set -- "$HOME/.zprofile" "$HOME/.zshrc"
  else
    set -- "$HOME/.profile" "$HOME/.bashrc" "$HOME/.zprofile" "$HOME/.zshrc"
    if [ -f "$HOME/.bash_profile" ]; then
      set -- "$@" "$HOME/.bash_profile"
    fi
  fi
  for shell_profile in "$@"; do
    if grep -Fq '# >>> yoro terminal path >>>' "$shell_profile" 2>/dev/null; then
      if ! grep -Fq '# <<< yoro terminal path <<<' "$shell_profile" 2>/dev/null; then
        printf 'yoro: %s 中 yoro PATH 标记不完整；为避免破坏原配置，未写入。\n' \
          "$shell_profile" >&2
        exit 1
      fi
      continue
    fi
    if grep -Fq '# <<< yoro terminal path <<<' "$shell_profile" 2>/dev/null; then
      printf 'yoro: %s 中 yoro PATH 标记不完整；为避免破坏原配置，未写入。\n' \
        "$shell_profile" >&2
      exit 1
    fi
    printf '\n' >> "$shell_profile"
    /bin/cat >> "$shell_profile" <<'YORO_TERMINAL_PATH'
# >>> yoro terminal path >>>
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
# <<< yoro terminal path <<<
YORO_TERMINAL_PATH
  done
  printf 'yoro: 已将 %s 加入新终端的 PATH。\n' "$YORO_BIN_DIR"
}

publish_command() {
  command_name="$1"
  command_source="$2"
  command_target="$YORO_BIN_DIR/$command_name"
  ensure_yoro_shell_path
  if [ ! -x "$command_source" ]; then
    printf 'yoro: 未找到可执行文件 %s，无法发布终端命令。\n' "$command_source" >&2
    exit 1
  fi
  if [ "$command_name" = brew ] && [ "$command_source" = /home/linuxbrew/.linuxbrew/bin/brew ]; then
    if [ -L "$command_target" ] && [ "$(readlink "$command_target")" = "$command_source" ]; then
      /bin/rm -- "$command_target" || return 1
    fi
    return 0
  fi
  if [ -e "$command_target" ] || [ -L "$command_target" ]; then
    if [ -L "$command_target" ] && [ "$(readlink "$command_target")" = "$command_source" ]; then
      printf 'yoro: 终端命令已发布：%s\n' "$command_target"
      return 0
    fi
    if [ -x "$command_target" ]; then
      printf 'yoro: 保留已有命令 %s；新终端可直接调用 %s。\n' \
        "$command_target" "$command_name"
      return 0
    fi
    printf 'yoro: %s 已存在但不可执行；为避免覆盖，未修改该路径。\n' \
      "$command_target" >&2
    exit 1
  fi
  /bin/ln -s "$command_source" "$command_target"
  printf 'yoro: 已发布终端命令 %s -> %s\n' "$command_target" "$command_source"
}
"#);

const MISE_OFFICIAL: &str = r#"
curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --max-time 180 \
  https://mise.run -o "$YORO_INSTALL_DIR/mise-install.sh"
/bin/sh "$YORO_INSTALL_DIR/mise-install.sh"
mise_bin="$HOME/.local/bin/mise"
if [ ! -x "$mise_bin" ]; then
  mise_bin="$(command -v mise || true)"
fi
publish_command mise "$mise_bin"
"#;

const PYTHON_OFFICIAL: &str = r#"
/usr/bin/curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --max-time 180 \
  https://www.python.org/ftp/python/ -o "$YORO_INSTALL_DIR/python-index.html"
python_version="$(
  /usr/bin/sed -nE 's#.*href="([0-9]+\.[0-9]+\.[0-9]+)/".*#\1#p' \
    "$YORO_INSTALL_DIR/python-index.html" | /usr/bin/sort -V | /usr/bin/tail -n 1
)"
if [ -z "$python_version" ]; then
  printf '%s\n' '无法从 Python.org 解析最新稳定版本。' >&2
  exit 1
fi
python_package="$YORO_INSTALL_DIR/python-$python_version-macos11.pkg"
/usr/bin/curl --proto '=https' --tlsv1.2 -fL --connect-timeout 20 --max-time 900 \
  "https://www.python.org/ftp/python/$python_version/python-$python_version-macos11.pkg" \
  -o "$python_package"
/usr/sbin/pkgutil --check-signature "$python_package" \
  > "$YORO_INSTALL_DIR/python-signature.txt"
if ! /usr/bin/grep -q 'Python Software Foundation' "$YORO_INSTALL_DIR/python-signature.txt"; then
  printf '%s\n' 'Python 安装包签名未由 Python Software Foundation 签发，已停止安装。' >&2
  exit 1
fi
/usr/bin/sudo /usr/sbin/installer -pkg "$python_package" -target /
python_bin="/Library/Frameworks/Python.framework/Versions/Current/bin/python3"
publish_command python3 "$python_bin"
"#;

fn homebrew_formula_body(formula: &str, command: &str) -> String {
    format!(
        "brew_bin=\"$(ensure_homebrew)\"\n\"$brew_bin\" install {formula}\nprefix=\"$(\"$brew_bin\" --prefix {formula})\"\npublish_command {command} \"$prefix/bin/{command}\"\n"
    )
}

pub fn installation_script(
    component: Component,
    method: InstallMethod,
    home: &Path,
    directory: &Path,
) -> Result<String, String> {
    installation_script_for_os(std::env::consts::OS, component, method, home, directory)
}

pub(crate) fn installation_script_for_os(
    os: &str,
    component: Component,
    method: InstallMethod,
    home: &Path,
    directory: &Path,
) -> Result<String, String> {
    if !component.install_methods_for(os).contains(&method) {
        return Err("组件不支持所选的安装方式。".into());
    }
    let body = match (component, method) {
        (Component::YoroCli, _) => return Err("yoro CLI 随应用分发，无需单独安装。".into()),
        (Component::CommandLineTools, _) => {
            if components::inspect_tool(component).install_label == "修复路径" {
                "/usr/bin/sudo /usr/bin/xcode-select --switch /Library/Developer/CommandLineTools\n"
                    .into()
            } else {
                "/usr/bin/xcode-select --install\n".into()
            }
        }
        (Component::Git, InstallMethod::Homebrew) => homebrew_formula_body("git", "git"),
        (Component::Git, _) => "/usr/bin/xcode-select --install\n".to_string(),
        (Component::Brew, _) => {
            format!("{BREW_INSTALL}\nbrew_bin=\"$(find_homebrew)\"\npublish_command brew \"$brew_bin\"\n")
        }
        (Component::Mise, InstallMethod::Official) => MISE_OFFICIAL.to_string(),
        (Component::Mise, InstallMethod::Homebrew) => homebrew_formula_body("mise", "mise"),
        (Component::Python3, InstallMethod::Official) => PYTHON_OFFICIAL.to_string(),
        (Component::Python3, InstallMethod::Homebrew) => homebrew_formula_body("python", "python3"),
    };
    Ok(format!(
        r#"#!/bin/bash
set -Eeuo pipefail
umask 077
YORO_INSTALL_DIR={}
export PATH={}/.local/bin:/home/linuxbrew/.linuxbrew/bin:/home/linuxbrew/.linuxbrew/sbin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
export HOMEBREW_NO_ANALYTICS=1
{}
if [[ ${{1:-}} == --prepare-linuxbrew ]]; then
  run_brew_auth_attempt "${{2:-}}"
  exit $?
fi
printf '%s\n' "$$" > "$YORO_INSTALL_DIR/pid"
trap 'code=$?; printf "%s\n" "$code" > "$YORO_INSTALL_DIR/exit-code"; exit "$code"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
exec > >(tee -a "$YORO_INSTALL_DIR/install.log") 2>&1
printf '%s\n' 'yoro: {}'
{}
printf '%s\n' '安装命令已结束。请返回 yoro 查看运行检查结果。'
"#,
        quote(directory)?,
        quote(home)?,
        SHELL_HELPERS,
        component.install_method_for(method, os),
        body
    ))
}

fn read_tail(path: &Path) -> String {
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let size = file.metadata().map(|meta| meta.len()).unwrap_or_default();
    let _ = file.seek(SeekFrom::Start(size.saturating_sub(12 * 1024)));
    let mut bytes = Vec::new();
    let _ = file.take(12 * 1024).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(all(test, yoro_internal_tests, target_os = "linux"))]
mod linux_homebrew_tests {
    include!("linux_homebrew_tests.rs");
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("component_install_tests.rs");
}
