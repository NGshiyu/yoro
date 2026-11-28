mod permissions;

use yoro_core::workspace::{self, WorkspaceMode, WorkspaceRequest};
use yoro_core::{
    capabilities, homebrew_manager, inspect, mise_manager, plan, ssh_manager, Response,
    SCHEMA_VERSION,
};
use serde::Serialize;
use serde_json::{json, to_string};
use std::{
    collections::BTreeSet,
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};

type CliResult = Result<String, (String, String)>;

fn failure(code: &str, message: impl Into<String>) -> (String, String) {
    (code.into(), message.into())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err((code, message)) => {
            println!(
                "{}",
                json!({"schemaVersion":SCHEMA_VERSION,"workspaceId":null,"status":"error","errorCode":code,"data":{"message":message}})
            );
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> CliResult {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(failure("INVALID_ARGUMENT", usage()));
    };
    if matches!(command, "version" | "--version" | "-V") {
        if args[1..].iter().any(|arg| arg != "--json") {
            return Err(failure("INVALID_ARGUMENT", usage()));
        }
        let build = yoro_core::build_info::current();
        return if args.iter().any(|arg| arg == "--json") {
            to_string(&build).map_err(|e| failure("INTERNAL", e.to_string()))
        } else {
            Ok(format!("yoro {} ({})", build.version, build.build_id))
        };
    }
    if command == "capabilities" {
        return to_string(&capabilities()).map_err(|e| failure("INTERNAL", e.to_string()));
    }
    if command == "platform" {
        if args[1..].iter().any(|arg| arg != "--json") {
            return Err(failure("INVALID_ARGUMENT", usage()));
        }
        return to_string(&yoro_core::platform()).map_err(|e| failure("INTERNAL", e.to_string()));
    }
    if command == "workspace" {
        return run_workspace(&args[1..]);
    }
    if command == "components" {
        return run_components(&args[1..]);
    }
    if command == "permissions" {
        return permissions::run_permissions(&args[1..]);
    }
    if command == "ssh" {
        return run_ssh(&args[1..]);
    }
    if command == "homebrew" {
        return run_homebrew(&args[1..]);
    }
    if command == "mise" {
        return run_mise(&args[1..]);
    }
    if !matches!(command, "inspect" | "plan") {
        return Err(failure(
            "UNAVAILABLE",
            format!("command {command} is not implemented; {}", usage()),
        ));
    }
    let mut remote = None;
    let mut local = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => index += 1,
            "--remote" | "--local" => {
                let flag = args[index].as_str();
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", format!("{flag} needs a path")))?;
                if flag == "--remote" {
                    remote = Some(PathBuf::from(value));
                } else {
                    local = Some(PathBuf::from(value));
                }
                index += 2;
            }
            flag => {
                return Err(failure(
                    "INVALID_ARGUMENT",
                    format!("unknown option {flag}"),
                ))
            }
        }
    }
    let remote = remote.ok_or_else(|| failure("INVALID_ARGUMENT", "--remote is required"))?;
    if command == "inspect" {
        serialize(inspect(&remote, local.as_deref()))
    } else {
        serialize(plan(&remote, local.as_deref()))
    }
}

fn serialize<T: Serialize>(result: Result<Response<T>, String>) -> CliResult {
    let response = result.map_err(|e| failure("INSPECTION_FAILED", e))?;
    to_string(&response).map_err(|e| failure("INTERNAL", e.to_string()))
}

fn usage() -> String {
    "usage: yoro version [--json] | yoro capabilities|platform --json | yoro permissions inspect --json [--state-dir DIR] | yoro inspect|plan --remote DIR [--local DIR] --json | yoro workspace preview|save|current [OPTIONS] --json | yoro components inspect|install-status|install [command_line_tools|git|brew|mise|python3] [--method official|homebrew] [--state-dir DIR] --json | yoro ssh hosts|import|inspect|check [OPTIONS] --json | yoro homebrew inspect|plan|restore [OPTIONS] --json | yoro mise inspect|plan|restore [OPTIONS] --json".into()
}

