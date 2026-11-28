use crate::{default_state_dir, failure, usage, workspace_response, CliResult};
use yoro_core::permissions;
use std::{
    env,
    path::{Path, PathBuf},
};

pub(crate) fn run_permissions(args: &[String]) -> CliResult {
    let state_dir = parse_args(args)?;
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| failure("INVALID_ARGUMENT", "HOME must be absolute"))?;
    let xdg = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let state =
        state_dir.unwrap_or_else(|| default_state_dir(&home, env::consts::OS, xdg.as_deref()));
    workspace_response(None, permissions::inspect(&home, &state))
}

fn parse_args(args: &[String]) -> Result<Option<PathBuf>, (String, String)> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err(failure("INVALID_ARGUMENT", usage()));
    };
    if action != "inspect" {
        return Err(failure("INVALID_ARGUMENT", usage()));
    }
    let mut json_seen = false;
    let mut state_dir = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--json" if !json_seen => {
                json_seen = true;
                index += 1;
            }
            "--state-dir" if state_dir.is_none() => {
                let path = args
                    .get(index + 1)
                    .ok_or_else(|| failure("INVALID_ARGUMENT", "--state-dir requires a path"))?;
                if !Path::new(path).is_absolute() {
                    return Err(failure("INVALID_ARGUMENT", "--state-dir must be absolute"));
                }
                state_dir = Some(PathBuf::from(path));
                index += 2;
            }
            _ => return Err(failure("INVALID_ARGUMENT", usage())),
        }
    }
    if !json_seen {
        return Err(failure(
            "INVALID_ARGUMENT",
            "permissions inspect requires --json",
        ));
    }
    Ok(state_dir)
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("permissions/tests.rs");
}
