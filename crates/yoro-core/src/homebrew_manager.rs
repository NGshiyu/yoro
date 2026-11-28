use crate::components::{self, Component};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File},
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const BUNDLE_FILES: &[(&str, &str)] = &[
    ("homebrew_bundle_export/Brewfile_Tap", "tap"),
    ("homebrew_bundle_export/Brewfile_Formula", "formula"),
    ("homebrew_bundle_export/Brewfile_Cask", "cask"),
    ("homebrew_bundle_export/Brewfile_MAS", "mas"),
    ("Brewfile", "mixed"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewPackageItem {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub description: Option<String>,
    pub source_file: String,
    pub installed: bool,
    pub available_on_platform: bool,
    pub status: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewSummary {
    pub total_taps: usize,
    pub installed_taps: usize,
    pub missing_taps: usize,
    pub total_formulae: usize,
    pub installed_formulae: usize,
    pub missing_formulae: usize,
    pub total_casks: usize,
    pub installed_casks: usize,
    pub missing_casks: usize,
    pub unavailable_casks: usize,
    pub total_mas: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewOverview {
    pub os: String,
    pub manager_display_name: String,
    pub manager_status: String,
    pub executable: Option<String>,
    pub version: Option<String>,
    pub prerequisite_hints: Vec<String>,
    pub source_files: Vec<String>,
    pub summary: HomebrewSummary,
    pub items: Vec<HomebrewPackageItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewPlanStep {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub action: String,
    pub command: Option<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewPlan {
    pub plan_id: String,
    pub os: String,
    pub manager_display_name: String,
    pub manager_status: String,
    pub executable: bool,
    pub install_count: usize,
    pub skip_unavailable_count: usize,
    pub skip_installed_count: usize,
    pub steps: Vec<HomebrewPlanStep>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewRestoreFailure {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomebrewRestoreResult {
    pub plan_id: String,
    pub status: String,
    pub installed: Vec<String>,
    pub skipped_unavailable: Vec<String>,
    pub skipped_installed: Vec<String>,
    pub failed: Vec<HomebrewRestoreFailure>,
    pub log_path: String,
}

#[derive(Clone, Debug)]
struct ParsedEntry {
    kind: String,
    name: String,
    description: Option<String>,
    source_file: String,
}

#[derive(Clone, Debug, Default)]
pub struct InstalledBrewState {
    pub taps: BTreeSet<String>,
    pub formulae: BTreeSet<String>,
    pub casks: BTreeSet<String>,
}

pub fn inspect(remote_path: &Path) -> Result<HomebrewOverview, HomebrewError> {
    let tools = components::inspect_tools();
    let brew_tool = tools.into_iter().find(|t| t.name == "brew");
    let installed = components::resolve_executable(Component::Brew)
        .map(|brew| query_installed_state(&brew, env::consts::OS))
        .unwrap_or_default();
    inspect_with_state(remote_path, env::consts::OS, brew_tool.as_ref(), &installed)
}

pub fn inspect_with_state(
    remote_path: &Path,
    os: &str,
    brew_tool: Option<&components::ToolState>,
    installed: &InstalledBrewState,
) -> Result<HomebrewOverview, HomebrewError> {
    validate_remote_dir(remote_path)?;
    let (source_files, parsed) = load_brewfiles(remote_path)?;
    let manager_display_name = brew_tool
        .map(|t| t.display_name.to_owned())
        .unwrap_or_else(|| {
            if os == "linux" {
                "Homebrew on Linux".into()
            } else {
                "Homebrew".into()
            }
        });
    let manager_status = brew_tool
        .map(|t| t.status.to_owned())
        .unwrap_or_else(|| "missing".into());
    let manager_ready = manager_status == "ready";

    let mut summary = HomebrewSummary::default();
    let mut items = Vec::with_capacity(parsed.len());

    for entry in parsed {
        let item = build_package_item(entry, os, manager_ready, installed, &mut summary);
        items.push(item);
    }

    Ok(HomebrewOverview {
        os: os.to_owned(),
        manager_display_name,
        manager_status,
        executable: brew_tool.and_then(|t| t.executable.clone()),
        version: brew_tool.and_then(|t| t.version.clone()),
        prerequisite_hints: brew_tool
            .map(|t| t.prerequisite_hints.clone())
            .unwrap_or_default(),
        source_files,
        summary,
        items,
    })
}

pub fn plan(remote_path: &Path) -> Result<HomebrewPlan, HomebrewError> {
    let overview = inspect(remote_path)?;
    Ok(plan_from_overview(&overview))
}

pub fn plan_from_overview(overview: &HomebrewOverview) -> HomebrewPlan {
    let mut steps = Vec::with_capacity(overview.items.len());
    let mut install_count = 0usize;
    let mut skip_unavailable_count = 0usize;
    let mut skip_installed_count = 0usize;

    for item in &overview.items {
        let (action, command, reason) = if !item.available_on_platform {
            skip_unavailable_count += 1;
            ("skip_unavailable", None, item.reason.clone())
        } else if item.installed {
            skip_installed_count += 1;
            ("skip_installed", None, Some("当前环境已安装。".into()))
        } else {
            install_count += 1;
            let cmd = match item.kind.as_str() {
                "tap" => Some(format!("brew tap {}", item.name)),
                "formula" => Some(format!("brew install {}", item.name)),
                "cask" => Some(format!("brew install --cask {}", item.name)),
                _ => None,
            };
            ("install", cmd, item.reason.clone())
        };
        steps.push(HomebrewPlanStep {
            id: item.id.clone(),
            kind: item.kind.clone(),
            name: item.name.clone(),
            action: action.into(),
            command,
            reason,
        });
    }

    let mut warnings = Vec::new();
    if overview.os != "macos" && overview.summary.unavailable_casks > 0 {
        warnings.push(format!(
            "当前系统为 {}，已将 {} 个 macOS Cask 应用标记为不可用，恢复时将自动跳过。",
            overview.os, overview.summary.unavailable_casks
        ));
    }
    if overview.summary.total_mas > 0 {
        warnings.push(format!(
            "清单包含 {} 个 Mac App Store (MAS) 应用，仅做展示并在自动恢复时跳过。",
            overview.summary.total_mas
        ));
    }
    if overview.manager_status != "ready" {
        warnings.push(format!(
            "{} 尚未就绪（状态：{}），请先在基础组件页面完成安装。",
            overview.manager_display_name, overview.manager_status
        ));
    }

    let mut hasher = Sha256::new();
    hasher.update(overview.os.as_bytes());
    hasher.update(b"\n");
    for step in &steps {
        hasher.update(step.id.as_bytes());
        hasher.update(b":");
        hasher.update(step.action.as_bytes());
        hasher.update(b"\n");
    }
    let plan_id = hex::encode(hasher.finalize());

    HomebrewPlan {
        plan_id,
        os: overview.os.clone(),
        manager_display_name: overview.manager_display_name.clone(),
        manager_status: overview.manager_status.clone(),
        executable: overview.manager_status == "ready" && install_count > 0,
        install_count,
        skip_unavailable_count,
        skip_installed_count,
        steps,
        warnings,
    }
}

pub fn restore(
    remote_path: &Path,
    plan_id: &str,
    only_ids: Option<&[String]>,
    state_dir: &Path,
) -> Result<HomebrewRestoreResult, HomebrewError> {
    let overview = inspect(remote_path)?;
    let current_plan = plan_from_overview(&overview);
    if current_plan.plan_id != plan_id {
        return Err(HomebrewError {
            code: "PLAN_STALE".into(),
            message: "Homebrew 包状态或清单已变化，请重新生成恢复计划后再执行。".into(),
        });
    }
    let brew = components::resolve_executable(Component::Brew).ok_or_else(|| HomebrewError {
        code: "BREW_MISSING".into(),
        message: format!("未找到可用的 {} 可执行文件，请先在基础组件中安装。", overview.manager_display_name),
    })?;

    let log_dir = state_dir.join("package-restores");
    fs::create_dir_all(&log_dir).map_err(|e| HomebrewError {
        code: "RESTORE_LOG_ERROR".into(),
        message: format!("无法创建恢复日志目录：{e}"),
    })?;
    let log_path = log_dir.join("homebrew-latest.log");
    let mut log_file = File::create(&log_path).map_err(|e| HomebrewError {
        code: "RESTORE_LOG_ERROR".into(),
        message: format!("无法创建恢复日志文件：{e}"),
    })?;

    let filter: Option<BTreeSet<&str>> =
        only_ids.and_then(|ids| (!ids.is_empty()).then(|| ids.iter().map(String::as_str).collect()));

    let mut installed = Vec::new();
    let mut skipped_unavailable = Vec::new();
    let mut skipped_installed = Vec::new();
    let mut failed = Vec::new();

    for step in &current_plan.steps {
        if let Some(ref selected) = filter {
            if !selected.contains(step.id.as_str()) && !selected.contains(step.name.as_str()) {
                continue;
            }
        }
        match step.action.as_str() {
            "skip_unavailable" => {
                let _ = writeln!(log_file, "[SKIP_UNAVAILABLE] {} ({})", step.id, step.reason.as_deref().unwrap_or("unavailable"));
                skipped_unavailable.push(step.id.clone());
            }
            "skip_installed" => {
                let _ = writeln!(log_file, "[SKIP_INSTALLED] {}", step.id);
                skipped_installed.push(step.id.clone());
            }
            "install" => {
                if overview.os != "macos" && step.kind == "cask" {
                    let _ = writeln!(log_file, "[SKIP_UNAVAILABLE] {}", step.id);
                    skipped_unavailable.push(step.id.clone());
                    continue;
                }
                let args: Vec<&str> = match step.kind.as_str() {
                    "tap" => vec!["tap", step.name.as_str()],
                    "formula" => vec!["install", step.name.as_str()],
                    "cask" => vec!["install", "--cask", step.name.as_str()],
                    _ => continue,
                };
                let _ = writeln!(log_file, "$ {} {}", brew.display(), args.join(" "));
                match run_brew_command(&brew, &args, Duration::from_secs(300)) {
                    Ok(output) => {
                        if !output.stdout.is_empty() {
                            let _ = writeln!(log_file, "{}", output.stdout.trim_end());
                        }
                        if !output.stderr.is_empty() {
                            let _ = writeln!(log_file, "{}", output.stderr.trim_end());
                        }
                        if output.success {
                            installed.push(step.id.clone());
                        } else {
                            let detail = first_non_empty_line(&output.stderr)
                                .or_else(|| first_non_empty_line(&output.stdout))
                                .unwrap_or_else(|| "命令返回非零退出码。".into());
                            failed.push(HomebrewRestoreFailure {
                                id: step.id.clone(),
                                kind: step.kind.clone(),
                                name: step.name.clone(),
                                message: detail,
                            });
                        }
                    }
                    Err(err) => {
                        let _ = writeln!(log_file, "[ERROR] {err}");
                        failed.push(HomebrewRestoreFailure {
                            id: step.id.clone(),
                            kind: step.kind.clone(),
                            name: step.name.clone(),
                            message: err,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    let status = if failed.is_empty() && !installed.is_empty() {
        "succeeded"
    } else if !failed.is_empty() && !installed.is_empty() {
        "partial"
    } else if !failed.is_empty() {
        "failed"
    } else {
        "noop"
    };

    Ok(HomebrewRestoreResult {
        plan_id: current_plan.plan_id,
        status: status.into(),
        installed,
        skipped_unavailable,
        skipped_installed,
        failed,
        log_path: log_path.display().to_string(),
    })
}

fn validate_remote_dir(remote_path: &Path) -> Result<(), HomebrewError> {
    if !remote_path.is_absolute() {
        return Err(HomebrewError {
            code: "INVALID_WORKSPACE_PATH".into(),
            message: "共享配置目录必须是绝对路径。".into(),
        });
    }
    if !remote_path.is_dir() {
        return Err(HomebrewError {
            code: "WORKSPACE_NOT_FOUND".into(),
            message: format!("共享配置目录不存在：{}", remote_path.display()),
        });
    }
    Ok(())
}

fn load_brewfiles(remote_path: &Path) -> Result<(Vec<String>, Vec<ParsedEntry>), HomebrewError> {
    let mut source_files = Vec::new();
    let mut entries = Vec::new();
    let mut seen_ids = BTreeSet::new();

    for (rel_path, _kind_hint) in BUNDLE_FILES {
        let full_path = remote_path.join(rel_path);
        if !full_path.is_file() {
            continue;
        }
        let content = fs::read_to_string(&full_path).map_err(|e| HomebrewError {
            code: "BREWFILE_READ_FAILED".into(),
            message: format!("读取 {} 失败：{e}", full_path.display()),
        })?;
        source_files.push((*rel_path).to_owned());
        for entry in parse_brewfile_content(&content, rel_path) {
            let id = format!("{}:{}", entry.kind, entry.name);
            if seen_ids.insert(id) {
                entries.push(entry);
            }
        }
    }

    Ok((source_files, entries))
}

fn parse_brewfile_content(content: &str, source_file: &str) -> Vec<ParsedEntry> {
    let mut entries = Vec::new();
    let mut pending_comment: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            pending_comment = None;
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            let trimmed = comment.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("===")
                || trimmed.starts_with("---")
                || trimmed.to_ascii_lowercase().starts_with("brewfile")
            {
                pending_comment = None;
            } else {
                pending_comment = Some(trimmed.to_owned());
            }
            continue;
        }

        if let Some((directive, rest)) = split_directive(line) {
            let kind = match directive {
                "tap" => Some("tap"),
                "brew" => Some("formula"),
                "cask" => Some("cask"),
                "mas" => Some("mas"),
                _ => None,
            };
            if let Some(kind) = kind {
                if let Some(name) = extract_first_quoted_string(rest) {
                    if is_safe_package_identifier(kind, &name) {
                        entries.push(ParsedEntry {
                            kind: kind.to_owned(),
                            name,
                            description: pending_comment.take(),
                            source_file: source_file.to_owned(),
                        });
                        continue;
                    }
                }
            }
        }
        pending_comment = None;
    }

    entries
}

fn split_directive(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start();
    let end = trimmed.find(|c: char| c.is_whitespace() || c == '(')?;
    Some((&trimmed[..end], trimmed[end..].trim_start()))
}

fn extract_first_quoted_string(input: &str) -> Option<String> {
    let mut chars = input.char_indices();
    let (start_idx, quote) = chars.find(|(_, c)| *c == '"' || *c == '\'')?;
    let rest = &input[start_idx + quote.len_utf8()..];
    let mut value = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            value.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            let trimmed = value.trim();
            return (!trimmed.is_empty()).then(|| trimmed.to_owned());
        } else {
            value.push(ch);
        }
    }
    None
}

fn is_safe_package_identifier(kind: &str, name: &str) -> bool {
    if name.is_empty() || name.starts_with('-') {
        return false;
    }
    if kind == "mas" {
        return !name.chars().any(|c| c == '\0' || c == '\n' || c == '\r');
    }
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.' | '@' | '+'))
}

fn build_package_item(
    entry: ParsedEntry,
    os: &str,
    manager_ready: bool,
    installed: &InstalledBrewState,
    summary: &mut HomebrewSummary,
) -> HomebrewPackageItem {
    let id = format!("{}:{}", entry.kind, entry.name);
    match entry.kind.as_str() {
        "tap" => {
            summary.total_taps += 1;
            let is_installed = installed.taps.contains(&entry.name);
            if is_installed {
                summary.installed_taps += 1;
            } else {
                summary.missing_taps += 1;
            }
            let (status, reason) = if is_installed {
                ("installed", None)
            } else if manager_ready {
                ("missing", None)
            } else {
                ("blocked", Some("请先在基础组件中安装并配置 Homebrew。".into()))
            };
            HomebrewPackageItem {
                id,
                kind: entry.kind,
                name: entry.name,
                description: entry.description,
                source_file: entry.source_file,
                installed: is_installed,
                available_on_platform: true,
                status: status.into(),
                reason,
            }
        }
        "formula" => {
            summary.total_formulae += 1;
            let short_name = entry.name.rsplit('/').next().unwrap_or(&entry.name);
            let is_installed =
                installed.formulae.contains(&entry.name) || installed.formulae.contains(short_name);
            if is_installed {
                summary.installed_formulae += 1;
            } else {
                summary.missing_formulae += 1;
            }
            let (status, reason) = if is_installed {
                ("installed", None)
            } else if manager_ready {
                ("missing", None)
            } else {
                ("blocked", Some("请先在基础组件中安装并配置 Homebrew。".into()))
            };
            HomebrewPackageItem {
                id,
                kind: entry.kind,
                name: entry.name,
                description: entry.description,
                source_file: entry.source_file,
                installed: is_installed,
                available_on_platform: true,
                status: status.into(),
                reason,
            }
        }
        "cask" => {
            summary.total_casks += 1;
            if os != "macos" {
                summary.unavailable_casks += 1;
                HomebrewPackageItem {
                    id,
                    kind: entry.kind,
                    name: entry.name,
                    description: entry.description,
                    source_file: entry.source_file,
                    installed: false,
                    available_on_platform: false,
                    status: "unavailable".into(),
                    reason: Some(
                        "Cask 为 macOS 桌面应用包，Homebrew on Linux 不支持，恢复时将自动跳过。"
                            .into(),
                    ),
                }
            } else {
                let short_name = entry.name.rsplit('/').next().unwrap_or(&entry.name);
                let is_installed =
                    installed.casks.contains(&entry.name) || installed.casks.contains(short_name);
                if is_installed {
                    summary.installed_casks += 1;
                } else {
                    summary.missing_casks += 1;
                }
                let (status, reason) = if is_installed {
                    ("installed", None)
                } else if manager_ready {
                    ("missing", None)
                } else {
                    ("blocked", Some("请先在基础组件中安装 Homebrew。".into()))
                };
                HomebrewPackageItem {
                    id,
                    kind: entry.kind,
                    name: entry.name,
                    description: entry.description,
                    source_file: entry.source_file,
                    installed: is_installed,
                    available_on_platform: true,
                    status: status.into(),
                    reason,
                }
            }
        }
        _ => {
            summary.total_mas += 1;
            HomebrewPackageItem {
                id,
                kind: entry.kind,
                name: entry.name,
                description: entry.description,
                source_file: entry.source_file,
                installed: false,
                available_on_platform: false,
                status: "unavailable".into(),
                reason: Some(if os == "macos" {
                    "Mac App Store 应用仅做清单展示，恢复时自动跳过。".into()
                } else {
                    "Mac App Store 应用仅适用于 macOS，恢复时自动跳过。".into()
                }),
            }
        }
    }
}

fn query_installed_state(brew: &Path, os: &str) -> InstalledBrewState {
    let taps = run_brew_command(brew, &["tap"], Duration::from_secs(12))
        .ok()
        .filter(|o| o.success)
        .map(|o| parse_lines_set(&o.stdout))
        .unwrap_or_default();
    let formulae = run_brew_command(brew, &["list", "--formula", "-1"], Duration::from_secs(15))
        .ok()
        .filter(|o| o.success)
        .map(|o| parse_lines_set(&o.stdout))
        .unwrap_or_default();
    let casks = if os == "macos" {
        run_brew_command(brew, &["list", "--cask", "-1"], Duration::from_secs(15))
            .ok()
            .filter(|o| o.success)
            .map(|o| parse_lines_set(&o.stdout))
            .unwrap_or_default()
    } else {
        BTreeSet::new()
    };
    InstalledBrewState {
        taps,
        formulae,
        casks,
    }
}

fn parse_lines_set(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

struct CmdOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_brew_command(brew: &Path, args: &[&str], timeout: Duration) -> Result<CmdOutput, String> {
    let mut command = Command::new(brew);
    command
        .args(args)
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("HOMEBREW_NO_INSTALL_CLEANUP", "1")
        .env("NONINTERACTIVE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("启动 brew 失败：{e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => {
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                return Ok(CmdOutput {
                    success: out.status.success(),
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                });
            }
            None if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("brew 命令执行超时。".into());
            }
            None => thread::sleep(Duration::from_millis(40)),
        }
    }
}

fn first_non_empty_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("homebrew_manager_tests.rs");
}
