# yoro

图形化环境初始化与持续管理器。支持基础组件检测及安装、工作区初始化、SSH 配置导入与检测、Homebrew 与 mise 包管理，以及 Dotbot 配置只读预览。配置计划不会执行 Dotbot 或仓库脚本。

## 从旧名称迁移

应用与 CLI 现统一为 `yoro`，应用标识为 `dev.yoro.desktop`。旧 CLI 名称及 `NOAH_*` 环境变量不再提供别名。

采用显式迁移，不自动移动、删除或改写已有用户数据。首次打开 yoro，在“使用已有目录”中选择原来的共享与本机目录（包括 `~/.noah/remote_configs`、`~/.noah/local_configs`），预览后保存，再重新登记仓库地址。原有 YAML、SSH 文件和符号链接仍使用原路径，无须搬到 `~/.yoro`。旧状态与安装日志保留在 `dev.noah.desktop`，新状态写入 `dev.yoro.desktop`；CLI 可用 `workspace current --state-dir <旧状态目录> --json` 只读查询旧登记。

新终端修复使用 `~/.yoro/bin` 和 yoro PATH 区块；旧 PATH 区块与目录不自动清除，以免已有命令失效。确认新终端正常后，可自行删除旧的受管 PATH 区块。macOS 将 yoro 视为新应用，需要重新设置登录启动与按需授权，并在系统登录项中关闭旧应用；侧栏宽度恢复默认。

## 在界面中设置工作区

- **新建工作区**：默认在 `~/.yoro` 下创建 `remote_configs` 和 `local_configs`。也可点击“选择位置…”选一个父目录；界面会先展示最终的两个完整路径和将初始化的空 YAML，点击“创建并使用工作区”后才创建。
- **使用已有目录**：分别点击“选择文件夹…”选用你提供的共享配置目录和本机配置目录，名称可以自定。已有配置保留原内容；缺少 `install.conf.yaml` 时会先预览新增的空文件。点击“使用这两个目录”完成登记。

yoro 会记住最后选用的位置，下次打开直接显示该工作区。“更换工作区”可重新选择。新建位置不得在 Git 工作区内；已有共享目录可属于 Git，本机目录须在 Git 外，两者不能相同或互相包含。目录初始化不会自动应用机器配置。

## 运行命令

以下命令均在 **yoro 工程根目录**执行。前三条需要 Rust/Cargo；桌面命令还需要 Node.js/npm 和目标系统的 Tauri 开发依赖。首次运行 `cargo run` 会下载、编译 Rust 依赖并写入工程的 `target/`；这属于构建产物，不表示 yoro 修改了受检工作区。命令里的 `/path/to/dotfiles` 是占位路径，请换成实际目录；路径含空格时用引号包围。

### 1. 查看 CLI 能力

```sh
cargo run -p yoro-cli -- capabilities --json
```

- `cargo run -p yoro-cli` 编译并运行 Cargo workspace 中的 `yoro-cli` 包，其可执行文件名为 `yoro`。
- `--` 后面的内容交给 `yoro`，而非交给 Cargo。`capabilities` 查询此版本已经提供和明确尚未提供的命令族；`--json` 表示采用 JSON 输出。当前实现对这个命令即使不写 `--json` 也会输出 JSON。
- 标准输出是一个 JSON 对象，包含 `schemaVersion`、`status`，以及 `data.protocolVersion`、`data.available`、`data.unavailable`。此命令不需要工作区路径，也不扫描配置文件。
- 先运行它可以确认当前 CLI 是否具备你打算使用的能力；列表中的 `plan-execute`、`history` 等仍不可用。

### 2. 只读检查工作区

```sh
cargo run -p yoro-cli -- inspect --remote /path/to/dotfiles --json
```

- `inspect` 读取工作区现状。`--remote` 是必填参数，值必须是一个已存在的目录，目录内的受检文件名固定为 `install.conf.yaml`。
- 如需同时检查本机配置，可在 `--json` 前加入 `--local /path/to/local_configs`。local 目录必须位于 remote 目录之外，也不能包含 remote 目录；其中同样读取 `install.conf.yaml`。本机 YAML 的正文和 shell 命令不会进入当前 JSON 摘要。
- 输出包含平台与架构、基础组件的运行检查、YAML 解析状态、指令种类与数量及配置内容指纹。组件 `ready` 表示版本命令实际执行成功；`missing` 表示未安装，`broken` 表示已找到但不可运行，`blocked` 表示缺少前置工具。macOS 额外检查 Apple 命令行工具的活动开发者目录与实际编译器，不会执行缺少开发者工具时的 Git/Python 系统占位程序。
- 此命令不执行 YAML 中的 `clean`、`link`、`shell`，也不修改被检查的文件。YAML 缺失、不可读或语法错误会在配置状态中报告；remote 路径无效等命令错误会返回非零退出码和 JSON 错误对象。

### 3. 生成不可执行的计划预览