fn run_components(args: &[String]) -> CliResult {
    use yoro_core::{
        component_install,
        components::{self, Component, InstallMethod},
    };
    let action = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| failure("INVALID_ARGUMENT", usage()))?;
    let mut component = None;
    let mut method = InstallMethod::Official;
    let mut method_seen = false;
    let mut state = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => index += 1,
            "--state-dir" if state.is_none() => {
                let path = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--state-dir requires a path"))?;
                if !Path::new(path).is_absolute() {
                    return Err(failure("INVALID_ARGUMENT", "--state-dir must be absolute"));
                }
                state = Some(PathBuf::from(path));
                index += 2;
            }
            "--method" if action == "install" && !method_seen => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--method requires a value"))?;
                method = match value.as_str() {
                    "official" => InstallMethod::Official,
                    "homebrew" => InstallMethod::Homebrew,
                    _ => {
                        return Err(failure(
                            "INVALID_ARGUMENT",
                            "--method must be official or homebrew",
                        ))
                    }
                };
                method_seen = true;
                index += 2;
            }
            name if action == "install" && component.is_none() => {
                component = Some(match name {
                    "command_line_tools" => Component::CommandLineTools,
                    "git" => Component::Git,
                    "brew" => Component::Brew,
                    "mise" => Component::Mise,
                    "python3" => Component::Python3,
                    _ => {
                        return Err(failure(
                            "INVALID_ARGUMENT",
                            "component must be command_line_tools, git, brew, mise or python3",
                        ))
                    }
                });
                index += 1;
            }
            _ => return Err(failure("INVALID_ARGUMENT", usage())),
        }
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| failure("INVALID_ARGUMENT", "HOME must be absolute"))?;
    let xdg = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let state = state.unwrap_or_else(|| default_state_dir(&home, env::consts::OS, xdg.as_deref()));
    match action {
        "inspect" => workspace_response(None, components::inspect_tools()),
        "install-status" => workspace_response(
            None,
            component_install::current(&state)
                .map_err(|e| failure("COMPONENT_INSTALL_STATUS", e))?,
        ),
        "install" => workspace_response(
            None,
            component_install::start(
                component
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "install requires a component"))?,
                method,
                &home,
                &state,
            )
            .map_err(|e| failure("COMPONENT_INSTALL_FAILED", e))?,
        ),
        _ => Err(failure("INVALID_ARGUMENT", usage())),
    }
}

fn run_ssh(args: &[String]) -> CliResult {
    let action = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| failure("INVALID_ARGUMENT", usage()))?;
    if !matches!(action, "hosts" | "import" | "inspect" | "check") {
        return Err(failure("INVALID_ARGUMENT", usage()));
    }
    let mut state = None;
    let mut values = Vec::new();
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => index += 1,
            "--state-dir" if state.is_none() => {
                let path = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--state-dir requires a path"))?;
                if !Path::new(path).is_absolute() {
                    return Err(failure("INVALID_ARGUMENT", "--state-dir must be absolute"));
                }
                state = Some(PathBuf::from(path));
                index += 2;
            }
            value if !value.starts_with("--") => {
                values.push(value.to_owned());
                index += 1;
            }
            _ => return Err(failure("INVALID_ARGUMENT", usage())),
        }
    }
    if (action == "hosts" && !values.is_empty())
        || (matches!(action, "inspect" | "check") && values.len() != 1)
        || (action == "import" && values.is_empty())
    {
        return Err(failure("INVALID_ARGUMENT", usage()));
    }
    if action == "import" && values.iter().any(|path| !Path::new(path).is_absolute()) {
        return Err(failure(
            "INVALID_ARGUMENT",
            "ssh import requires absolute file paths",
        ));
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| failure("INVALID_ARGUMENT", "HOME must be absolute"))?;
    let xdg = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let state = state.unwrap_or_else(|| default_state_dir(&home, env::consts::OS, xdg.as_deref()));
    let workspace = workspace::load(&state)
        .map_err(|error| (error.code, error.message))?
        .ok_or_else(|| {
            failure(
                "SSH_WORKSPACE_REQUIRED",
                "configure a workspace before using SSH commands",
            )
        })?;
    let local = Path::new(&workspace.local_path);
    let workspace_id = Some(workspace.workspace_id.clone());
    match action {
        "hosts" => workspace_response(
            workspace_id,
            ssh_manager::configured_hosts(local, workspace.repository_url.as_deref())
                .map_err(|error| (error.code, error.message))?,
        ),
        "import" => {
            let selected = values.into_iter().map(PathBuf::from).collect::<Vec<_>>();
            let mut result = ssh_manager::import_files(local, &home, &selected)
                .map_err(|error| (error.code, error.message))?;
            result.hosts =
                ssh_manager::configured_hosts(local, workspace.repository_url.as_deref())
                    .map_err(|error| (error.code, error.message))?;
            workspace_response(workspace_id, result)
        }
        "inspect" => workspace_response(
            workspace_id,
            ssh_manager::inspect_connection(
                local,
                &home,
                workspace.repository_url.as_deref(),
                &values[0],
            )
            .map_err(|error| (error.code, error.message))?,
        ),
        "check" => workspace_response(
            workspace_id,
            ssh_manager::check_connectivity(
                local,
                &home,
                workspace.repository_url.as_deref(),
                &values[0],
            )
            .map_err(|error| (error.code, error.message))?,
        ),
        _ => unreachable!(),
    }
}

