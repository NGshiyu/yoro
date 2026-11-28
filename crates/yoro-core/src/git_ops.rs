use crate::components::{command_output, inspect_tool, Component};
use git2::{BranchType, Repository, StatusOptions};
use serde::Serialize;
use std::{path::Path, process::Command, time::Duration};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub ahead: usize,
    pub behind: usize,
    pub dirty: usize,
}

#[derive(Debug, Serialize)]
pub struct GitError {
    pub code: &'static str,
    pub message: String,
}

fn error(code: &'static str, message: impl Into<String>) -> GitError {
    GitError {
        code,
        message: message.into(),
    }
}

pub fn check_git_status(path: &Path, expected_url: Option<&str>) -> Result<GitStatus, GitError> {
    let git = inspect_tool(Component::Git);
    if git.status != "ready" {
        return Err(error(
            if git.status == "missing" {
                "GIT_MISSING"
            } else if git.status == "blocked" {
                "GIT_DEPENDENCY_MISSING"
            } else {
                "GIT_BROKEN"
            },
            if git.status == "missing" {
                "Git 未安装，请在基础组件中安装。"
            } else if git.status == "blocked" {
                "Git 需要 Apple 命令行工具，请先在基础组件中安装或配置前置工具。"
            } else {
                "Git 已找到但无法运行，请在基础组件中查看详情。"
            },
        ));
    }
    let repo = Repository::open(path).map_err(|_| {
        error(
            "REPOSITORY_MISSING",
            "共享配置目录尚未初始化为 Git 仓库。保存 URL 不会自动下载仓库。",
        )
    })?;
    let remote = repo
        .find_remote("origin")
        .map_err(|_| error("REMOTE_MISSING", "此 Git 仓库未配置 origin 远程地址。"))?;
    if expected_url.is_some_and(|url| remote.url() != Some(url)) {
        return Err(error(
            "REMOTE_MISMATCH",
            "保存的仓库 URL 与本地 origin 不一致，未检查其他远程仓库。",
        ));
    }
    drop(remote);
    let mut fetch = Command::new(
        git.executable
            .ok_or_else(|| error("GIT_MISSING", "Git 未安装。"))?,
    );
    fetch
        .arg("-C")
        .arg(path)
        .args(["fetch", "--quiet", "--no-tags", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=15",
        );
    let result = command_output(&mut fetch, Duration::from_secs(45)).map_err(|_| {
        error(
            "FETCH_FAILED",
            "无法获取远程提交：连接超时或 Git 进程不可用。",
        )
    })?;
    if !result.success {
        // Transport errors can contain credential-bearing URLs.
        return Err(error(
            "FETCH_FAILED",
            "无法获取远程提交，请检查网络、仓库地址和访问权限。",
        ));
    }
    compare_commits(&repo)
}

fn compare_commits(repo: &Repository) -> Result<GitStatus, GitError> {
    let head = repo
        .head()
        .map_err(|_| error("NO_COMMITS", "本地仓库尚无提交，无法比较远程状态。"))?;
    if !head.is_branch() {
        return Err(error(
            "DETACHED_HEAD",
            "当前未处于分支上，无法确定要比较的远程分支。",
        ));
    }
    let branch_name = head
        .shorthand()
        .ok_or_else(|| error("NO_BRANCH", "无法读取当前分支。"))?;
    let branch = repo
        .find_branch(branch_name, BranchType::Local)
        .map_err(|_| error("NO_BRANCH", "无法读取当前分支。"))?;
    let upstream = match branch.upstream() {
        Ok(upstream) => {
            if !upstream
                .get()
                .name()
                .unwrap_or_default()
                .starts_with("refs/remotes/origin/")
            {
                return Err(error(
                    "UPSTREAM_MISMATCH",
                    "当前分支跟踪的远程不是 origin，无法比较所配置的仓库。",
                ));
            }
            upstream.into_reference()
        }
        Err(_) => repo
            .find_reference(&format!("refs/remotes/origin/{branch_name}"))
            .map_err(|_| {
                error(
                    "UPSTREAM_MISSING",
                    "远程仓库没有当前分支，请先设置分支跟踪关系或推送分支。",
                )
            })?,
    };
    let local = head
        .target()
        .ok_or_else(|| error("NO_COMMITS", "本地仓库尚无提交。"))?;
    let remote = upstream
        .target()
        .ok_or_else(|| error("NO_REMOTE_COMMITS", "远程分支尚无提交。"))?;
    let (ahead, behind) = repo
        .graph_ahead_behind(local, remote)
        .map_err(|_| error("COMPARE_FAILED", "本地与远程提交无法比较。"))?;
    let statuses = repo
        .statuses(Some(
            StatusOptions::new()
                .include_untracked(true)
                .recurse_untracked_dirs(true),
        ))
        .map_err(|_| {
            error(
                "WORKTREE_UNREADABLE",
                "无法检查共享配置目录中的未提交更改。",
            )
        })?;
    Ok(GitStatus {
        ahead,
        behind,
        dirty: statuses.len(),
    })
}

pub fn clone_repository(url: &str, target_path: &Path) -> Result<(), String> {
    git2::build::RepoBuilder::new()
        .clone(url, target_path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn pull_repository(path: &Path) -> Result<(), String> {
    let status = check_git_status(path, None).map_err(|error| error.message)?;
    if status.dirty > 0 {
        return Err("共享配置有未提交的更改，请先处理本地更改再拉取。".into());
    }
    if status.ahead > 0 && status.behind > 0 {
        return Err("本地与远程已有分叉，请先手动合并；yoro 不会覆盖本地提交。".into());
    }
    if status.behind == 0 {
        return Ok(());
    }
    let git = inspect_tool(Component::Git)
        .executable
        .ok_or("Git 未安装。")?;
    let mut command = Command::new(git);
    command
        .arg("-C")
        .arg(path)
        .args(["pull", "--ff-only", "--no-rebase", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=15",
        );
    let result = command_output(&mut command, Duration::from_secs(60))?;
    if result.success {
        Ok(())
    } else {
        Err("拉取失败，未强制覆盖本地文件或提交。".into())
    }
}

#[cfg(all(test, yoro_internal_tests))]
mod tests {
    include!("git_ops_tests.rs");
}