```sh
cargo run -p yoro-cli -- plan --remote /path/to/dotfiles --json
```

- 参数含义与 `inspect` 相同，也可加入 `--local /path/to/local_configs`。命令先调用同一 Rust 核心检查配置，再按 Dotbot YAML 中的顺序输出指令级步骤。
- JSON 的 `data.steps` 列出每步的 ID、scope、指令类型和风险标签；`data.configurationFingerprint` 标识本次读到的配置内容，`data.planId` 便于引用这份预览。
- **当前所有步骤均为 `review_only`，`data.executable` 固定为 `false`。** M0 尚不能枚举实际目标、文件 diff 或脚本副作用，`machineFingerprint` 为空。`planId` 不是执行授权；此命令不会安装软件、建立链接、运行脚本或写入配置。
- 适合检查现有 YAML 是否能被识别，以及哪些指令需要后续的完整预检。对 `clean`、`link`、`shell` 等步骤，不能把这份摘要当作最终影响清单。

### 4. 安装桌面前端依赖

```sh
npm install
```

- npm 根据工程的 `package.json` 和 `package-lock.json` 安装 Vue、Vite、TypeScript、Tauri CLI/API 等依赖，主要写入工程的 `node_modules/`；如依赖锁定结果变化，也可能更新 `package-lock.json`。
- 首次启动桌面端前运行一次即可；依赖清单变化后需要重新运行。它不运行 yoro 的工作区扫描，也不安装 Dotbot、Homebrew 或 mise。

### 5. 启动桌面开发版

```sh
npm run tauri dev
```