struct WorkspaceArgs {
    action: String,
    request: WorkspaceRequest,
    plan_id: Option<String>,
    state_dir: Option<PathBuf>,
}

fn parse_workspace_args(args: &[String]) -> Result<WorkspaceArgs, (String, String)> {
    let action = args.first().ok_or_else(|| {
        failure(
            "INVALID_ARGUMENT",
            "workspace requires preview, save, or current",
        )
    })?;
    if !matches!(action.as_str(), "preview" | "save" | "current") {
        return Err(failure(
            "UNAVAILABLE",
            format!("workspace command {action} is not implemented"),
        ));
    }
    let mut repository_url = None;
    let mut parent_path = None;
    let mut remote_path = None;
    let mut local_path = None;
    let mut plan_id = None;
    let mut state_dir = None;
    let mut seen = BTreeSet::new();
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        if !matches!(
            flag,
            "--repository-url"
                | "--json"
                | "--parent"
                | "--remote"
                | "--local"
                | "--state-dir"
                | "--plan-id"
        ) {
            return Err(failure(
                "INVALID_ARGUMENT",
                format!("unknown option {flag}"),
            ));
        }
        if !seen.insert(flag) {
            return Err(failure(
                "INVALID_ARGUMENT",
                format!("duplicate option {flag}"),
            ));
        }
        if flag == "--json" {
            index += 1;
            continue;
        }
        let value = args
            .get(index + 1)
            .filter(|value| {
                (flag == "--repository-url" || !value.is_empty()) && !value.starts_with("--")
            })
            .ok_or_else(|| failure("INVALID_ARGUMENT", format!("{flag} needs a value")))?;
        match flag {
            "--repository-url" => repository_url = Some(value.clone()),
            "--parent" => parent_path = Some(value.clone()),
            "--remote" => remote_path = Some(value.clone()),
            "--local" => local_path = Some(value.clone()),
            "--state-dir" => state_dir = Some(PathBuf::from(value)),
            "--plan-id" => plan_id = Some(value.clone()),
            _ => unreachable!(),
        }
        index += 2;
    }
    let has_existing_paths = remote_path.is_some() || local_path.is_some();
    if parent_path.is_some() && has_existing_paths {
        return Err(failure(
            "INVALID_ARGUMENT",
            "--parent cannot be combined with --remote or --local",
        ));
    }
    if has_existing_paths && (remote_path.is_none() || local_path.is_none()) {
        return Err(failure(
            "INVALID_ARGUMENT",
            "existing mode requires both --remote and --local",
        ));
    }
    if action == "current"
        && (repository_url.is_some()
            || parent_path.is_some()
            || has_existing_paths
            || plan_id.is_some())
    {
        return Err(failure(
            "INVALID_ARGUMENT",
            "workspace current only accepts --state-dir and --json",
        ));
    }
    if action == "save" && plan_id.is_none() {
        return Err(failure(
            "INVALID_ARGUMENT",
            "workspace save requires --plan-id from workspace preview",
        ));
    }
    if action != "save" && plan_id.is_some() {
        return Err(failure(
            "INVALID_ARGUMENT",
            "--plan-id is only accepted by workspace save",
        ));
    }
    if state_dir.as_ref().is_some_and(|path| !path.is_absolute()) {
        return Err(failure(
            "INVALID_ARGUMENT",
            "--state-dir must be an absolute path",
        ));
    }
    Ok(WorkspaceArgs {
        action: action.clone(),
        request: WorkspaceRequest {
            repository_url,
            mode: if has_existing_paths {
                WorkspaceMode::Existing
            } else {
                WorkspaceMode::Create
            },
            parent_path,
            remote_path,
            local_path,
        },
        plan_id,
        state_dir,
    })
}

