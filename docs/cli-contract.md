# CLI 接口说明

当前 `yoro` 始终在 stdout 输出单个 JSON 对象；非零退出也如此。stderr 保留给诊断，未来进度也写 stderr。所有命令提供统一的 `schemaVersion`、`workspaceId`、`status`、`errorCode`、`data`。`workspaceId` 是共享目录规范化绝对路径的 SHA-256；它不是远端身份，也不是跨机器稳定 ID。

| 命令 | 当前状态 | 数据 | 写盘/执行 |
| --- | --- | --- | --- |
| `capabilities --json` | 可用 | 协议版本、可用/不可用能力 | 否 |
| `inspect --remote DIR [--local DIR] --json` | 可用 | 平台、工具路径、YAML 指令摘要、配置指纹 | 否 |
| `plan --remote DIR [--local DIR] --json` | 可用，M0 预览 | 计划 ID、配置指纹、只读指令清单、警告 | 否；`executable=false` |
| `workspace preview [位置参数] --json` | 可用 | 规范化路径、将创建的目录/空 YAML、登记文件、预检计划 ID | 否 |
| `workspace save [相同位置参数] --plan-id ID --json` | 可用 | 创建或选用的工作区路径与身份 | 是；仅已预览的初始化与本机登记 |
| `workspace current --json` | 可用 | 最后选用的目录对；尚未登记时 `data=null` | 否 |
| `components inspect|install-status --json` | 可用 | 组件运行状态、双安装方式或当前安装任务 | 否 |
| `components install COMPONENT [--method official|homebrew] --json` | 可用 | 安装任务、所选方式和日志位置 | 是；真实系统安装 |
| `permissions inspect [--state-dir DIR] --json` | 可用 | 跨平台系统权限与已登记工作区目录可读性报告 | 否 |
| `packages inspect|install-status [--state-dir DIR] --json` | 可用 | Homebrew（Formula/Cask）与 mise 清单、差异及恢复作业状态 | 否 |
| `packages export-brew|restore-brew|restore-mise [--state-dir DIR] [--scope formula|all] --json` | 可用 | 导出 Homebrew Bundle 或后台恢复缺失包/工具 | 是；更新清单或执行恢复 |
| `ssh hosts --json` | 可用 | 已登记工作区的 SSH config 与仓库 URL 主机 | 否 |
| `ssh import FILE... --json` | 可用 | 复制文件、软链接结果与主机列表 | 是；仅本机 SSH 目录 |
| `ssh check HOST --json` | 可用 | SSH 连接与认证分类 | 否；可能更新 known_hosts |
| 配置编辑、执行、历史、恢复、Git 同步 | 尚不可用 | 返回 `UNAVAILABLE` | 否 |

`plan` 命令的 `planId` 由工作区 ID 与配置指纹得出，**不能用作执行授权**。预览不包含实际目标差异，也不证明配置可安全应用。常见错误码包括 `INVALID_ARGUMENT`、`INSPECTION_FAILED`、`UNAVAILABLE`、`INTERNAL`。本机 YAML 只输出指令种类与数量，不输出正文或 shell 命令。工作区初始化使用独立的 `workspace preview/save` 计划，其 ID 仅绑定目录和登记变更。

`schemas/response.schema.json` 定义通用响应，`schemas/plan.schema.json` 定义只读计划响应，`schemas/workspace.schema.json` 定义工作区预检与保存响应。只读计划的 `executable` 为 `false`。步骤 `id` 由范围、YAML 序号和指令名组成。

## 独立平台检查

```sh
yoro platform --json
```

在任意目录执行，不要求已登记工作区或安装 Git。返回统一响应信封，
`workspaceId=null`，`data` 包含 `os`、`architecture`、`support`。
当前 `support=unverified` 表示尚未完成整个目标平台的兼容验收。
此命令只读、不创建目录；未知参数返回 `INVALID_ARGUMENT`。
桌面基础组件页的 `inspect_platform` 调用相同 core 函数。

## 工作区位置与初始化

新建默认工作区：

```sh
yoro workspace preview --json
yoro workspace save --plan-id PREVIEW_PLAN_ID --json
```

