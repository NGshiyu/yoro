use crate::terminal_path;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Component {
    /// yoro 自带命令行入口，仅做可用性检测。
    #[serde(rename = "yoro")]
    YoroCli,
    #[serde(rename = "command_line_tools")]
    CommandLineTools,
    Git,
    Brew,
    Mise,
    Python3,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InstallMethod {
    #[default]
    Official,
    Homebrew,
}

impl Component {
    pub fn name(self) -> &'static str {
        match self {
        Self::YoroCli => "yoro",
            Self::CommandLineTools => "command_line_tools",
            Self::Git => "git",
            Self::Brew => "brew",
            Self::Mise => "mise",
            Self::Python3 => "python3",
        }
    }

    pub fn display_name(self) -> &'static str {
        self.display_name_for(env::consts::OS)
    }

    pub fn display_name_for(self, os: &str) -> &'static str {
        match self {
            Self::YoroCli => "yoro CLI",
            Self::CommandLineTools => "Apple 命令行工具",
            Self::Git => "Git",
            Self::Brew if os == "linux" => "Homebrew on Linux",
            Self::Brew => "Homebrew",
            Self::Mise => "mise",
            Self::Python3 => "Python 3",
        }
    }

    pub fn install_method(self, method: InstallMethod) -> &'static str {
        self.install_method_for(method, env::consts::OS)
    }

    pub fn install_method_for(self, method: InstallMethod, os: &str) -> &'static str {
        match self {
            Self::YoroCli => "随应用分发",
            Self::CommandLineTools => "Apple 官方命令行工具安装器",
            Self::Git if method == InstallMethod::Homebrew => "Homebrew 官方 git 配方",
            Self::Git => "Apple Command Line Tools",
            Self::Brew if os == "linux" => "Homebrew on Linux 官方安装脚本",
            Self::Brew => "Homebrew 官方安装脚本",
            Self::Mise if method == InstallMethod::Homebrew => "Homebrew 官方 mise 配方",
            Self::Mise => "mise 官方安装脚本",
            Self::Python3 if method == InstallMethod::Homebrew => "Homebrew 官方 Python 配方",
            Self::Python3 => "Python.org 官方 macOS 安装包",
        }
    }

    pub fn install_hint(self, method: InstallMethod) -> &'static str {
        self.install_hint_for(method, env::consts::OS)
    }

    pub fn install_hint_for(self, method: InstallMethod, os: &str) -> &'static str {
        match self {
            Self::YoroCli => "yoro CLI 随应用分发，无需单独安装；若终端找不到该命令，请把应用内的 CLI 加入 PATH。",
            Self::CommandLineTools => "打开 Apple 官方安装窗口。完成后将重新检测开发者目录，以及 Git 和 Python 是否可运行。",
            Self::Git if method == InstallMethod::Homebrew => {
                "运行 brew install git；缺少 Homebrew 时需先完成 Homebrew on Linux 安装并准备基础构建工具。"
            }
            Self::Git => "将打开 Apple 命令行工具安装窗口；请在系统窗口中完成安装。",
            Self::Brew if os == "linux" => {
                "运行 Homebrew on Linux 官方安装脚本（标准前缀 /home/linuxbrew/.linuxbrew/bin），并自动配置终端 PATH。"
            }
            Self::Brew => "将在终端运行 Homebrew 官方安装脚本；可能需要确认并输入管理员密码。",
            Self::Mise if method == InstallMethod::Homebrew => {
                "运行 brew install mise；Homebrew 尚未安装时会先安装 Homebrew。"
            }
            Self::Mise => "从 mise.run 下载官方安装脚本，安装后立即发布到终端 PATH。",
            Self::Python3 if method == InstallMethod::Homebrew => {
                "运行 brew install python；缺少 Homebrew 时会先安装 Homebrew，可能需要管理员授权。"
            }
            Self::Python3 => {
                "从 Python.org 下载最新稳定版 macOS 官方安装包，并在系统终端完成安装。"
            }
        }
    }

    pub fn docs_url(self, method: InstallMethod) -> &'static str {
        self.docs_url_for(method, env::consts::OS)
    }

    pub fn docs_url_for(self, method: InstallMethod, os: &str) -> &'static str {
        match self {
            Self::YoroCli => "",
            Self::CommandLineTools => {
                "https://developer.apple.com/documentation/xcode/installing-the-command-line-tools"
            }
            Self::Git if method == InstallMethod::Homebrew => "https://formulae.brew.sh/formula/git",
            Self::Git if os == "linux" => "https://git-scm.com/download/linux",
            Self::Git => "https://git-scm.com/install/mac",
            Self::Brew if os == "linux" => "https://docs.brew.sh/Homebrew-on-Linux",
            Self::Brew => "https://docs.brew.sh/Installation",
            Self::Mise if method == InstallMethod::Homebrew => {
                "https://formulae.brew.sh/formula/mise"
            }
            Self::Mise => "https://mise.jdx.dev/getting-started.html",
            Self::Python3 if method == InstallMethod::Homebrew => {
                "https://docs.brew.sh/Homebrew-and-Python"
            }
            Self::Python3 => "https://www.python.org/downloads/macos/",
        }
    }

    pub fn install_methods(self) -> Vec<InstallMethod> {
        self.install_methods_for(env::consts::OS)
    }

    pub fn install_methods_for(self, os: &str) -> Vec<InstallMethod> {
        match (os, self) {
            ("macos", Self::Mise | Self::Python3) => {
                vec![InstallMethod::Official, InstallMethod::Homebrew]
            }
            ("macos", Self::CommandLineTools | Self::Git | Self::Brew) => {
                vec![InstallMethod::Official]
            }
            ("linux", Self::Brew) => vec![InstallMethod::Official],
            ("linux", Self::Mise) => vec![InstallMethod::Official, InstallMethod::Homebrew],
            ("linux", Self::Git | Self::Python3) => vec![InstallMethod::Homebrew],
            ("linux", Self::CommandLineTools) => Vec::new(),
            _ => Vec::new(),
        }
    }

    pub fn default_install_method_for(self, os: &str) -> InstallMethod {
        self.install_methods_for(os)
            .into_iter()
            .next()
            .unwrap_or(InstallMethod::Official)
    }

    pub fn install_label(self, method: InstallMethod) -> &'static str {
        match (self, method) {
            (Self::Mise, InstallMethod::Official) => "官方脚本安装",
            (Self::Mise, InstallMethod::Homebrew) => "Homebrew 安装",
            (Self::Python3, InstallMethod::Homebrew) => "Homebrew 安装",
            (Self::Python3, InstallMethod::Official) => "Python.org 安装",
            (Self::Git, InstallMethod::Homebrew) => "Homebrew 安装",
            _ => "立即安装",
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOption {
    pub method: InstallMethod,
    pub label: &'static str,
    pub hint: &'static str,
    pub install_method: &'static str,
    pub docs_url: &'static str,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolState {
    pub name: &'static str,
    pub display_name: &'static str,
    pub status: &'static str,
    pub executable: Option<String>,
    pub version: Option<String>,
    pub issue: Option<String>,
    pub install_supported: bool,
    pub install_method: &'static str,
    pub install_hint: &'static str,
    pub docs_url: &'static str,
    pub prerequisite: Option<Component>,
    pub prerequisite_hints: Vec<String>,
    pub install_label: &'static str,
    pub install_options: Vec<InstallOption>,
    pub terminal_ready: bool,
    pub terminal_issue: Option<String>,
}

pub fn inspect_tools() -> Vec<ToolState> {
    let mut components = vec![
            Component::YoroCli,
        Component::Git,
        Component::Brew,
        Component::Mise,
        Component::Python3,
    ];
    if cfg!(target_os = "macos") {
        components.insert(1, Component::CommandLineTools);
    }
    components.into_iter().map(inspect_tool).collect()
}

pub fn inspect_tool(component: Component) -> ToolState {
    if component == Component::CommandLineTools {
        return inspect_developer_tools();
    }
    inspect_paths(component, candidates(component.name()))
}

pub fn resolve_executable(component: Component) -> Option<PathBuf> {
    if component == Component::CommandLineTools {
        return selected_developer_directory();
    }
    candidates(component.name())
        .into_iter()
        .find(|candidate| is_usable_candidate(component, candidate))
}

fn empty_state(component: Component) -> ToolState {
    empty_state_for(component, env::consts::OS)
}

pub(crate) fn empty_state_for(component: Component, os: &str) -> ToolState {
    let methods = component.install_methods_for(os);
    let default_method = component.default_install_method_for(os);
    let install_options = methods
        .into_iter()
        .map(|method| InstallOption {
            method,
            label: component.install_label(method),
            hint: component.install_hint_for(method, os),
            install_method: component.install_method_for(method, os),
            docs_url: component.docs_url_for(method, os),
        })
        .collect::<Vec<_>>();
    ToolState {
        name: component.name(),
        display_name: component.display_name_for(os),
        status: "missing",
        executable: None,
        version: None,
        issue: None,
        install_supported: !install_options.is_empty(),
        install_method: component.install_method_for(default_method, os),
        install_hint: component.install_hint_for(default_method, os),
        docs_url: component.docs_url_for(default_method, os),
        prerequisite: None,
        prerequisite_hints: Vec::new(),
        install_label: component.install_label(default_method),
        install_options,
        terminal_ready: false,
        terminal_issue: None,
    }
}

fn inspect_paths(component: Component, paths: Vec<PathBuf>) -> ToolState {
    let mut state = empty_state(component);
    for candidate in paths {
        if !candidate.is_file() {
            continue;
        }
        // /usr/bin/git and python3 can be installer stubs on a clean Mac.
        // A read-only scan must not launch Apple's installation dialog.
        if cfg!(target_os = "macos")
            && matches!(component, Component::Git | Component::Python3)
            && candidate == Path::new("/usr/bin").join(component.name())
            && !apple_developer_tool_exists(component.name())
        {
            state.status = "blocked";
            state.prerequisite = Some(Component::CommandLineTools);
            state.install_label = "安装命令行工具";
            state.install_hint = Component::CommandLineTools.install_hint(InstallMethod::Official);
            state.issue = Some(
                "系统自带的是启动占位程序；需先安装或配置 Apple 命令行工具，才能使用此命令。"
                    .into(),
            );
            continue;
        }
        let mut command = Command::new(&candidate);
        command.arg("--version").env("HOMEBREW_NO_AUTO_UPDATE", "1");
        match command_output(&mut command, Duration::from_secs(8)) {
            Ok(output) if output.success && !output.stdout.trim().is_empty() => {
                state.status = "ready";
                state.executable = Some(candidate.display().to_string());
                state.version = output.stdout.lines().next().map(str::to_owned);
                state.issue = None;
                state.prerequisite = None;
                state.prerequisite_hints.clear();
                state.install_label = "立即安装";
                let terminal = env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| terminal_path::inspect(&home, component.name(), &candidate));
                match terminal {
                    Some(terminal) => {
                        state.terminal_ready = terminal.ready;
                        state.terminal_issue = terminal.issue;
                    }
                    None => {
                        state.terminal_issue =
                            Some("无法读取 HOME，不能确认新终端是否能看到这个命令。".into());
                    }
                }
                return state;
            }
            Ok(output) => {
                state.status = "broken";
                state.executable = Some(candidate.display().to_string());
                state.issue = Some(format!(
                    "已找到程序，但版本检查失败：{}",
                    output.stderr.trim().chars().take(300).collect::<String>()
                ));
            }
            Err(issue) => {
                state.status = "broken";
                state.executable = Some(candidate.display().to_string());
                state.issue = Some(format!("已找到程序，但无法运行：{issue}"));
            }
        }
    }
    if cfg!(target_os = "macos")
        && component == Component::Brew
        && state.status != "ready"
        && inspect_developer_tools().status != "ready"
    {
        state.prerequisite = Some(Component::CommandLineTools);
        state.install_label = "安装命令行工具";
        state.install_hint = Component::CommandLineTools.install_hint(InstallMethod::Official);
        state.issue = Some("Homebrew 安装需要 Apple 命令行工具，请先完成前置工具安装。".into());
    }
    if cfg!(target_os = "linux") && state.status != "ready" {
        apply_linux_prerequisites_with(
            &mut state,
            component,
            command_exists,
            linuxbrew_prefix_writable(),
        );
    }
    state
}

