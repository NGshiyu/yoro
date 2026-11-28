use serde::Serialize;
use serde_yaml::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub mod build_info;
pub mod component_install;
pub mod components;
pub mod git_ops;
pub mod homebrew_manager;
pub mod mise_manager;
pub mod permissions;
pub mod ssh_manager;
pub mod terminal_path;
pub mod workspace;
pub use components::ToolState;

pub const SCHEMA_VERSION: &str = "0.1.0";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response<T: Serialize> {
    pub schema_version: &'static str,
    pub workspace_id: Option<String>,
    pub status: &'static str,
    pub error_code: Option<&'static str>,
    pub data: T,
}

fn response<T: Serialize>(workspace_id: Option<String>, data: T) -> Response<T> {
    Response {
        schema_version: SCHEMA_VERSION,
        workspace_id,
        status: "ok",
        error_code: None,
        data,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub protocol_version: &'static str,
    pub available: Vec<&'static str>,
    pub unavailable: Vec<&'static str>,
}

pub fn capabilities() -> Response<Capabilities> {
    response(
        None,
        Capabilities {
            protocol_version: "0.1",
            available: vec![
                "capabilities",
                "version",
                "platform",
                "inspect",
                "plan-preview",
                "workspace-preview",
                "workspace-save",
                "workspace-current",
                "components-inspect",
                "components-install",
                "components-install-status",
                "ssh-hosts",
                "ssh-import",
                "ssh-connectivity-check",
                "homebrew-inspect",
                "homebrew-plan",
                "homebrew-restore",
                "mise-inspect",
                "mise-plan",
                "mise-restore",
            ],
            unavailable: vec![
                "config-save",
                "plan-execute",
                "history",
                "restore",
                "git-sync",
            ],
        },
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Platform {
    pub os: String,
    pub architecture: String,
    pub support: &'static str,
}

pub fn platform() -> Response<Platform> {
    response(
        None,
        Platform {
            os: std::env::consts::OS.into(),
            architecture: std::env::consts::ARCH.into(),
            support: "unverified",
        },
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSummary {
    pub scope: &'static str,
    pub path: String,
    pub status: &'static str,
    pub fingerprint: Option<String>,
    pub directives: Vec<Directive>,
    pub issue: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Directive {
    pub id: String,
    pub kind: String,
    pub count: usize,
    pub risk: &'static str,
    pub known_impact: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub platform: Platform,
    pub tools: Vec<ToolState>,
    pub configs: Vec<ConfigSummary>,
    pub configuration_fingerprint: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub id: String,
    pub scope: &'static str,
    pub directive: String,
    pub risk: &'static str,
    pub known_impact: bool,
    pub disposition: &'static str,
    pub confirmation_required: bool,
    pub command: Option<String>,
    pub working_directory: String,
    pub affected_paths: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub plan_id: String,
    pub configuration_fingerprint: String,
    pub machine_fingerprint: Option<String>,
    pub executable: bool,
    pub steps: Vec<PlanStep>,
    pub warnings: Vec<String>,
}

pub fn inspect(remote: &Path, local: Option<&Path>) -> Result<Response<Inspection>, String> {
    let remote = fs::canonicalize(remote).map_err(|e| format!("无法读取共享配置目录：{e}"))?;
    if !remote.is_dir() {
        return Err("共享配置路径不是文件夹。".into());
    }
    let local = match local {
        Some(p) => Some(fs::canonicalize(p).map_err(|e| format!("无法读取本机配置目录：{e}"))?),
        None => None,
    };
    if let Some(ref local) = local {
        if !local.is_dir() {
            return Err("本机配置路径不是文件夹。".into());
        }
        if local.starts_with(&remote) || remote.starts_with(local) {
            return Err("共享配置目录和本机配置目录不能相互包含。".into());
        }
    }
    let mut configs = vec![read_config(&remote.join("install.conf.yaml"), "remote")];
    if let Some(ref local) = local {
        configs.push(read_config(&local.join("install.conf.yaml"), "local"));
    }
    let configuration_fingerprint = digest(
        configs
            .iter()
            .map(|c| c.fingerprint.as_deref().unwrap_or("missing"))
            .collect::<Vec<_>>()
            .join(":")
            .as_bytes(),
    );
    let tools = components::inspect_tools();
    let workspace_id = digest(remote.to_string_lossy().as_bytes());
    Ok(response(
        Some(workspace_id),
        Inspection {
            platform: platform().data,
            tools,
            configs,
            configuration_fingerprint,
        },
    ))
}

pub fn plan(remote: &Path, local: Option<&Path>) -> Result<Response<Plan>, String> {
    let inspection = inspect(remote, local)?;
    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    for config in &inspection.data.configs {
        if config.status != "ready" {
            warnings.push(format!(
                "{}配置文件{}，未生成此目录的执行预览。",
                if config.scope == "local" {
                    "本机"
                } else {
                    "共享"
                },
                match config.status {
                    "missing" => "不存在",
                    "invalid" => "格式无效",
                    _ => "无法读取",
                }
            ));
            continue;
        }
        let base = Path::new(&config.path).parent().unwrap_or(Path::new("."));
        for directive in &config.directives {
            steps.push(PlanStep {
                id: directive.id.clone(),
                scope: config.scope,
                directive: directive.kind.clone(),
                risk: directive.risk,
                known_impact: directive.known_impact,
                disposition: "review_only",
                confirmation_required: directive.risk != "none",
                command: None,
                working_directory: base.display().to_string(),
                affected_paths: vec![],
            });
        }
    }
    warnings.push("此处仅展示配置文件中的指令摘要，尚未检查实际目标文件，也不会执行安装、链接或脚本。基础组件可在“基础组件”中单独安装。".into());
    let fingerprint = inspection.data.configuration_fingerprint.clone();
    let plan_id = digest(
        format!(
            "{}:{}",
            inspection.workspace_id.as_deref().unwrap_or(""),
            fingerprint
        )
        .as_bytes(),
    );
    Ok(response(
        inspection.workspace_id,
        Plan {
            plan_id,
            configuration_fingerprint: fingerprint,
            machine_fingerprint: None,
            executable: false,
            steps,
            warnings,
        },
    ))
}

fn read_config(path: &Path, scope: &'static str) -> ConfigSummary {
    let mut result = ConfigSummary {
        scope,
        path: path.display().to_string(),
        status: "missing",
        fingerprint: None,
        directives: vec![],
        issue: None,
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            result.status = if e.kind() == std::io::ErrorKind::NotFound {
                "missing"
            } else {
                "unknown"
            };
            result.issue = Some(e.to_string());
            return result;
        }
    };
    result.fingerprint = Some(digest(&bytes));
    let yaml: Value = match serde_yaml::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => {
            result.status = "invalid";
            result.issue = Some(e.to_string());
            return result;
        }
    };
    let Some(items) = yaml.as_sequence() else {
        result.status = "invalid";
        result.issue = Some("Dotbot 配置的顶层必须为 YAML 列表。".into());
        return result;
    };
    for (index, item) in items.iter().enumerate() {
        let Some(mapping) = item.as_mapping() else {
            result.status = "invalid";
            result.issue = Some(format!("第 {} 步必须为 YAML 键值映射。", index + 1));
            return result;
        };
        for (key, value) in mapping {
            let kind = key.as_str().unwrap_or("unknown").to_string();
            let risk = match kind.as_str() {
                "clean" | "shell" => "confirmation",
                "link" | "defaults" => "inspect_options",
                "create" => "none",
                _ => "unknown",
            };
            result.directives.push(Directive {
                id: format!("{}-{}-{}", scope, index + 1, kind),
                kind,
                count: value
                    .as_sequence()
                    .map(|x| x.len())
                    .or_else(|| value.as_mapping().map(|x| x.len()))
                    .unwrap_or(1),
                risk,
                known_impact: false, // M0 never enumerates actual target changes.
            });
        }
    }
    result.status = "ready";
    result
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("lib_tests.rs");
}