`preview` 默认计算 `~/.yoro/remote_configs` 与 `~/.yoro/local_configs`，不创建目录。检查输出的 `data.remotePath`、`data.localPath`、`data.changes` 和 `data.notices` 后，把返回的 `data.planId` 原样用于第二条命令。`PREVIEW_PLAN_ID` 是占位符，不能直接复制执行；`save` 会重新预检，路径或相关文件状态变化时拒绝旧计划。这里的计划只授权工作区初始化，不授权应用 Dotbot 配置。

指定父目录：

```sh
yoro workspace preview --parent "/path/to/chosen folder" --json
yoro workspace save --parent "/path/to/chosen folder" --plan-id PREVIEW_PLAN_ID --json
```

`--parent` 替换新建工作区的父目录，yoro 在其下创建固定名称的两个配置目录和标准空 `install.conf.yaml`。父目录可以尚不存在；非空配置目标、文件类型冲突或位于已有 Git 工作区内的父目录会被拒绝。第二条命令必须保留相同位置参数。

选用自己的已有目录：

```sh
yoro workspace preview --remote /path/to/shared --local /path/to/private --json
yoro workspace save --remote /path/to/shared --local /path/to/private --plan-id PREVIEW_PLAN_ID --json
```

`--remote` 与 `--local` 必须一起提供，此时选择已有模式；两个目录可以使用自己的名称。yoro 保留已有 YAML 内容，不搬迁文件。缺少 `install.conf.yaml` 时，预览列出将新增的空 YAML，保存后才初始化。共享目录可以属于 Git，本机目录必须在 Git 工作区之外；规范化后的目录不能相同或互相包含。`--parent` 不能与这组参数混用。

查看最后选用的工作区：

```sh
yoro workspace current --json
```

该命令只读取本机应用状态中的目录对，没有登记记录时 `data` 为 `null`。登记只保存身份、模式和路径，不保存本机配置正文或执行规则；选用目录后仍需另行执行 `inspect` 或只读 `plan`，没有隐式应用动作。

这三个命令都接受 `--state-dir /absolute/path` 覆盖登记文件位置，便于在临时目录做隔离测试；它不改变配置目录位置。默认状态目录在 macOS 为 `~/Library/Application Support/dev.yoro.desktop`，Linux 为 `$XDG_DATA_HOME/dev.yoro.desktop`，未设置有效绝对 `XDG_DATA_HOME` 时使用 `~/.local/share/dev.yoro.desktop`。状态目录不能落入选用的 remote/local 工作区内部。`--state-dir` 必须在预览和保存中保持一致。

工作区参数重复、未知参数、缺少成对路径、保存时缺少计划 ID 返回 `INVALID_ARGUMENT`。核心错误码包括 `WORKSPACE_INVALID_PATH`、`WORKSPACE_CONFLICT`、`WORKSPACE_PRIVACY_VIOLATION`、`WORKSPACE_PLAN_STALE`、`WORKSPACE_IO`、`WORKSPACE_STATE_INVALID`；CLI 原样返回核心错误码与消息，并以非零退出。初始化保存并不提供工作区内容编辑、历史恢复或 Dotbot 执行能力。

登记 JSON 损坏时，重新选择目录的预检会明确列出 `backup_registration`：保存前先把原登记保留为按原内容哈希命名的私有备份，再登记新路径；备份失败会阻止替换。已有状态目录不得允许组或其他用户写入，否则返回 `WORKSPACE_STATE_PERMISSIONS`。

## 构建版本

`yoro version`、`yoro --version` 和 `yoro -V` 输出
`yoro 0.1.1 (20261029.002)` 这样的单行版本标识。加 `--json` 返回
`version/buildId/builtAt/sourceSha256/gitRevision` 顶层对象；该自描述元数据
命令不使用工作区业务响应外壳。未知参数返回标准 `INVALID_ARGUMENT` 错误并
非零退出。此命令仅读取编译时嵌入的信息，无文件写入、网络或工作区依赖。
`dev-unversioned` 代表未编号的普通开发构建。

## 组件与 SSH