fn missing_linux_homebrew_prereqs(has_cmd: &impl Fn(&str) -> bool) -> Vec<&'static str> {
    let mut missing = Vec::new();
    for required in ["curl", "git", "file", "ps"] {
        if !has_cmd(required) {
            missing.push(required);
        }
    }
    if !(has_cmd("cc") || has_cmd("gcc") || has_cmd("clang")) {
        missing.push("cc/gcc");
    }
    if !has_cmd("make") {
        missing.push("make");
    }
    missing
}

pub(crate) fn apply_linux_prerequisites_with(
    state: &mut ToolState,
    component: Component,
    has_cmd: impl Fn(&str) -> bool,
    linuxbrew_writable: bool,
) {
    match component {
            Component::YoroCli => {}
        Component::Brew => {
            let missing = missing_linux_homebrew_prereqs(&has_cmd);
            if !missing.is_empty() {
                state.prerequisite_hints.push(format!(
                    "缺少 Linux 构建或下载前置命令：{}。",
                    missing.join("、")
                ));
                state.prerequisite_hints.push(
                    "Debian / Ubuntu 请先在终端执行：sudo apt-get install build-essential procps curl file git".into(),
                );
                state.prerequisite_hints.push(
                    "Fedora / RHEL 请先在终端执行：sudo dnf group install development-tools && sudo dnf install procps-ng curl file git".into(),
                );
                if state.issue.is_none() {
                    state.issue = Some(format!(
                        "缺少 Homebrew on Linux 前置命令（{}），请先在系统终端安装基础依赖。",
                        missing.join("、")
                    ));
                }
            }
            if !linuxbrew_writable {
                state.prerequisite_hints.push(
                    "标准安装前缀 /home/linuxbrew/.linuxbrew 尚不可直接写入；点击安装后，yoro 会在需要创建该目录时打开系统终端请求授权。".into(),
                );
            }
        }
        Component::Mise => {
            if !has_cmd("curl") {
                state
                    .prerequisite_hints
                    .push("缺少 Linux 前置命令：curl。".into());
                state.prerequisite_hints.push(
                    "请先在系统终端安装 curl（如 sudo apt-get install curl 或 sudo dnf install curl）。"
                        .into(),
                );
                if state.issue.is_none() {
                    state.issue = Some("mise 官方安装脚本需要 curl，请先安装 curl。".into());
                }
            }
        }
        Component::Git => {
            if !has_cmd("brew") {
                state.prerequisite_hints.push(
                    "Linux 下通过 Homebrew 安装 Git 需先安装 Homebrew on Linux；而 Homebrew 官方脚本本身依赖系统 git。".into(),
                );
                state.prerequisite_hints.push(
                    "若系统尚未安装 git，请先在终端执行：sudo apt-get install build-essential procps curl file git（或 sudo dnf install git curl file procps-ng）。".into(),
                );
                if state.issue.is_none() {
                    state.issue = Some(
                        "未检测到 Git 与 Homebrew on Linux；请先通过系统终端安装 git 及构建前置工具。"
                            .into(),
                    );
                }
            }
        }
        Component::Python3 => {
            if !has_cmd("brew") {
                state.prerequisite_hints.push(
                    "Linux 下通过 Homebrew 安装 Python 3 需先准备 Homebrew on Linux（/home/linuxbrew/.linuxbrew/bin/brew）。".into(),
                );
                let missing = missing_linux_homebrew_prereqs(&has_cmd);
                if !missing.is_empty() {
                    state.prerequisite_hints.push(format!(
                        "Homebrew on Linux 还缺少前置命令：{}（可执行 sudo apt-get install build-essential procps curl file git）。",
                        missing.join("、")
                    ));
                }
            }
        }
        Component::CommandLineTools => {}
    }
}

