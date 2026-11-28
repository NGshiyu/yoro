use crate::components::{self, Component};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MISE_CONFIG_CANDIDATES: &[&str] = &[
    "configs/runtime_versions_manager/mise/config.toml",
    "mise/config.toml",
    ".config/mise/config.toml",
    "config.toml",
    "mise.toml",
    ".mise.toml",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MiseError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MiseToolItem {
    pub id: String,
    pub name: String,
    pub backend: String,
    pub desired_version: String,
    pub installed_versions: Vec<String>,
    pub installed: bool,
    pub status: String,
    pub source_file: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MiseSummary {
    pub total_tools: usize,
    pub installed_tools: usize,
    pub missing_tools: usize,
    pub core_tools: usize,
    pub npm_tools: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MiseOverview {
    pub os: String,
    pub manager_display_name: String,
    pub manager_status: String,
    pub executable: Option<String>,
    pub version: Option<String>,
    pub source_file: Option<String>,
    pub summary: MiseSummary,
    pub items: Vec<MiseToolItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MisePlanStep {
    pub id: String,
    pub name: String,
    pub backend: String,
    pub desired_version: String,
    pub action: String,
    pub command: Option<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MisePlan {
    pub plan_id: String,
    pub os: String,
    pub manager_status: String,
    pub source_file: Option<String>,
    pub executable: bool,
    pub install_count: usize,
    pub skip_installed_count: usize,
    pub steps: Vec<MisePlanStep>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MiseRestoreFailure {
    pub id: String,
    pub name: String,
    pub desired_version: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MiseRestoreResult {
    pub plan_id: String,
    pub status: String,
    pub installed: Vec<String>,
    pub skipped_installed: Vec<String>,
    pub failed: Vec<MiseRestoreFailure>,
    pub log_path: String,
}

#[derive(Clone, Debug)]
struct ParsedTool {
    name: String,
    backend: String,
    desired_version: String,
    source_file: String,
}

pub fn inspect(remote_path: &Path) -> Result<MiseOverview, MiseError> {
    let tools = components::inspect_tools();
    let mise_tool = tools.into_iter().find(|t| t.name == "mise");
    let installed = components::resolve_executable(Component::Mise)
        .map(|mise| query_installed_tools(&mise))
        .unwrap_or_default();
    inspect_with_state(remote_path, env::consts::OS, mise_tool.as_ref(), &installed)
}

pub fn inspect_with_state(
    remote_path: &Path,
    os: &str,
    mise_tool: Option<&components::ToolState>,
    installed: &BTreeMap<String, Vec<String>>,
) -> Result<MiseOverview, MiseError> {
    validate_remote_dir(remote_path)?;
    let (source_file, parsed_tools) = load_mise_config(remote_path)?;
    let manager_status = mise_tool
        .map(|t| t.status.to_owned())
        .unwrap_or_else(|| "missing".into());
    let manager_ready = manager_status == "ready";

    let mut summary = MiseSummary::default();
    let mut items = Vec::with_capacity(parsed_tools.len());

    for entry in parsed_tools {
        summary.total_tools += 1;
        if entry.backend == "npm" {
            summary.npm_tools += 1;
        } else {
            summary.core_tools += 1;
        }
        let installed_versions = lookup_installed_versions(&entry.name, installed);
        let is_installed = version_satisfied(&entry.desired_version, &installed_versions);
        if is_installed {
            summary.installed_tools += 1;
        } else {
            summary.missing_tools += 1;
        }
        let status = if is_installed {
            "installed"
        } else if manager_ready {
            "missing"
        } else {
            "blocked"
        };
        items.push(MiseToolItem {
            id: format!("{}@{}", entry.name, entry.desired_version),
            name: entry.name,
            backend: entry.backend,
            desired_version: entry.desired_version,
            installed_versions,
            installed: is_installed,
            status: status.into(),
            source_file: entry.source_file,
        });
    }

    Ok(MiseOverview {
        os: os.to_owned(),
        manager_display_name: "mise".into(),
        manager_status,
        executable: mise_tool.and_then(|t| t.executable.clone()),
        version: mise_tool.and_then(|t| t.version.clone()),
        source_file,
        summary,
        items,
    })
}

pub fn plan(remote_path: &Path) -> Result<MisePlan, MiseError> {
    let overview = inspect(remote_path)?;
    Ok(plan_from_overview(&overview))
}

pub fn plan_from_overview(overview: &MiseOverview) -> MisePlan {
    let mut steps = Vec::with_capacity(overview.items.len());
    let mut install_count = 0usize;
    let mut skip_installed_count = 0usize;

    for item in &overview.items {
        let spec = format!("{}@{}", item.name, item.desired_version);
        if item.installed {
            skip_installed_count += 1;
            steps.push(MisePlanStep {
                id: item.id.clone(),
                name: item.name.clone(),
                backend: item.backend.clone(),
                desired_version: item.desired_version.clone(),
                action: "skip_installed".into(),
                command: None,
                reason: Some(format!(
                    "已安装版本：{}",
                    item.installed_versions.join(", ")
                )),
            });
        } else {
            install_count += 1;
            steps.push(MisePlanStep {
                id: item.id.clone(),
                name: item.name.clone(),
                backend: item.backend.clone(),
                desired_version: item.desired_version.clone(),
                action: "install".into(),
                command: Some(format!("mise install {spec}")),
                reason: None,
            });
        }
    }

    let mut warnings = Vec::new();
    if overview.source_file.is_none() {
        warnings.push("未在共享配置目录中找到 mise 配置文件（如 configs/runtime_versions_manager/mise/config.toml 或 mise.toml）。".into());
    }
    if overview.manager_status != "ready" {
        warnings.push(format!(
            "mise 尚未就绪（状态：{}），请先在基础组件页面完成安装。",
            overview.manager_status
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

    MisePlan {
        plan_id,
        os: overview.os.clone(),
        manager_status: overview.manager_status.clone(),
        source_file: overview.source_file.clone(),
        executable: overview.manager_status == "ready" && install_count > 0,
        install_count,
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
) -> Result<MiseRestoreResult, MiseError> {
    let overview = inspect(remote_path)?;
    let current_plan = plan_from_overview(&overview);
    if current_plan.plan_id != plan_id {
        return Err(MiseError {
            code: "PLAN_STALE".into(),
            message: "mise 工具状态或配置已变化，请重新生成恢复计划后再执行。".into(),
        });
    }
    let mise = components::resolve_executable(Component::Mise).ok_or_else(|| MiseError {
        code: "MISE_MISSING".into(),
        message: "未找到可用的 mise 可执行文件，请先在基础组件中安装。".into(),
    })?;

    let log_dir = state_dir.join("package-restores");
    fs::create_dir_all(&log_dir).map_err(|e| MiseError {
        code: "RESTORE_LOG_ERROR".into(),
        message: format!("无法创建恢复日志目录：{e}"),
    })?;
    let log_path = log_dir.join("mise-latest.log");
    let mut log_file = File::create(&log_path).map_err(|e| MiseError {
        code: "RESTORE_LOG_ERROR".into(),
        message: format!("无法创建恢复日志文件：{e}"),
    })?;

    let filter: Option<BTreeSet<&str>> =
        only_ids.and_then(|ids| (!ids.is_empty()).then(|| ids.iter().map(String::as_str).collect()));

    let mut installed = Vec::new();
    let mut skipped_installed = Vec::new();
    let mut failed = Vec::new();

    for step in &current_plan.steps {
        if let Some(ref selected) = filter {
            if !selected.contains(step.id.as_str()) && !selected.contains(step.name.as_str()) {
                continue;
            }
        }
        match step.action.as_str() {
            "skip_installed" => {
                let _ = writeln!(log_file, "[SKIP_INSTALLED] {}", step.id);
                skipped_installed.push(step.id.clone());
            }
            "install" => {
                let spec = format!("{}@{}", step.name, step.desired_version);
                let _ = writeln!(log_file, "$ {} install {}", mise.display(), spec);
                match run_mise_command(&mise, &["install", &spec], Duration::from_secs(300)) {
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
                                .unwrap_or_else(|| "mise install 返回非零退出码。".into());
                            failed.push(MiseRestoreFailure {
                                id: step.id.clone(),
                                name: step.name.clone(),
                                desired_version: step.desired_version.clone(),
                                message: detail,
                            });
                        }
                    }
                    Err(err) => {
                        let _ = writeln!(log_file, "[ERROR] {err}");
                        failed.push(MiseRestoreFailure {
                            id: step.id.clone(),
                            name: step.name.clone(),
                            desired_version: step.desired_version.clone(),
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

    Ok(MiseRestoreResult {
        plan_id: current_plan.plan_id,
        status: status.into(),
        installed,
        skipped_installed,
        failed,
        log_path: log_path.display().to_string(),
    })
}

fn validate_remote_dir(remote_path: &Path) -> Result<(), MiseError> {
    if !remote_path.is_absolute() {
        return Err(MiseError {
            code: "INVALID_WORKSPACE_PATH".into(),
            message: "共享配置目录必须是绝对路径。".into(),
        });
    }
    if !remote_path.is_dir() {
        return Err(MiseError {
            code: "WORKSPACE_NOT_FOUND".into(),
            message: format!("共享配置目录不存在：{}", remote_path.display()),
        });
    }
    Ok(())
}

fn load_mise_config(remote_path: &Path) -> Result<(Option<String>, Vec<ParsedTool>), MiseError> {
    for rel_path in MISE_CONFIG_CANDIDATES {
        let full_path = remote_path.join(rel_path);
        if !full_path.is_file() {
            continue;
        }
        let content = fs::read_to_string(&full_path).map_err(|e| MiseError {
            code: "MISE_CONFIG_READ_FAILED".into(),
            message: format!("读取 {} 失败：{e}", full_path.display()),
        })?;
        let tools = parse_mise_tools_toml(&content, rel_path);
        return Ok((Some((*rel_path).to_owned()), tools));
    }
    Ok((None, Vec::new()))
}

fn parse_mise_tools_toml(content: &str, source_file: &str) -> Vec<ParsedTool> {
    let mut in_tools = false;
    let mut buffer = String::new();
    let mut brace_depth = 0i32;
    let mut bracket_depth = 0i32;
    let mut tools = Vec::new();
    let mut seen = BTreeSet::new();

    for raw_line in content.lines() {
        let clean = strip_toml_comment(raw_line);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            continue;
        }
        if brace_depth == 0 && bracket_depth == 0 && trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_tools = trimmed == "[tools]";
            buffer.clear();
            continue;
        }
        if !in_tools {
            continue;
        }
        if !buffer.is_empty() {
            buffer.push(' ');
        }
        buffer.push_str(trimmed);
        update_depths(trimmed, &mut brace_depth, &mut bracket_depth);

        if brace_depth <= 0 && bracket_depth <= 0 {
            brace_depth = 0;
            bracket_depth = 0;
            if let Some(parsed) = parse_tool_assignment(&buffer, source_file) {
                if seen.insert(parsed.name.clone()) {
                    tools.push(parsed);
                }
            }
            buffer.clear();
        }
    }

    tools
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_double {
            escaped = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '#' && !in_double && !in_single {
            return &line[..idx];
        }
    }
    line
}

fn update_depths(segment: &str, brace_depth: &mut i32, bracket_depth: &mut i32) {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in segment.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_double {
            escaped = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if !in_double && !in_single {
            match ch {
                '{' => *brace_depth += 1,
                '}' => *brace_depth -= 1,
                '[' => *bracket_depth += 1,
                ']' => *bracket_depth -= 1,
                _ => {}
            }
        }
    }
}

fn parse_tool_assignment(statement: &str, source_file: &str) -> Option<ParsedTool> {
    let eq_idx = find_top_level_equals(statement)?;
    let raw_key = statement[..eq_idx].trim();
    let raw_val = statement[eq_idx + 1..].trim();

    let name = unquote_key(raw_key)?;
    if !is_safe_tool_name(&name) {
        return None;
    }
    let desired_version = extract_desired_version(raw_val)?;
    if !is_safe_version(&desired_version) {
        return None;
    }
    let backend = if let Some((prefix, _)) = name.split_once(':') {
        prefix.to_owned()
    } else {
        "core".to_owned()
    };

    Some(ParsedTool {
        name,
        backend,
        desired_version,
        source_file: source_file.to_owned(),
    })
}

fn find_top_level_equals(s: &str) -> Option<usize> {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_double {
            escaped = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '=' && !in_double && !in_single {
            return Some(idx);
        }
    }
    None
}

fn unquote_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
    {
        let inner = &trimmed[1..trimmed.len() - 1];
        return (!inner.trim().is_empty()).then(|| inner.trim().to_owned());
    }
    Some(trimmed.to_owned())
}

fn extract_desired_version(raw_val: &str) -> Option<String> {
    let trimmed = raw_val.trim();
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        return first_quoted(trimmed);
    }
    if trimmed.starts_with('[') {
        return first_quoted(trimmed);
    }
    if trimmed.starts_with('{') {
        let inner = trimmed.trim_start_matches('{').trim_end_matches('}');
        for part in inner.split(',') {
            let seg = part.trim();
            if let Some(rest) = seg.strip_prefix("version") {
                let rest = rest.trim_start();
                if let Some(after_eq) = rest.strip_prefix('=') {
                    if let Some(ver) = first_quoted(after_eq.trim()) {
                        return Some(ver);
                    }
                }
            }
        }
    }
    None
}

fn first_quoted(input: &str) -> Option<String> {
    let mut chars = input.char_indices();
    let (start_idx, quote) = chars.find(|(_, c)| *c == '"' || *c == '\'')?;
    let rest = &input[start_idx + quote.len_utf8()..];
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            let trimmed = out.trim();
            return (!trimmed.is_empty()).then(|| trimmed.to_owned());
        } else {
            out.push(ch);
        }
    }
    None
}

fn is_safe_tool_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ':' | '@' | '/' | '_' | '-' | '.' | '+')
        })
}

fn is_safe_version(version: &str) -> bool {
    !version.is_empty()
        && !version.starts_with('-')
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

fn lookup_installed_versions(
    tool_name: &str,
    installed: &BTreeMap<String, Vec<String>>,
) -> Vec<String> {
    if let Some(list) = installed.get(tool_name) {
        return list.clone();
    }
    if let Some((_, short)) = tool_name.split_once(':') {
        if let Some(list) = installed.get(short) {
            return list.clone();
        }
    }
    Vec::new()
}

fn version_satisfied(desired: &str, installed_versions: &[String]) -> bool {
    if installed_versions.is_empty() {
        return false;
    }
    if desired == "latest" {
        return true;
    }
    installed_versions.iter().any(|ver| {
        ver == desired
            || ver.starts_with(&format!("{desired}."))
            || ver.starts_with(&format!("{desired}-"))
    })
}

fn query_installed_tools(mise: &Path) -> BTreeMap<String, Vec<String>> {
    let Ok(output) = run_mise_command(mise, &["ls", "--installed", "--json"], Duration::from_secs(15))
    else {
        return BTreeMap::new();
    };
    if !output.success {
        return BTreeMap::new();
    }
    parse_mise_ls_json(&output.stdout)
}

pub fn parse_mise_ls_json(json_str: &str) -> BTreeMap<String, Vec<String>> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(json_str) else {
        return BTreeMap::new();
    };
    let mut result = BTreeMap::new();
    for (tool_name, entry_val) in map {
        if let Value::Array(arr) = entry_val {
            let mut versions = Vec::new();
            for item in arr {
                if let Some(ver) = item.get("version").and_then(Value::as_str) {
                    if !ver.is_empty() {
                        versions.push(ver.to_owned());
                    }
                }
            }
            if !versions.is_empty() {
                result.insert(tool_name, versions);
            }
        }
    }
    result
}

struct CmdOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_mise_command(mise: &Path, args: &[&str], timeout: Duration) -> Result<CmdOutput, String> {
    let mut command = Command::new(mise);
    command
        .args(args)
        .env("MISE_YES", "1")
        .env("MISE_QUIET", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("启动 mise 失败：{e}"))?;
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
                return Err("mise 命令执行超时。".into());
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
    include!("mise_manager_tests.rs");
}