`components install` 对 `mise` 和 `python3` 接受 `--method official` 或 `--method homebrew`，默认 `official`；其它组件或其它方式组合返回 `INVALID_ARGUMENT`。Python.org 方式使用签名安装包且不重定向到 Apple Command Line Tools；Homebrew 方式把 CLT 作为前置条件。安装脚本会把命令发布到 `~/.yoro/bin/<command>`，并在 `~/.zprofile`、`~/.zshrc` 中维护带固定起止标记的 PATH 块；两者都可重复执行，不覆盖标记块外的内容，且不需要管理员权限。若组件已可运行但尚未被新登录终端发现，`components install` 只补齐命令链接与 PATH 配置，不重复安装组件。已有同名可执行文件会保留，冲突或标记损坏时拒绝覆盖。

`terminalReady` 描述当前组件命令，不代表 `yoro` CLI 已加入 PATH。Linux 标准 Homebrew 使用原生 `bin/brew`，不通过 `~/.yoro/bin/brew` 二次链接。

`ssh import` 的每个文件参数必须是绝对路径，一次最多 32 个、总计最多 16 MiB。只接受普通文件；文件被复制到工作区 `local_configs/ssh/`，随后链接到 `$HOME/.ssh/`。已有不同内容、非普通文件或指向其它目标的链接会分别返回 `SSH_DESTINATION_CONFLICT`/`SSH_TARGET_CONFLICT`，不会覆盖。主机名只从导入的 SSH config 和已保存的 SSH Git 仓库 URL 提取，`ssh check` 拒绝任意主机，使用非交互模式、10 秒连接超时并清理输出。

### SSH 连通性返回值

`ssh check HOST --json` 的 `data` 仅含 `host`、`status`、`message`、`detail`，只检查 SSH 连接与密钥认证。状态包含 `connected`、`keyMissing`、`authFailed`、`hostKeyFailed`、`dnsFailed`、`timeout`、`refused`、`failed`。没有可用密钥时返回 `keyMissing`，不发起其它协议的替代探测。

2026-11-09 起移除此前附带的 `data.https` 字段与 HTTPS 网络探测。调用方应读取 SSH 顶层结果；不再执行用于连通性检测的 `git ls-remote https://…`。Bitbucket 的 SSH 主机继续解析为 `ssh.bitbucket.org`。工作区仓库 URL 仍支持 HTTPS，该支持与 SSH 检测无关。

## 系统权限检测

```sh
yoro permissions inspect [--state-dir /absolute/path] --json
```

只读检查当前操作系统下 yoro 涉及的权限状态与已登记工作区目录的可读性，返回 `data.os` 与 `data.items`：

- `appManagement`（仅 macOS）：Apple 未提供公开 TCC 查询接口，固定返回 `manualCheck`，并提供 `action: "appManagement"` 供桌面端跳转 `x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles`。
- `administrator`：检查固定路径 `/usr/bin/sudo`、`/bin/sudo` 是否存在且对当前进程可执行（`onDemand` / `unavailable`），不执行 `sudo -v`、不缓存凭据、不修改 `sudoers`。
- `workspaceRemote`、`workspaceLocal`：未登记工作区时为 `notRequired`，登记损坏时为 `unknown`；已登记时仅通过 `read_dir` 检查首项目录句柄（`granted` / `denied` / `unknown`），不读取文件内容、不在报告中暴露目录项文件名。
- `fullDiskAccess`（仅 macOS）：固定返回 `manualCheck`，附带 `action: "fullDiskAccess"`（`Privacy_AllFiles`），说明仅在工作区或导入文件位于受系统保护目录时按需涉及。
- `auxiliaryPermissions`：固定返回 `notRequired`，明确当前版本不需要辅助功能、屏幕录制、系统通知或自动化控制权限。

## Homebrew 与 mise 清单管理

```sh
yoro packages inspect [--state-dir /absolute/path] --json
yoro packages export-brew [--state-dir /absolute/path] --json
yoro packages restore-brew [--scope formula|all] [--state-dir /absolute/path] --json
yoro packages restore-mise [--state-dir /absolute/path] --json
yoro packages install-status [--state-dir /absolute/path] --json
```

基于已登记工作区的 `remote_configs/homebrew_bundle_export/`（`Brewfile_Tap`、`Brewfile_Formula`、`Brewfile_Cask`、`Brewfile_MAS`）和 `remote_configs/configs/runtime_versions_manager/mise/config.toml` 检测缺失项并执行导出/恢复。Linux 下 `Brewfile_Cask` 显式标记为平台不支持并在恢复时自动跳过，仅恢复 Tap + Formula。