fn default_state_dir(home: &Path, platform: &str, xdg_data_home: Option<&Path>) -> PathBuf {
    match platform {
        "macos" => home.join("Library/Application Support/dev.yoro.desktop"),
        _ => xdg_data_home
            .filter(|path| path.is_absolute())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local/share"))
            .join("dev.yoro.desktop"),
    }
}

fn run_workspace(args: &[String]) -> CliResult {
    let options = parse_workspace_args(args)?;
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| failure("WORKSPACE_INVALID_PATH", "HOME must be an absolute path"))?;
    let xdg_data_home = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let state_dir = options
        .state_dir
        .unwrap_or_else(|| default_state_dir(&home, env::consts::OS, xdg_data_home.as_deref()));
    let map_workspace_error = |error: workspace::WorkspaceError| (error.code, error.message);
    match options.action.as_str() {
        "preview" => {
            let preview = workspace::preview(&options.request, &home, &state_dir)
                .map_err(map_workspace_error)?;
            workspace_response(None, preview)
        }
        "save" => {
            let saved = workspace::save(
                &options.request,
                options.plan_id.as_deref().unwrap(),
                &home,
                &state_dir,
            )
            .map_err(map_workspace_error)?;
            workspace_response(Some(saved.workspace_id.clone()), saved)
        }
        "current" => {
            let current = workspace::load(&state_dir).map_err(map_workspace_error)?;
            workspace_response(
                current
                    .as_ref()
                    .map(|workspace| workspace.workspace_id.clone()),
                current,
            )
        }
        _ => unreachable!(),
    }
}

fn workspace_response<T: Serialize>(workspace_id: Option<String>, data: T) -> CliResult {
    to_string(&json!({
        "schemaVersion": SCHEMA_VERSION,
        "workspaceId": workspace_id,
        "status": "ok",
        "errorCode": null,
        "data": data,
    }))
    .map_err(|e| failure("INTERNAL", e.to_string()))
}

struct PackageCliArgs {
    action: String,
    remote: PathBuf,
    workspace_id: Option<String>,
    state_dir: PathBuf,
    plan_id: Option<String>,
    only_ids: Vec<String>,
}