pub(crate) fn command_exists(name: &str) -> bool {
    candidates(name)
        .into_iter()
        .any(|path| is_executable_file(&path))
}

fn linuxbrew_prefix_writable() -> bool {
    let prefix = Path::new("/home/linuxbrew/.linuxbrew");
    let target = if prefix.exists() {
        prefix
    } else if Path::new("/home/linuxbrew").exists() {
        Path::new("/home/linuxbrew")
    } else {
        Path::new("/home")
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = fs::metadata(target) {
            let euid = unsafe { libc_geteuid() };
            if euid == 0 {
                return true;
            }
            if meta.uid() == euid && (meta.mode() & 0o200 != 0) {
                return true;
            }
        }
    }
    false
}

#[cfg(unix)]
unsafe fn libc_geteuid() -> u32 {
    extern "C" {
        fn geteuid() -> u32;
    }
    geteuid()
}

fn selected_developer_directory() -> Option<PathBuf> {
    let mut command = Command::new("/usr/bin/xcode-select");
    command.arg("--print-path");
    command_output(&mut command, Duration::from_secs(3))
        .ok()
        .filter(|result| result.success)
        .map(|result| PathBuf::from(result.stdout.trim()))
        .filter(|path| path.is_absolute())
}

fn developer_binary(directory: &Path, name: &str) -> Option<PathBuf> {
    [
        directory.join("usr/bin").join(name),
        directory
            .join("Toolchains/XcodeDefault.xctoolchain/usr/bin")
            .join(name),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

fn inspect_developer_tools() -> ToolState {
    let mut state = empty_state(Component::CommandLineTools);
    if !cfg!(target_os = "macos") {
        state.install_supported = false;
        state.issue = Some("Apple 命令行工具仅适用于 macOS。".into());
        return state;
    }
    inspect_developer_tools_at(
        selected_developer_directory(),
        Path::new("/Library/Developer/CommandLineTools"),
    )
}

fn inspect_developer_tools_at(selected: Option<PathBuf>, default: &Path) -> ToolState {
    let mut state = empty_state_for(Component::CommandLineTools, "macos");
    match selected
        .as_deref()
        .and_then(|path| developer_binary(path, "clang"))
    {
        Some(compiler) => {
            let mut command = Command::new(&compiler);
            command.arg("--version");
            state.executable = selected.map(|path| path.display().to_string());
            match command_output(&mut command, Duration::from_secs(8)) {
                Ok(output) if output.success && !output.stdout.trim().is_empty() => {
                    state.status = "ready";
                    state.version = output.stdout.lines().next().map(str::to_owned);
                    state.terminal_ready = true;
                }
                _ => {
                    state.status = "broken";
                    state.issue = Some("开发者目录已设置，但工具无法运行。请检查 Xcode 许可、安装完整性或系统软件更新。".into());
                }
            }
        }
        None if developer_binary(default, "clang").is_some() => {
            state.status = "broken";
            state.executable = Some(default.display().to_string());
            state.issue = Some("Apple 命令行工具已存在，但活动开发者目录未正确设置。".into());
            state.install_label = "修复路径";
            state.install_hint = "将在终端通过 sudo xcode-select --switch 选择已安装的 /Library/Developer/CommandLineTools，需要管理员授权。";
        }
        None => {
            state.issue = Some("未找到可用的 Apple 命令行工具或 Xcode 开发者目录。Git、Python 的系统占位程序不能代替实际安装。".into());
        }
    }
    state
}

pub(crate) fn candidate_directories(
    home: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if let Some(home) = home {
        directories.push(home.join(".yoro/bin"));
        directories.push(home.join(".local/bin"));
    directories.push(home.join(".cargo/bin"));
    }
    directories.extend([
        // Prefer paths visible to login shells, Linuxbrew, and GUI-launched terminals.
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/home/linuxbrew/.linuxbrew/bin"),
        PathBuf::from("/home/linuxbrew/.linuxbrew/sbin"),
    ]);
    if let Some(path) = path_env {
        directories.extend(env::split_paths(path).filter(|dir| dir.is_absolute()));
    }
    directories.extend([PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);
    directories
}

pub fn candidates(name: &str) -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let path_env = env::var_os("PATH");
    let mut paths = Vec::new();
    for dir in candidate_directories(home.as_deref(), path_env.as_deref()) {
        let candidate = dir.join(name);
        if !paths.contains(&candidate) {
            paths.push(candidate);
        }
    }
    paths
}

fn is_usable_candidate(component: Component, candidate: &Path) -> bool {
    if !is_executable_file(candidate) {
        return false;
    }
    if cfg!(target_os = "macos")
        && matches!(component, Component::Git | Component::Python3)
        && candidate == Path::new("/usr/bin").join(component.name())
        && !apple_developer_tool_exists(component.name())
    {
        return false;
    }
    true
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn apple_developer_tool_exists(name: &str) -> bool {
    selected_developer_directory()
        .is_some_and(|directory| developer_binary(&directory, name).is_some())
}

pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

pub fn command_output(command: &mut Command, timeout: Duration) -> Result<CommandOutput, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let stdout = child.stdout.take().ok_or("无法读取标准输出")?;
    let stderr = child.stderr.take().ok_or("无法读取错误输出")?;
    fn read(mut stream: impl Read) -> String {
        let mut result = Vec::new();
        let _ = stream.by_ref().take(64 * 1024).read_to_end(&mut result);
        String::from_utf8_lossy(&result).into_owned()
    }
    let out = thread::spawn(move || read(stdout));
    let err = thread::spawn(move || read(stderr));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("命令执行超时或进程已不可用".into());
            }
        }
    };
    Ok(CommandOutput {
        success: status.success(),
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

pub(crate) fn private_directory(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(all(test, yoro_internal_tests, unix))]
mod tests {
    include!("components_tests.rs");
}