- `npm run tauri` 调用 `package.json` 中的本地 Tauri CLI，末尾的 `dev` 选择开发模式。Tauri 按 `src-tauri/tauri.conf.json` 的 `beforeDevCommand` 启动 `npm run dev`，由 Vite 在 `http://127.0.0.1:1420` 提供 Vue 页面，同时编译并打开 Rust 桌面应用。[Tauri 的开发配置说明](https://github.com/tauri-apps/tauri-docs/blob/v2/src/content/docs/develop/index.mdx)解释了这一启动链路。
- 开发进程会保持运行以支持代码更新；在启动它的终端按 `Ctrl+C` 停止。默认打开首项“基础组件”，平台与组件上下排列且不依赖工作区；随后通过“前往工作区”配置目录、仓库与 SSH。已有工作区会读取登记并做只读检查。
- 工作区创建会写入界面预览的目录和空 YAML，并把目录选择记录在系统应用数据目录中。完成后展示平台、基础组件、YAML 指令和不可执行的机器计划。

使用代理检查工作区或生成配置预览时，可加载 [yoro Skill](skills/yoro/SKILL.md)。

### 基础组件检测与安装

桌面端“基础组件”在创建工作区之前也可使用。macOS 会单独展示 Apple 命令行工具，缺少时通过 `xcode-select --install` 打开 Apple 安装器。安装需要用户在系统窗口中确认与接受许可；命令成功启动安装器不代表已经安装成功。yoro 在实际工具可运行后才显示可用。若已有 `/Library/Developer/CommandLineTools` 但活动路径不正确，提供“修复路径”，在终端调用需要管理员授权的 `xcode-select --switch`。

Git/Python 的系统占位程序被标为“缺少前置工具”；Homebrew 也会先提示安装前置工具。mise 和 Python 3 各提供两个入口：mise 可用官方 `mise.run` 脚本或 `brew install mise`，Python 3 可用 Python.org 签名安装包或 `brew install python`。Python.org 方式不要求先安装 Apple 命令行工具；Homebrew 方式会检查该前置条件。日志保存在应用数据目录的 `component-installs` 下。安装不会修改共享或本机配置文件。

安装完成后，yoro 会把对应的 `brew`、`mise` 或 `python3` 命令无损发布到 yoro 自管的 `~/.yoro/bin`，并把该目录幂等写入 `~/.zprofile` 与 `~/.zshrc` 的受控标记块。写入不需要管理员权限，也不覆盖标记块外的用户配置。VS Code 在 macOS 打开终端时会按官方行为启动登录 shell 并读取 zsh 配置，因此新开的终端标签页可直接调用命令；已经运行的终端进程不会被修改，需要新开一个终端标签页。若 yoro 检测到组件已安装但新终端尚不可见，会显示“配置终端 PATH”，无需重新安装软件。安装与 PATH 配置结果会写入安装日志。

### SSH配置导入

“Git 远程仓库”卡片中的 **SSH配置导入** 会打开系统文件选择器，可一次选择私钥、公钥、`config`、`known_hosts` 或 `authorized_keys`。文件先复制到当前工作区 `local_configs/ssh/`，再在 `~/.ssh/` 建立指向这些副本的符号链接；私钥权限设为 `600`，公钥设为 `644`，`~/.ssh` 设为 `700`。实现拒绝目录、符号链接来源、重名文件、内容不同的已有副本，以及任何已有目标文件或指向其他位置的链接，因此不会用 `ln -sf` 覆盖现有 SSH 配置。

导入后，界面会从 `local_configs/ssh/config` 和已保存的 Git SSH URL 提取主机名，可选择主机执行非交互式 SSH 连接检测。检查使用 `BatchMode=yes` 和 10 秒连接超时，不会读取或显示私钥正文。SSH 文件选择器的默认位置是用户主目录；macOS 中可用 `Command+Shift+.` 显示隐藏文件。

已编译的 CLI 提供相同能力。以下示例假定 `yoro` 位于当前目录：

```sh
./yoro components inspect --json
./yoro components install command_line_tools --json
./yoro components install mise --method official --json
./yoro components install mise --method homebrew --json
./yoro components install python3 --method official --json
./yoro components install-status --json
./yoro ssh hosts --json
./yoro ssh import /absolute/path/to/config /absolute/path/to/id_ed25519 --json
./yoro ssh check github.com --json
```

- 已编译的 CLI 无需安装 Rust 或 Node。
- `components inspect` 读取活动开发者目录并执行可用程序的版本检查；`--json` 输出结构化状态，不会触发软件安装。
- `components install command_line_tools` 明确发起 Apple 官方工具安装，并写入安装任务与日志。其他可选组件名为 `git`、`brew`、`mise`、`python3`；`mise` 与 `python3` 可用 `--method official` 或 `--method homebrew` 选择安装路径，省略时默认为 `official`。其他组件仍只有一个安装入口。若缺少前置工具，返回的任务明确指向该前置工具。
- `components install-status` 读取任务日志、退出码并验证实际安装结果。`waiting` 表示等待系统安装，`succeeded` 才表示已确认可用。各命令可传 `--state-dir /绝对路径` 隔离安装任务记录；它不会隔离组件的真实安装位置。
- `ssh hosts` 读取最近登记工作区的 SSH config 与已保存仓库 URL 中的主机；`ssh import` 接收一个或多个绝对文件路径，执行复制和软链接；`ssh check HOST` 只允许检查可枚举主机，并返回 SSH 连接与认证结果。该检查不再附带 HTTPS 探测或 `data.https` 字段，缺少密钥直接返回 `keyMissing`。Bitbucket 的 SSH 目标为 `ssh.bitbucket.org`；仓库地址仍支持 HTTPS。三条命令都要求已有工作区，并接受 `--state-dir` 读取隔离登记。

### 权限检测与启动授权引导

在“设置”页顶部常驻“授权状态监测”，展示各项当前状态、用途（当前必需 / 按需使用 / 无需申请）与最近成功检测时间。进入设置页立即检查；页面可见时每次检查结束 5 秒后自动复检，离开或隐藏页面后暂停，返回立即刷新。检测失败时显示错误并清除旧结果，之后自动重试，也可手动重新检测。

应用启动时若检测到权限需要关注（如 macOS 应用管理、完全磁盘访问处于“需在系统设置确认”，或工作区读取权限缺失），自动弹出授权引导卡片。用户可随时点击“继续使用 yoro”暂不授权，后台监测不会再次弹出已关闭的引导。从系统设置返回（窗口重新获得焦点）时会自动静默复检。macOS 无公开查询接口的权限仍需在系统设置确认，不会因复检而被标记为已授权。

CLI 检测命令：

```sh
./yoro permissions inspect --json
```

支持的权限项及状态模型：
- **应用管理（macOS）**：`manualCheck`（需在系统设置确认），点击提供“打开应用管理”跳转系统隐私面板。
- **管理员授权（sudo）**：检测固定路径 `/usr/bin/sudo`、`/bin/sudo`，存在时为 `onDemand`（执行时认证），不存在为 `unavailable`。仅在安装 Homebrew 等操作中由终端按需认证，不缓存密码。
- **共享/本机配置目录读取**：已登记时通过只读探测确认句柄权限（`granted` / `denied` / `unknown`），未配置时为 `notRequired`。
- **完全磁盘访问权限（macOS）**：`manualCheck`，仅在工作区位于受保护目录时按需开启。
- **辅助功能、屏幕录制与通知**：`notRequired`，明确声明当前版本不索取多余权限。

### Homebrew 与 mise 包管理

在功能栏新增 Homebrew 管理与 mise 管理：
- **Homebrew 管理**：基于工作区 `remote_configs/homebrew_bundle_export/` 下的 `Brewfile_Tap`、`Brewfile_Formula`、`Brewfile_Cask`、`Brewfile_MAS` 汇总清单与本机缺失项。在 macOS 支持导出当前 Bundle 及一键恢复；在 Linux 环境下，自动将 Cask 标记为不可用并在恢复时跳过，仅恢复 Tap 与 Formula。
- **mise 管理**：基于工作区 `remote_configs/configs/runtime_versions_manager/mise/config.toml` 识别工具版本声明，支持一键安装缺失的 runtime 工具。