fn parse_package_cli_args(
    args: &[String],
    manager: &str,
) -> Result<PackageCliArgs, (String, String)> {
    let action = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| failure("INVALID_ARGUMENT", usage()))?;
    if !matches!(action, "inspect" | "plan" | "restore") {
        return Err(failure("INVALID_ARGUMENT", usage()));
    }
    let mut remote = None;
    let mut state = None;
    let mut plan_id = None;
    let mut only_ids = Vec::new();
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => index += 1,
            "--remote" if remote.is_none() => {
                let path = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--remote requires a path"))?;
                if !Path::new(path).is_absolute() {
                    return Err(failure("INVALID_ARGUMENT", "--remote must be absolute"));
                }
                remote = Some(PathBuf::from(path));
                index += 2;
            }
            "--state-dir" if state.is_none() => {
                let path = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--state-dir requires a path"))?;
                if !Path::new(path).is_absolute() {
                    return Err(failure("INVALID_ARGUMENT", "--state-dir must be absolute"));
                }
                state = Some(PathBuf::from(path));
                index += 2;
            }
            "--plan-id" if action == "restore" && plan_id.is_none() => {
                let id = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--plan-id requires a value"))?;
                plan_id = Some(id.clone());
                index += 2;
            }
            "--only" if action == "restore" => {
                let item = args.get(index + 1).ok_or_else(|| {
                    failure("INVALID_ARGUMENT", "--only requires an item id or name")
                })?;
                only_ids.push(item.clone());
                index += 2;
            }
            _ => return Err(failure("INVALID_ARGUMENT", usage())),
        }
    }
    if action == "restore" && plan_id.is_none() {
        return Err(failure(
            "INVALID_ARGUMENT",
            format!("{manager} restore requires --plan-id"),
        ));
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| failure("INVALID_ARGUMENT", "HOME must be absolute"))?;
    let xdg = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let state_dir =
        state.unwrap_or_else(|| default_state_dir(&home, env::consts::OS, xdg.as_deref()));

    let (remote, workspace_id) = if let Some(remote_dir) = remote {
        let ws_id = workspace::load(&state_dir)
            .ok()
            .flatten()
            .filter(|ws| Path::new(&ws.remote_path) == remote_dir)
            .map(|ws| ws.workspace_id);
        (remote_dir, ws_id)
    } else {
        let ws = workspace::load(&state_dir)
            .map_err(|error| (error.code, error.message))?
            .ok_or_else(|| {
                failure(
                    "WORKSPACE_REQUIRED",
                    format!(
                        "configure a workspace or pass --remote before using {manager} commands"
                    ),
                )
            })?;
        (PathBuf::from(ws.remote_path), Some(ws.workspace_id))
    };

    Ok(PackageCliArgs {
        action: action.to_owned(),
        remote,
        workspace_id,
        state_dir,
        plan_id,
        only_ids,
    })
}

fn run_homebrew(args: &[String]) -> CliResult {
    let opts = parse_package_cli_args(args, "homebrew")?;
    let map_err = |e: homebrew_manager::HomebrewError| (e.code, e.message);
    match opts.action.as_str() {
        "inspect" => workspace_response(
            opts.workspace_id,
            homebrew_manager::inspect(&opts.remote).map_err(map_err)?,
        ),
        "plan" => workspace_response(
            opts.workspace_id,
            homebrew_manager::plan(&opts.remote).map_err(map_err)?,
        ),
        "restore" => {
            let only = (!opts.only_ids.is_empty()).then_some(opts.only_ids.as_slice());
            workspace_response(
                opts.workspace_id,
                homebrew_manager::restore(
                    &opts.remote,
                    opts.plan_id.as_deref().unwrap(),
                    only,
                    &opts.state_dir,
                )
                .map_err(map_err)?,
            )
        }
        _ => unreachable!(),
    }
}

fn run_mise(args: &[String]) -> CliResult {
    let opts = parse_package_cli_args(args, "mise")?;
    let map_err = |e: mise_manager::MiseError| (e.code, e.message);
    match opts.action.as_str() {
        "inspect" => workspace_response(
            opts.workspace_id,
            mise_manager::inspect(&opts.remote).map_err(map_err)?,
        ),
        "plan" => workspace_response(
            opts.workspace_id,
            mise_manager::plan(&opts.remote).map_err(map_err)?,
        ),
        "restore" => {
            let only = (!opts.only_ids.is_empty()).then_some(opts.only_ids.as_slice());
            workspace_response(
                opts.workspace_id,
                mise_manager::restore(
                    &opts.remote,
                    opts.plan_id.as_deref().unwrap(),
                    only,
                    &opts.state_dir,
                )
                .map_err(map_err)?,
            )
        }
        _ => unreachable!(),
    }
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("main_tests.rs");
}
